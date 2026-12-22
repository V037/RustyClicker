//! The window.

mod catalog;
mod cx;
mod document;
mod fields;
mod icons;
mod inspector;
mod pages;
mod steps;
#[cfg(test)]
mod tests;
mod theme;
mod widgets;

use crate::{
    expr::Value,
    flow::{self, Action, Flow, Step, VarDecl, known_vars},
    run::Ask,
    runtime::{Request, Runtime},
    store::{FLOW_EXTENSION, Saver, Settings, Store},
    win::{self, elevation, recorder, service},
};
use catalog::Chooser;
use cx::{Cmd, Cx};
use document::Doc;
use eframe::egui::{self, Align2, Id, Key, Margin, Modal, Modifiers, Panel, RichText, Ui, vec2};
use pages::{Drawer, Page, TestPad};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use theme::{bold, p};
use widgets::*;

/// Changes are written to disk once nothing changed for this long.
const SAVE_AFTER: Duration = Duration::from_millis(700);

pub struct App {
    cx: Cx,
    folder: PathBuf,
    saver: Saver,
    docs: Vec<Doc>,
    page: Page,
    drawer: Drawer,
    chooser: Option<Chooser>,
    question: Option<(Ask, String)>,
    /// Starting values the user fills in before a flow runs.
    form: Option<(String, Vec<VarDecl>)>,
    recording: Option<(recorder::Recording, String)>,
    pad: TestPad,
    autostart: Option<bool>,
    saved: Settings,
    settings_changed: Option<Instant>,
    looks: Option<(bool, crate::store::Accent, bool)>,
    /// Frames drawn since a start without a window, and what to do once it is hidden.
    hidden_start: Option<(u32, Vec<String>)>,
}

impl App {
    pub fn new(
        ctx: &egui::Context,
        store: Store,
        runtime: Runtime,
        settings: Settings,
        flows: Vec<Flow>,
    ) -> Self {
        theme::install_fonts(ctx);
        theme::apply(ctx, settings.dark, settings.accent);
        let docs: Vec<Doc> = flows.into_iter().map(Doc::new).collect();
        runtime.set_settings(settings.clone());
        runtime.set_flows(docs.iter().map(|d| d.shared.clone()).collect());
        let page = if docs.iter().any(|d| d.flow.id == settings.open_flow) {
            Page::Flow(settings.open_flow.clone())
        } else {
            Page::Clicker
        };
        Self {
            cx: Cx::new(ctx, runtime, settings.clone()),
            folder: store.folder.clone(),
            saver: Saver::new(store, {
                let ctx = ctx.clone();
                move || ctx.request_repaint()
            }),
            docs,
            page,
            drawer: Drawer::Closed,
            chooser: None,
            question: None,
            form: None,
            recording: None,
            pad: TestPad::new(),
            autostart: None,
            saved: settings,
            settings_changed: None,
            looks: None,
            hidden_start: None,
        }
    }

    /// Starts in the tray, then handles the arguments. The window system insists on showing
    /// the window once it has content, so it stays invisible until then.
    pub fn start_hidden(&mut self, args: Vec<String>) {
        win::cloak_main_window(true);
        self.hidden_start = Some((0, args));
    }

    fn finish_hidden_start(&mut self, ctx: &egui::Context) {
        let Some((frames, args)) = &mut self.hidden_start else {
            return;
        };
        *frames += 1;
        if *frames < 3 {
            ctx.request_repaint();
            return;
        }
        let args = std::mem::take(args);
        self.hidden_start = None;
        win::hide_main_window();
        win::cloak_main_window(false);
        self.cx.runtime.on_args(&args);
    }

    pub fn note(&mut self, text: String) {
        self.cx.add_toast(text, true, None);
    }

    fn doc(&mut self) -> Option<&mut Doc> {
        let Page::Flow(id) = &self.page else {
            return None;
        };
        self.docs.iter_mut().find(|d| d.flow.id == *id)
    }

    fn open(&mut self, page: Page) {
        if let Page::Flow(id) = &page {
            self.cx.settings.open_flow.clone_from(id);
        } else if page == Page::Clicker {
            self.cx.settings.open_flow.clear();
        }
        self.page = page;
    }

    // ------------------------------------------------------------ one frame

    /// Things that also happen while the window is hidden.
    pub fn background(&mut self) {
        for request in self.cx.runtime.take_requests() {
            match request {
                Request::Show => {
                    self.cx.runtime.window_shown();
                    win::show_main_window(true);
                }
                Request::Exit => self.quit(),
                Request::ToggleRecording => self.toggle_recording(),
                Request::AskAndRun(id) => {
                    if let Some(flow) = self.cx.runtime.flow(&id) {
                        self.form =
                            Some((id, flow.vars.iter().filter(|v| v.ask).cloned().collect()));
                        win::show_main_window(true);
                    }
                }
                Request::Import(files) => files.iter().for_each(|file| self.import(file)),
            }
        }
        if self.question.is_none()
            && let Some(ask) = self.cx.runtime.take_ask()
        {
            let answer = ask.default.clone();
            self.question = Some((ask, answer));
            self.cx.focus_first = true;
            win::show_main_window(true);
        }
        self.save_soon();
    }

    /// Draws everything.
    pub fn show(&mut self, ui: &mut Ui) {
        self.cx.poll();
        self.prepare();
        self.shortcuts(ui);
        self.dropped_files(ui);

        let p = p();
        Panel::left("sidebar")
            .exact_size(236.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(p.base)
                    .inner_margin(Margin::symmetric(8, 0)),
            )
            .show(ui, |ui| {
                pages::sidebar(ui, &mut self.cx, &mut self.docs, &self.page)
            });
        match self.page.clone() {
            Page::Clicker => pages::clicker_page(ui, &mut self.cx, &mut self.pad),
            Page::Gallery => pages::gallery_page(ui, &mut self.cx),
            Page::Settings => {
                pages::settings_page(ui, &mut self.cx, &self.folder, &mut self.autostart);
            }
            Page::Flow(id) => {
                let recording = self
                    .recording
                    .as_ref()
                    .filter(|(_, to)| *to == id)
                    .map(|(r, _)| r.count());
                if let Some(doc) = self.docs.iter_mut().find(|d| d.flow.id == id) {
                    pages::flow_page(ui, &mut self.cx, doc, &mut self.drawer, recording);
                } else {
                    self.page = Page::Clicker;
                }
            }
        }
        self.dialogs(ui.ctx());
        self.toasts(ui.ctx());
        self.run_commands();

        let source = ui.ctx().dragged_id().or_else(|| ui.memory(|m| m.focused()));
        for doc in &mut self.docs {
            if doc.commit(source) {
                self.cx.runtime.update_flow(doc.shared.clone());
            }
        }
        self.settings_follow_up(ui.ctx());
        if !self.cx.runtime.running().is_empty() || self.recording.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(66));
        }
    }

    /// Facts about the whole app that fields and lists refer to.
    fn prepare(&mut self) {
        self.cx.flows = self
            .docs
            .iter()
            .map(|d| (d.flow.id.clone(), d.flow.name.clone()))
            .collect();
        let s = &self.cx.settings;
        let mut uses = vec![
            (s.stop_key, "stopping everything".to_owned()),
            (s.record_key, "recording".to_owned()),
            (s.clicker.hotkey, "the quick clicker".to_owned()),
        ];
        for doc in &self.docs {
            for trigger in doc.flow.triggers.iter().filter(|t| t.on) {
                if let flow::When::Hotkey { keys } = trigger.when {
                    uses.push((keys, format!("\"{}\"", doc.flow.name)));
                }
            }
        }
        self.cx.key_uses = uses;
        if let Page::Flow(id) = &self.page
            && let Some(doc) = self.docs.iter().find(|d| d.flow.id == *id)
        {
            self.cx.vars = known_vars(&doc.flow).into_iter().collect();
            self.cx.values = self
                .cx
                .runtime
                .run_of(id)
                .map(|r| r.vars().into_iter().collect())
                .unwrap_or_default();
        }
    }

    fn settings_follow_up(&mut self, ctx: &egui::Context) {
        let order: Vec<String> = self.docs.iter().map(|d| d.flow.id.clone()).collect();
        self.cx.settings.sidebar_order = order;
        let s = &self.cx.settings;
        let looks = (s.dark, s.accent, s.always_on_top);
        if self.looks != Some(looks) {
            theme::apply(ctx, s.dark, s.accent);
            let [r, g, b, _] = p().base.to_array();
            win::paint_title_bar(s.dark, [r, g, b]);
            let level = if s.always_on_top {
                egui::WindowLevel::AlwaysOnTop
            } else {
                egui::WindowLevel::Normal
            };
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
            self.looks = Some(looks);
            ctx.request_repaint();
        }
        if self.cx.settings != self.saved {
            self.saved = self.cx.settings.clone();
            self.cx.runtime.set_settings(self.saved.clone());
            self.settings_changed = Some(Instant::now());
        }
        let waiting =
            self.settings_changed.is_some() || self.docs.iter().any(|d| d.unsaved.is_some());
        if waiting {
            ctx.request_repaint_after(SAVE_AFTER);
        }
    }

    // ------------------------------------------------------------ saving

    fn save_soon(&mut self) {
        while let Some((flow, problem)) = self.saver.problem() {
            // Try again a little later.
            if let Some(doc) = self
                .docs
                .iter_mut()
                .find(|d| Some(&d.flow.id) == flow.as_ref())
            {
                doc.unsaved = Some(Instant::now());
            }
            self.cx.toast_bad(problem);
        }
        let due = |at: &Option<Instant>| at.is_some_and(|at| at.elapsed() >= SAVE_AFTER);
        if due(&self.settings_changed) || self.docs.iter().any(|d| due(&d.unsaved)) {
            self.save_all();
            self.cx.sweep_textures();
        }
    }

    pub fn save_all(&mut self) {
        if self.settings_changed.take().is_some() {
            self.saver.settings(self.saved.clone());
        }
        for doc in &mut self.docs {
            if doc.unsaved.take().is_some() {
                self.saver.flow(doc.shared.clone());
            }
        }
    }

    /// Ends the program for good (closing the window only hides it).
    pub fn quit(&mut self) {
        self.cx.runtime.stop_all();
        self.save_all();
        self.saver.flush();
        service::shut_down();
        // Give runs a moment to release held keys and buttons.
        for _ in 0..40 {
            if self.cx.runtime.running().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        std::process::exit(0);
    }

    // ------------------------------------------------------------ commands

    fn run_commands(&mut self) {
        let commands = std::mem::take(&mut self.cx.commands);
        if !commands.is_empty() {
            // What they change is only drawn in the next frame.
            self.cx.egui.request_repaint();
        }
        for cmd in commands {
            match cmd {
                Cmd::OpenClicker => self.open(Page::Clicker),
                Cmd::OpenSettings => {
                    self.autostart = None;
                    self.open(Page::Settings);
                }
                Cmd::OpenGallery => self.open(Page::Gallery),
                Cmd::OpenFlow(id) => self.open(Page::Flow(id)),
                Cmd::AddFlow(flow) => self.add_flow(*flow),
                Cmd::DuplicateFlow(id) => {
                    if let Some(doc) = self.docs.iter().find(|d| d.flow.id == id) {
                        let mut copy = doc.flow.clone();
                        copy.id = flow::new_flow_id();
                        copy.name = catalog::free_name(&self.cx, &copy.name);
                        // Two flows on the same trigger would run together.
                        copy.triggers.iter_mut().for_each(|t| t.on = false);
                        flow::renew_ids(&mut copy.steps);
                        self.add_flow(copy);
                    }
                }
                Cmd::DeleteFlow(id) => self.delete_flow(&id),
                Cmd::ImportFlow => {
                    let files = rfd::FileDialog::new()
                        .add_filter("RustyClicker flow", &[FLOW_EXTENSION, "json"])
                        .pick_files();
                    files
                        .unwrap_or_default()
                        .iter()
                        .for_each(|file| self.import(file));
                }
                Cmd::ExportFlow(id) => self.export(&id),
                Cmd::AddStep(place) => self.chooser = Some(Chooser::new(place)),
                Cmd::ToggleRecording => self.toggle_recording(),
                Cmd::TryStep(step) => self.try_step(*step),
                Cmd::RunFrom(step) => {
                    if let Some(doc) = self.doc() {
                        doc.commit(None);
                        // Runs begin at an outermost step: the one that contains this one.
                        let top = doc
                            .flow
                            .steps
                            .iter()
                            .find(|s| flow::contains(s, step))
                            .map(|s| s.id);
                        let flow = doc.shared.clone();
                        self.cx.runtime.launch(flow, top, Vec::new());
                    }
                }
                Cmd::RestartAsAdmin => {
                    self.save_all();
                    self.saver.flush();
                    if elevation::relaunch_as_admin() {
                        self.quit();
                    }
                }
            }
        }
    }

    fn add_flow(&mut self, flow: Flow) {
        let id = flow.id.clone();
        let mut doc = Doc::new(flow);
        doc.unsaved = Some(Instant::now());
        self.cx.runtime.update_flow(doc.shared.clone());
        self.docs.push(doc);
        self.open(Page::Flow(id));
    }

    fn delete_flow(&mut self, id: &str) {
        let Some(at) = self.docs.iter().position(|d| d.flow.id == id) else {
            return;
        };
        if let Some(run) = self.cx.runtime.run_of(id) {
            run.request_stop();
        }
        let doc = self.docs.remove(at);
        self.cx
            .runtime
            .set_flows(self.docs.iter().map(|d| d.shared.clone()).collect());
        self.saver.delete_flow(id);
        let text = format!("\"{}\" was deleted", doc.flow.name);
        self.cx.add_toast(text, false, Some(Box::new(doc.flow)));
        if self.page == Page::Flow(id.to_owned()) {
            let next = self.docs.get(at.min(self.docs.len().saturating_sub(1)));
            self.open(next.map_or(Page::Clicker, |d| Page::Flow(d.flow.id.clone())));
        }
    }

    fn import(&mut self, file: &Path) {
        let flow = std::fs::read(file)
            .map_err(|e| e.to_string())
            .and_then(|bytes| Flow::from_json(&bytes));
        match flow {
            Ok(flow) => self.adopt(flow),
            Err(e) => self.cx.toast_bad(format!("{}: {e}", file.display())),
        }
    }

    /// Adds a flow from outside. It gets a new identity, and must be switched on by hand.
    fn adopt(&mut self, mut flow: Flow) {
        flow.id = flow::new_flow_id();
        flow.name = catalog::free_name(&self.cx, &flow.name);
        let had_triggers = flow.triggers.iter().any(|t| t.on);
        flow.triggers.iter_mut().for_each(|t| t.on = false);
        self.cx.toast(if had_triggers {
            format!(
                "\"{}\" was added. Style through its steps, then turn on what starts it.",
                flow.name
            )
        } else {
            format!(
                "\"{}\" was added. Style through its steps before you run it.",
                flow.name
            )
        });
        self.add_flow(flow);
    }

    fn export(&mut self, id: &str) {
        let Some(doc) = self.docs.iter().find(|d| d.flow.id == id) else {
            return;
        };
        let name: String = doc
            .flow
            .name
            .chars()
            .map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c })
            .collect();
        let path = rfd::FileDialog::new()
            .add_filter("RustyClicker flow", &[FLOW_EXTENSION])
            .set_file_name(format!("{name}.{FLOW_EXTENSION}"))
            .save_file();
        if let Some(path) = path {
            match std::fs::write(&path, doc.flow.to_json()) {
                Ok(()) => self.cx.toast("Saved"),
                Err(e) => self.cx.toast_bad(format!("Could not save: {e}")),
            }
        }
    }

    /// Runs one step with the values of the last run.
    fn try_step(&mut self, step: Step) {
        let values: Vec<(String, Value)> = self.cx.values.clone().into_iter().collect();
        let Some(doc) = self.doc() else { return };
        doc.commit(None);
        let mut flow = doc.flow.clone();
        // Variables other steps would have set must at least exist.
        for name in known_vars(&flow) {
            if !flow.vars.iter().any(|v| v.name == name) {
                flow.vars.push(VarDecl {
                    name,
                    value: String::new(),
                    ask: false,
                });
            }
        }
        flow.steps = vec![Step {
            enabled: true,
            ..step
        }];
        self.cx.runtime.launch(Arc::new(flow), None, values);
    }

    // ------------------------------------------------------------ recording

    fn toggle_recording(&mut self) {
        if let Some((recording, id)) = self.recording.take() {
            self.cx.runtime.set_recording(false);
            let events = recording.finish();
            let s = &self.cx.settings;
            let options = recorder::Options {
                pictures: s.record_pictures,
                timing: s.record_timing,
            };
            let key = s.record_key;
            if let Some(doc) = self.docs.iter_mut().find(|d| d.flow.id == id) {
                let steps = recorder::to_steps(events, options, key, &mut doc.flow);
                let text = match steps.len() {
                    0 => "Nothing was recorded".to_owned(),
                    1 => "1 step recorded".to_owned(),
                    n => format!("{n} steps recorded"),
                };
                if !steps.is_empty() {
                    let place = doc.insertion_place();
                    doc.insert(place, steps);
                }
                self.cx.toast(text);
            }
            win::show_main_window(true);
            return;
        }
        let id = match &self.page {
            Page::Flow(id) => id.clone(),
            _ => {
                // The hotkey also works from other pages: it begins a new flow.
                let flow = Flow::new(catalog::free_name(&self.cx, "Recording"));
                let id = flow.id.clone();
                self.add_flow(flow);
                id
            }
        };
        match recorder::Recording::start(self.cx.settings.record_pictures) {
            Ok(recording) => {
                self.recording = Some((recording, id));
                self.cx.runtime.set_recording(true);
                win::minimize_main_window();
            }
            Err(e) => self.cx.toast_bad(e),
        }
    }

    // ------------------------------------------------------------ keyboard and files

    fn shortcuts(&mut self, ui: &mut Ui) {
        if self.cx.capturing.is_some() {
            // The keys belong to the hotkey field.
            ui.input_mut(|i| {
                i.events.retain(|e| {
                    !matches!(
                        e,
                        egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Paste(_)
                    )
                });
            });
            return;
        }
        let modal = self.chooser.is_some() || self.question.is_some() || self.form.is_some();
        if modal {
            return;
        }
        let press = |ui: &mut Ui, m: Modifiers, key: Key| ui.input_mut(|i| i.consume_key(m, key));
        if press(ui, Modifiers::COMMAND, Key::N) {
            self.cx.cmd(Cmd::OpenGallery);
        }
        let typing = ui
            .memory(|m| m.focused())
            .is_some_and(|id| egui::TextEdit::load_state(ui.ctx(), id).is_some());
        let recording = self.recording.is_some();
        let Page::Flow(id) = self.page.clone() else {
            return;
        };
        let Some(doc) = self.docs.iter_mut().find(|d| d.flow.id == id) else {
            return;
        };
        if press(ui, Modifiers::NONE, Key::F5) && !recording {
            doc.commit(None);
            self.cx.runtime.update_flow(doc.shared.clone());
            self.cx.runtime.start_flow(&id, true);
        }
        if press(ui, Modifiers::COMMAND, Key::K) {
            let place = doc.insertion_place();
            self.cx.cmd(Cmd::AddStep(place));
        }
        if press(ui, Modifiers::COMMAND, Key::Enter)
            && let Some(step) = doc.single().and_then(|id| flow::find(&doc.flow.steps, id))
        {
            self.cx.cmd(Cmd::TryStep(Box::new(step.clone())));
        }
        if typing || egui::Popup::is_any_open(ui.ctx()) {
            return;
        }
        if press(ui, Modifiers::COMMAND, Key::Z) {
            doc.undo();
        }
        if press(ui, Modifiers::COMMAND, Key::Y)
            || press(ui, Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
        {
            doc.redo();
        }
        if press(ui, Modifiers::COMMAND, Key::D) {
            doc.duplicate_selected();
        }
        if press(ui, Modifiers::COMMAND, Key::A) {
            doc.selection = doc.visible_order();
        }
        if press(ui, Modifiers::NONE, Key::Delete) || press(ui, Modifiers::NONE, Key::Backspace) {
            doc.delete_selected();
        }
        if press(ui, Modifiers::NONE, Key::Escape) {
            doc.selection.clear();
        }
        if press(ui, Modifiers::NONE, Key::Space) && !doc.selection.is_empty() {
            let on = doc.selected_steps().iter().any(|s| !s.enabled);
            for id in doc.selection.clone() {
                if let Some(step) = flow::find_mut(&mut doc.flow.steps, id) {
                    step.enabled = on;
                }
            }
        }
        for (key, down) in [(Key::ArrowUp, false), (Key::ArrowDown, true)] {
            if press(ui, Modifiers::ALT, key) {
                doc.nudge(down);
            }
            if press(ui, Modifiers::NONE, key) {
                let order = doc.visible_order();
                let now = doc
                    .selection
                    .last()
                    .and_then(|id| order.iter().position(|o| o == id));
                let next = match now {
                    None => 0,
                    Some(i) if down => (i + 1).min(order.len().saturating_sub(1)),
                    Some(i) => i.saturating_sub(1),
                };
                if let Some(id) = order.get(next) {
                    doc.select(*id);
                }
            }
        }
        let events = ui.input(|i| i.events.clone());
        for event in events {
            match event {
                egui::Event::Copy | egui::Event::Cut => {
                    if let Some(text) = doc.copy_selected() {
                        ui.ctx().copy_text(text);
                        if matches!(event, egui::Event::Cut) {
                            doc.delete_selected();
                        }
                    }
                }
                egui::Event::Paste(text) => {
                    let place = doc.insertion_place();
                    if !doc.paste(&text, place) {
                        if let Ok(flow) = Flow::from_json(text.as_bytes()) {
                            self.adopt(flow);
                        } else {
                            self.cx.toast("The clipboard holds no steps");
                        }
                        return;
                    }
                }
                _ => {}
            }
        }
    }

    /// Flow files are added; pictures become "click this image" steps.
    fn dropped_files(&mut self, ui: &Ui) {
        let files: Vec<PathBuf> = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect()
        });
        for file in files {
            let kind = file
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            if kind == FLOW_EXTENSION || kind == "json" {
                self.import(&file);
            } else if ["png", "jpg", "jpeg", "bmp"].contains(&kind.as_str()) {
                let Some(doc) = self.doc() else { continue };
                if let Ok(image) = image::open(&file) {
                    let name = file
                        .file_stem()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let id = doc
                        .flow
                        .add_image(name, fields::encode_png(&image.to_rgba8()));
                    let look = flow::Look {
                        image: id,
                        ..Default::default()
                    };
                    let step = Action::Click {
                        target: flow::Target::Image { look, dx: 0, dy: 0 },
                        button: Default::default(),
                        kind: Default::default(),
                        times: "1".to_owned(),
                        wait: "10".to_owned(),
                    };
                    let place = doc.insertion_place();
                    doc.insert(place, vec![step.into()]);
                }
            }
        }
    }

    // ------------------------------------------------------------ dialogs

    fn dialogs(&mut self, ctx: &egui::Context) {
        if let Some(mut chooser) = self.chooser.take() {
            match chooser.show(&mut self.cx) {
                None => self.chooser = Some(chooser),
                Some(None) => {}
                Some(Some(action)) => {
                    if let Some(doc) = self.doc() {
                        doc.insert(chooser.place, vec![Step::new(action)]);
                        self.cx.focus_first = true;
                    }
                }
            }
        }
        self.show_question(ctx);
        self.show_form(ctx);
    }

    fn show_question(&mut self, ctx: &egui::Context) {
        let Some((ask, answer)) = &mut self.question else {
            return;
        };
        let mut reply = None;
        let modal = Modal::new(Id::unique("question")).show(ctx, |ui| {
            ui.set_width(380.0);
            dim(ui, format!("\"{}\" asks", ask.flow_name));
            ui.label(RichText::new(&ask.question).font(bold(16.0)));
            ui.add_space(4.0);
            let id = Id::unique("answer");
            fields::edit(ui, &mut self.cx, id, answer, fields::Input::Text, "")
                .accessible_name("Answer");
            ui.add_space(8.0);
            from_right_line(ui, |ui| {
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                if button(ui, "", "OK", Style::Primary).clicked() || enter {
                    reply = Some(Some(answer.clone()));
                }
                if button(ui, "", "Stop the flow", Style::Normal).clicked() {
                    reply = Some(None);
                }
            });
        });
        if modal.should_close() && reply.is_none() {
            reply = Some(None);
        }
        if let Some(reply) = reply {
            let _ = ask.reply.send(reply);
            self.question = None;
            if self.cx.settings.hide_while_running {
                win::minimize_main_window();
            }
        }
    }

    fn show_form(&mut self, ctx: &egui::Context) {
        let Some((id, vars)) = &mut self.form else {
            return;
        };
        let mut done = None;
        let name = self.cx.flow_name(id).unwrap_or_default();
        let modal = Modal::new(Id::unique("start values")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new(format!("Run \"{name}\"")).font(bold(16.0)));
            for (i, var) in vars.iter_mut().enumerate() {
                label(ui, &var.name);
                fields::edit(
                    ui,
                    &mut self.cx,
                    Id::unique(("start value", i)),
                    &mut var.value,
                    fields::Input::Text,
                    "",
                )
                .accessible_name(&var.name);
            }
            ui.add_space(8.0);
            from_right_line(ui, |ui| {
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                if button(ui, icons::PLAY, "Run", Style::Primary).clicked() || enter {
                    done = Some(true);
                }
                if button(ui, "", "Cancel", Style::Normal).clicked() {
                    done = Some(false);
                }
            });
        });
        if modal.should_close() && done.is_none() {
            done = Some(false);
        }
        if let Some(run) = done {
            let (id, vars) = self.form.take().expect("just shown");
            if run && let Some(flow) = self.cx.runtime.flow(&id) {
                // Remembered as next time's suggestion.
                if let Some(doc) = self.docs.iter_mut().find(|d| d.flow.id == id) {
                    for var in &vars {
                        if let Some(own) = doc.flow.vars.iter_mut().find(|v| v.name == var.name) {
                            own.value.clone_from(&var.value);
                        }
                    }
                }
                let values = vars
                    .into_iter()
                    .map(|v| (v.name, Value::parse(&v.value)))
                    .collect();
                self.cx.runtime.launch(flow, None, values);
            }
        }
    }

    fn toasts(&mut self, ctx: &egui::Context) {
        if self.cx.toasts.is_empty() {
            return;
        }
        let p = p();
        let mut closed = None;
        let mut restore = None;
        egui::Area::new(Id::unique("toasts"))
            .anchor(Align2::CENTER_BOTTOM, vec2(60.0, -48.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                for (i, toast) in self.cx.toasts.iter().enumerate() {
                    egui::Frame::new()
                        .fill(p.hover)
                        .stroke(egui::Stroke::new(
                            1.0,
                            if toast.bad { p.warn } else { p.faint },
                        ))
                        .corner_radius(9)
                        .inner_margin(Margin::symmetric(14, 9))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.set_max_width(460.0);
                                ui.add(
                                    egui::Label::new(RichText::new(&toast.text).size(13.0)).wrap(),
                                );
                                if toast.restore.is_some()
                                    && button_sized(ui, "", "Undo", Style::Normal, 24.0, 0.0)
                                        .clicked()
                                {
                                    restore = Some(i);
                                }
                                if toast.bad && mini_button(ui, icons::CANCEL, "Close").clicked() {
                                    closed = Some(i);
                                }
                            });
                        });
                }
            });
        if let Some(i) = restore {
            if let Some(flow) = self.cx.toasts.remove(i).restore {
                self.add_flow(*flow);
            }
        } else if let Some(i) = closed {
            self.cx.toasts.remove(i);
        }
    }
}

fn from_right_line(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    line(ui, 34.0, |ui| from_right(ui, add));
}

impl eframe::App for App {
    fn logic(&mut self, _: &egui::Context, _: &mut eframe::Frame) {
        self.background();
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        if ui.input(|i| i.viewport().close_requested()) {
            if self.cx.settings.close_to_tray {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.save_all();
                win::hide_main_window();
            } else {
                self.quit();
            }
        }
        self.show(ui);
        self.finish_hidden_start(ui.ctx());
    }
}
