//! The sidebar, the flow page around the step list, the quick clicker and the settings.

use super::{
    cx::{Cmd, Cx},
    document::Doc,
    fields::{hotkey, hotkey_note},
    icons, inspector, steps,
    theme::{bold, font, mono, p, tint},
    widgets::*,
};
use crate::{
    expr,
    flow::{Button, trigger_text},
    run::{ClickMode, ClickWhat, Level, Outcome, RunState},
    store::Accent,
    win::{files, picker},
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, DragAndDrop, Id, Margin, Panel, Popup, PopupCloseBehavior,
    Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, Ui, pos2, vec2,
};
use std::{sync::Arc, time::Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    Clicker,
    Gallery,
    Settings,
    Flow(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Drawer {
    Closed,
    Log,
    Vars,
}

// ---------------------------------------------------------------- sidebar

struct DraggedFlow(String);

pub fn sidebar(ui: &mut Ui, cx: &mut Cx, docs: &mut Vec<Doc>, page: &Page) {
    let p = p();
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
        logo(ui.painter(), rect);
        ui.label(RichText::new("RustyClicker").font(bold(15.5)));
    });
    ui.add_space(12.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    let clicking = cx.runtime.clicker().is_some_and(|run| run.running());
    if side_item(
        ui,
        icons::MOUSE,
        "Quick clicker",
        "",
        *page == Page::Clicker,
        clicking,
    )
    .clicked()
    {
        cx.cmd(Cmd::OpenClicker);
    }
    ui.add_space(12.0);
    line(ui, 26.0, |ui| {
        ui.add_space(10.0);
        label(ui, "Flows");
        from_right(ui, |ui| {
            if mini_button(ui, icons::ADD, "New flow (Ctrl+N)").clicked() {
                cx.cmd(Cmd::OpenGallery);
            }
        });
    });
    let bottom = 84.0;
    ScrollArea::vertical()
        .id_salt("flows")
        .max_height((ui.available_height() - bottom).max(60.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if docs.is_empty()
                && side_item(
                    ui,
                    icons::ADD,
                    "New flow",
                    "",
                    *page == Page::Gallery,
                    false,
                )
                .clicked()
            {
                cx.cmd(Cmd::OpenGallery);
            }
            let dragged = DragAndDrop::payload::<DraggedFlow>(ui.ctx());
            let mut moved = None;
            for (i, doc) in docs.iter().enumerate() {
                let rect = flow_item(ui, cx, doc, *page == Page::Flow(doc.flow.id.clone()));
                if let Some(dragged) = &dragged
                    && let Some(at) = ui
                        .input(|i| i.pointer.interact_pos())
                        .filter(|at| rect.contains(*at))
                {
                    let after = at.y > rect.center().y;
                    let y = if after {
                        rect.bottom() + 1.0
                    } else {
                        rect.top() - 1.0
                    };
                    ui.painter()
                        .hline(rect.x_range(), y, Stroke::new(2.0, p.accent));
                    if ui.input(|i| i.pointer.any_released()) {
                        moved = Some((dragged.0.clone(), i + usize::from(after)));
                    }
                }
            }
            if let Some((id, to)) = moved
                && let Some(from) = docs.iter().position(|d| d.flow.id == id)
            {
                let doc = docs.remove(from);
                docs.insert(if to > from { to - 1 } else { to }, doc);
            }
        });
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        ui.add_space(10.0);
        if side_item(
            ui,
            icons::SETTINGS,
            "Settings",
            "",
            *page == Page::Settings,
            false,
        )
        .clicked()
        {
            cx.cmd(Cmd::OpenSettings);
        }
        if !cx.runtime.running().is_empty() {
            let key = cx.settings.stop_key;
            let text = if key.is_set() {
                format!("Stop everything ({key})")
            } else {
                "Stop everything".to_owned()
            };
            let width = ui.available_width();
            if button_sized(ui, icons::STOP, &text, Style::Danger, 32.0, width).clicked() {
                cx.runtime.stop_all();
            }
            ui.add_space(4.0);
        }
    });
}

/// The app's mark: a pointer with a spark, painted so it follows the accent color.
pub fn logo(painter: &egui::Painter, rect: Rect) {
    let p = p();
    painter.rect_filled(rect, rect.width() * 0.28, p.accent);
    let at = |x: f32, y: f32| rect.min + vec2(x, y) * rect.width();
    let tip = [
        at(0.30, 0.22),
        at(0.30, 0.76),
        at(0.43, 0.64),
        at(0.52, 0.82),
        at(0.62, 0.77),
        at(0.53, 0.60),
        at(0.71, 0.58),
    ];
    // Two convex pieces, since only convex shapes are filled correctly.
    painter.add(egui::Shape::convex_polygon(
        vec![tip[0], tip[1], tip[2], tip[5], tip[6]],
        p.on_accent,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![tip[2], tip[3], tip[4], tip[5]],
        p.on_accent,
        Stroke::NONE,
    ));
}

fn side_item(
    ui: &mut Ui,
    icon: &str,
    name: &str,
    about: &str,
    chosen: bool,
    running: bool,
) -> egui::Response {
    let p = p();
    let height = if about.is_empty() { 34.0 } else { 46.0 };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, chosen, name));
    let fill = match (chosen, response.hovered()) {
        (true, _) if !p.dark => p.raised,
        (true, _) => p.hover,
        (false, true) if !p.dark => tint(p.raised, 0.5),
        (false, true) => tint(p.hover, 0.6),
        _ => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(rect, 8.0, fill);
    if chosen {
        let bar = Rect::from_min_size(rect.min + vec2(0.0, 10.0), vec2(3.0, height - 20.0));
        ui.painter().rect_filled(bar, 1.5, p.accent);
    }
    let color = if running {
        p.good
    } else if chosen {
        p.accent
    } else {
        p.dim
    };
    let mid = rect.center().y;
    icon_at(
        ui.painter(),
        pos2(rect.left() + 21.0, mid),
        if running { icons::PLAY } else { icon },
        13.5,
        color,
    );
    let right = rect.right()
        - if response.contains_pointer() && !about.is_empty() {
            38.0
        } else {
            8.0
        };
    let clip = ui
        .painter()
        .with_clip_rect(Rect::from_min_max(rect.min, pos2(right, rect.bottom())));
    let y = if about.is_empty() { mid } else { mid - 8.0 };
    clip.text(
        pos2(rect.left() + 38.0, y),
        Align2::LEFT_CENTER,
        name,
        font(13.5),
        p.text,
    );
    if !about.is_empty() {
        let color = if running { p.good } else { p.faint };
        clip.text(
            pos2(rect.left() + 38.0, mid + 9.0),
            Align2::LEFT_CENTER,
            about,
            font(11.5),
            color,
        );
    }
    response
}

fn flow_item(ui: &mut Ui, cx: &mut Cx, doc: &Doc, chosen: bool) -> Rect {
    let flow = &doc.flow;
    let run = cx.runtime.run_of(&flow.id).filter(|run| run.running());
    let about = if let Some(run) = &run {
        let state = if run.paused() { "Paused" } else { "Running" };
        format!("{state} {}", clock(run.elapsed()))
    } else {
        let active: Vec<String> = flow
            .triggers
            .iter()
            .filter(|t| t.on)
            .map(|t| trigger_text(&t.when))
            .collect();
        match active.len() {
            0 => match flow.steps.len() {
                1 => "1 step".to_owned(),
                n => format!("{n} steps"),
            },
            _ => active.join(", "),
        }
    };
    let icon = flow
        .triggers
        .iter()
        .find(|t| t.on)
        .map_or(icons::FLOW, |t| icons::of_trigger(&t.when));
    let response = side_item(ui, icon, &flow.name, &about, chosen, run.is_some());
    let rect = response.rect;
    let id = &flow.id;
    if response.drag_started() {
        DragAndDrop::set_payload(ui.ctx(), DraggedFlow(id.clone()));
    }
    // The run button appears where the mouse is.
    if ui.rect_contains_pointer(rect) {
        let spot =
            Rect::from_center_size(pos2(rect.right() - 21.0, rect.center().y), vec2(28.0, 28.0));
        let (icon, tip) = if run.is_some() {
            (icons::STOP, "Stop")
        } else {
            (icons::PLAY, "Run")
        };
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(spot).id_salt(("run", id)));
        if button_sized(&mut child, icon, "", Style::Quiet, 28.0, 0.0)
            .on_hover_text(tip)
            .clicked()
        {
            cx.runtime.toggle_flow(id);
        }
    }
    if response.clicked() {
        cx.cmd(Cmd::OpenFlow(id.clone()));
    }
    response.context_menu(|ui| flow_menu(ui, cx, id, &flow.name));
    rect
}

fn flow_menu(ui: &mut Ui, cx: &mut Cx, id: &str, name: &str) {
    ui.set_width(230.0);
    if menu_item(ui, icons::COPY, "Duplicate", false).clicked() {
        cx.cmd(Cmd::DuplicateFlow(id.to_owned()));
    }
    if menu_item(ui, icons::EXPORT, "Save as a file…", false).clicked() {
        cx.cmd(Cmd::ExportFlow(id.to_owned()));
    }
    if menu_item(ui, icons::LINK, "Copy command to start it", false)
        .on_hover_text("For a shortcut, the task scheduler or another program")
        .clicked()
    {
        let exe = std::env::current_exe()
            .map(|e| e.display().to_string())
            .unwrap_or_default();
        ui.ctx()
            .copy_text(format!("\"{exe}\" --run \"{}\"", name.replace('"', "")));
        cx.toast("Command copied");
    }
    if menu_item(ui, icons::IMPORT, "Open a flow file…", false).clicked() {
        cx.cmd(Cmd::ImportFlow);
    }
    ui.separator();
    if menu_item(ui, icons::DELETE, "Delete", false).clicked() {
        cx.cmd(Cmd::DeleteFlow(id.to_owned()));
    }
}

// ---------------------------------------------------------------- a flow

pub fn flow_page(
    ui: &mut Ui,
    cx: &mut Cx,
    doc: &mut Doc,
    drawer: &mut Drawer,
    recording: Option<usize>,
) {
    let p = p();
    let run = cx.runtime.run_of(&doc.flow.id);
    let width = (ui.available_width() * 0.36).clamp(290.0, 370.0);
    Panel::right("inspector")
        .default_size(width)
        .size_range(280.0..=460.0)
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(p.panel).inner_margin(Margin {
            left: 6,
            right: 4,
            top: 14,
            bottom: 0,
        }))
        .show(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin {
                        left: 8,
                        right: 14,
                        top: 0,
                        bottom: 20,
                    })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        inspector::show(ui, cx, doc);
                    });
            });
        });
    bottom(ui, cx, doc, drawer, run.as_ref());
    egui::CentralPanel::no_frame()
        .frame(egui::Frame::new().fill(p.panel).inner_margin(Margin {
            left: 16,
            right: 6,
            top: 14,
            bottom: 0,
        }))
        .show(ui, |ui| {
            title(ui, cx, doc);
            controls(ui, cx, doc, run.as_ref(), recording);
            status(ui, cx, doc, run.as_ref());
            ui.add_space(6.0);
            ScrollArea::vertical()
                .id_salt(("steps", &doc.flow.id))
                .auto_shrink(false)
                .show(ui, |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin {
                            left: 0,
                            right: 10,
                            top: 2,
                            bottom: 0,
                        })
                        .show(ui, |ui| {
                            steps::show(ui, cx, doc, run.as_ref());
                        });
                });
        });
}

fn title(ui: &mut Ui, cx: &mut Cx, doc: &mut Doc) {
    line(ui, 34.0, |ui| {
        let width = ui.available_width() - 128.0;
        ui.add(
            TextEdit::singleline(&mut doc.flow.name)
                .id(Id::unique("flow name"))
                .font(bold(21.0))
                .hint_text("Name")
                .frame(egui::Frame::NONE)
                .margin(Margin {
                    left: 2,
                    right: 0,
                    top: 2,
                    bottom: 2,
                })
                .desired_width(width),
        )
        .accessible_name("Flow name");
        from_right(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(8.0);
            let more = icon_button(ui, icons::MORE, "More");
            let (id, name) = (doc.flow.id.clone(), doc.flow.name.clone());
            Popup::menu(&more).show(|ui| flow_menu(ui, cx, &id, &name));
            ui.add_enabled_ui(doc.can_redo(), |ui| {
                if icon_button(ui, icons::REDO, "Redo (Ctrl+Y)").clicked() {
                    doc.redo();
                }
            });
            ui.add_enabled_ui(doc.can_undo(), |ui| {
                if icon_button(ui, icons::UNDO, "Undo (Ctrl+Z)").clicked() {
                    doc.undo();
                }
            });
        });
    });
}

fn controls(
    ui: &mut Ui,
    cx: &mut Cx,
    doc: &mut Doc,
    run: Option<&Arc<RunState>>,
    recording: Option<usize>,
) {
    let p = p();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(7.0, 6.0);
        match run.filter(|run| run.running()) {
            Some(run) => {
                if button(ui, icons::STOP, "Stop", Style::Danger).clicked() {
                    run.request_stop();
                }
                let paused = run.paused();
                let (icon, text) = if paused {
                    (icons::PLAY, "Resume")
                } else {
                    (icons::PAUSE, "Pause")
                };
                if button(ui, icon, text, Style::Normal).clicked() {
                    run.set_paused(!paused);
                    cx.runtime.update_status();
                }
                if paused && button(ui, icons::NEXT, "One step", Style::Normal).clicked() {
                    run.step_once();
                }
            }
            None => {
                let can = !doc.flow.steps.is_empty() && recording.is_none();
                ui.add_enabled_ui(can, |ui| {
                    if button(ui, icons::PLAY, "Run", Style::Primary)
                        .on_hover_text("F5")
                        .clicked()
                    {
                        cx.runtime.start_flow(&doc.flow.id, true);
                    }
                });
                if let Some(count) = recording {
                    let text = format!("End recording ({count})");
                    if button(ui, icons::STOP, &text, Style::Danger).clicked() {
                        cx.cmd(Cmd::ToggleRecording);
                    }
                } else {
                    record_button(ui, cx);
                }
            }
        }
        divider(ui);
        for trigger in &doc.flow.triggers {
            let color = if trigger.on { p.accent } else { p.faint };
            let response = chip(
                ui,
                icons::of_trigger(&trigger.when),
                &trigger_text(&trigger.when),
                color,
                Sense::click(),
            );
            if response.on_hover_text("What starts this flow").clicked() {
                doc.selection.clear();
            }
        }
        inspector::add_trigger(ui, &mut doc.flow.triggers);
        if doc.flow.triggers.is_empty() {
            dim(ui, "Hotkey or schedule");
        }
    });
}

fn record_button(ui: &mut Ui, cx: &mut Cx) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let key = cx.settings.record_key;
        let tip = if key.is_set() { format!("Do it once, then press {key}") } else { "Do it once".to_owned() };
        if button(ui, icons::RECORD, "Record", Style::Normal).on_hover_text(tip).clicked() {
            cx.cmd(Cmd::ToggleRecording);
        }
        let more = mini_button(ui, icons::DOWN, "Recording options");
        Popup::menu(&more).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_width(270.0);
            switch(ui, &mut cx.settings.record_pictures, "Remember what I click, not where");
            dim(ui, "Takes a small picture at each click, so the flow still works when windows move.");
            ui.add_space(4.0);
            switch(ui, &mut cx.settings.record_timing, "Keep my pauses");
        });
    });
}

/// How the last run went, and what is wrong with the flow.
fn status(ui: &mut Ui, cx: &mut Cx, doc: &mut Doc, run: Option<&Arc<RunState>>) {
    let p = p();
    if let Some(run) = run.filter(|r| !r.running())
        && let Some(outcome) = run.outcome()
    {
        let (icon, color) = match &outcome {
            Outcome::Finished(_) => (icons::CHECK, p.good),
            Outcome::Stopped | Outcome::Corner => (icons::STOP, p.dim),
            Outcome::Failed { .. } => (icons::ERROR, p.bad),
        };
        let mut text = outcome.describe();
        if run.elapsed().as_millis() > 500 {
            text = format!("{text}  ·  {}", clock(run.elapsed()));
        }
        ui.add_space(2.0);
        let response = ui.scope(|ui| {
            ui.set_width(ui.available_width() - 10.0);
            banner(ui, icon, &text, color)
        });
        if let Outcome::Failed {
            step: Some(step),
            message,
        } = &outcome
        {
            if response.inner.on_hover_text("Show the step").clicked() {
                doc.reveal(*step);
            }
            if message.contains("as administrator") && !cx.elevated {
                ui.add_space(2.0);
                if button(ui, icons::SHIELD, "Restart as administrator", Style::Normal).clicked() {
                    cx.cmd(Cmd::RestartAsAdmin);
                }
            }
        }
    }
    let n = doc.problems.len();
    let running = run.is_some_and(|r| r.running());
    if n > 0 && !running {
        let text = if n == 1 {
            "1 step needs attention".to_owned()
        } else {
            format!("{n} steps need attention")
        };
        if chip(ui, icons::WARNING, &text, p.warn, Sense::click())
            .on_hover_text("Show the next one")
            .clicked()
        {
            let now = doc
                .single()
                .and_then(|id| doc.problems.iter().position(|(s, _)| *s == id));
            let next = now.map_or(0, |i| (i + 1) % n);
            doc.reveal(doc.problems[next].0);
        }
    }
}

/// Activity and variables, below the steps.
fn bottom(
    ui: &mut Ui,
    cx: &mut Cx,
    doc: &mut Doc,
    drawer: &mut Drawer,
    run: Option<&Arc<RunState>>,
) {
    let p = p();
    let frame = egui::Frame::new().fill(p.panel).inner_margin(Margin {
        left: 16,
        right: 10,
        top: 4,
        bottom: 4,
    });
    let id = doc.flow.id.clone();
    let tabs = |ui: &mut Ui, drawer: &mut Drawer, cx: &Cx| {
        line(ui, 28.0, |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (which, name) in [(Drawer::Log, "Activity"), (Drawer::Vars, "Variables")] {
                let on = *drawer == which;
                let color = if on { p.text } else { p.dim };
                let response = ui.add(
                    egui::Button::new(RichText::new(name).size(12.5).color(color))
                        .fill(if on { p.hover } else { Color32::TRANSPARENT })
                        .stroke(Stroke::NONE),
                );
                if response.clicked() {
                    *drawer = if on { Drawer::Closed } else { which };
                }
            }
            if *drawer == Drawer::Closed {
                ui.add_space(8.0);
                let last = cx.runtime.with_log(|log, _| {
                    log.iter()
                        .rev()
                        .find(|l| l.flow == id)
                        .map(|l| (l.level, l.text.clone()))
                });
                if let Some((level, text)) = last {
                    let text = RichText::new(text.lines().next().unwrap_or(""))
                        .size(12.0)
                        .color(level_look(level).1);
                    ui.add(egui::Label::new(text).truncate());
                }
            } else {
                from_right(ui, |ui| {
                    if mini_button(ui, icons::DOWN, "Close").clicked() {
                        *drawer = Drawer::Closed;
                    }
                    if *drawer == Drawer::Log && mini_button(ui, icons::DELETE, "Clear").clicked() {
                        cx.runtime.clear_log();
                    }
                });
            }
        });
    };
    if *drawer == Drawer::Closed {
        Panel::bottom("drawer closed")
            .exact_size(36.0)
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| tabs(ui, drawer, cx));
        return;
    }
    Panel::bottom("drawer")
        .default_size(190.0)
        .size_range(110.0..=420.0)
        .resizable(true)
        .frame(frame)
        .show(ui, |ui| {
            tabs(ui, drawer, cx);
            match *drawer {
                Drawer::Log => log(ui, cx, doc),
                Drawer::Vars => vars(ui, run),
                Drawer::Closed => {}
            }
        });
}

fn level_look(level: Level) -> (&'static str, Color32) {
    let p = p();
    match level {
        Level::Info => ("\u{E915}", p.dim),
        Level::Note => (icons::EDIT, p.text),
        Level::Problem => (icons::WARNING, p.bad),
        Level::Good => (icons::CHECK, p.good),
    }
}

fn log(ui: &mut Ui, cx: &mut Cx, doc: &mut Doc) {
    let id = doc.flow.id.clone();
    let lines: Vec<_> = cx.runtime.with_log(|log, _| {
        log.iter()
            .filter(|l| l.flow == id || l.flow.is_empty())
            .cloned()
            .collect()
    });
    if lines.is_empty() {
        dim(ui, "What the flow does shows up here.");
        return;
    }
    ui.spacing_mut().item_spacing.y = 1.0;
    ScrollArea::vertical()
        .auto_shrink(false)
        .stick_to_bottom(true)
        .show_rows(ui, 21.0, lines.len(), |ui, range| {
            for line in &lines[range] {
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::click());
                if response.hovered() && line.step.is_some() {
                    ui.painter().rect_filled(rect, 4.0, tint(p().hover, 0.7));
                }
                let (icon, color) = level_look(line.level);
                let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                let y = rect.center().y;
                painter.text(
                    pos2(rect.left() + 2.0, y),
                    Align2::LEFT_CENTER,
                    &line.time,
                    mono(11.0),
                    p().faint,
                );
                icon_at(&painter, pos2(rect.left() + 72.0, y), icon, 11.0, color);
                let text = line.text.replace('\n', " ⏎ ");
                painter.text(
                    pos2(rect.left() + 86.0, y),
                    Align2::LEFT_CENTER,
                    text,
                    font(12.5),
                    color,
                );
                if response.clicked()
                    && let Some(step) = line.step
                {
                    doc.reveal(step);
                }
                if line.text.len() > 80 {
                    response.on_hover_text(&line.text);
                }
            }
        });
}

fn vars(ui: &mut Ui, run: Option<&Arc<RunState>>) {
    let list = run.map(|r| r.vars()).unwrap_or_default();
    if list.is_empty() {
        dim(
            ui,
            "The values of all variables show up here while the flow runs.",
        );
        return;
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        egui::Grid::new("vars")
            .num_columns(2)
            .spacing(vec2(18.0, 4.0))
            .show(ui, |ui| {
                for (name, value) in list {
                    ui.label(RichText::new(name).font(mono(12.0)).color(p().accent));
                    let text = value.to_string();
                    let short: String = text.replace('\n', " ⏎ ").chars().take(200).collect();
                    let shown = ui.add(
                        egui::Label::new(RichText::new(short).font(mono(12.0)))
                            .truncate()
                            .sense(Sense::click()),
                    );
                    if shown.on_hover_text("Click to copy").clicked() {
                        ui.ctx().copy_text(text);
                    }
                    ui.end_row();
                }
            });
    });
}

// ---------------------------------------------------------------- quick clicker

pub struct TestPad {
    clicks: u64,
    recent: std::collections::VecDeque<Instant>,
    interval_text: Option<String>,
}

impl TestPad {
    pub fn new() -> Self {
        Self {
            clicks: 0,
            recent: std::collections::VecDeque::new(),
            interval_text: None,
        }
    }
}

fn page_frame(ui: &mut Ui, id: &str, width: f32, add: impl FnOnce(&mut Ui)) {
    egui::CentralPanel::no_frame()
        .frame(egui::Frame::new().fill(p().panel))
        .show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt(id)
                .auto_shrink(false)
                .show(ui, |ui| {
                    let side = ((ui.available_width() - width) / 2.0).max(22.0);
                    let full = ui.available_width();
                    ui.horizontal_top(|ui| {
                        ui.add_space(side);
                        ui.vertical(|ui| {
                            ui.set_width(full - side * 2.0);
                            ui.add_space(18.0);
                            add(ui);
                            ui.add_space(30.0);
                        });
                    });
                });
        });
}

pub fn gallery_page(ui: &mut Ui, cx: &mut Cx) {
    page_frame(ui, "gallery", 900.0, |ui| super::catalog::gallery(ui, cx));
}

pub fn clicker_page(ui: &mut Ui, cx: &mut Cx, pad: &mut TestPad) {
    page_frame(ui, "clicker", 760.0, |ui| {
        let run = cx.runtime.clicker();
        let running = run.as_ref().is_some_and(|r| r.running());
        hero(ui, cx, run.as_ref(), running);
        ui.add_space(12.0);
        // Two columns when there is room.
        if ui.available_width() > 620.0 {
            ui.columns(2, |columns| {
                speed(&mut columns[0], cx, pad);
                columns[0].add_space(6.0);
                place(&mut columns[0], cx);
                what(&mut columns[1], cx);
                columns[1].add_space(6.0);
                test_pad(&mut columns[1], cx, pad);
            });
        } else {
            speed(ui, cx, pad);
            what(ui, cx);
            place(ui, cx);
            test_pad(ui, cx, pad);
        }
    });
}

fn hero(ui: &mut Ui, cx: &mut Cx, run: Option<&Arc<RunState>>, running: bool) {
    let p = p();
    let key = cx.settings.clicker.hotkey;
    let hold = cx.settings.clicker.mode == ClickMode::Hold;
    let accent = if running { p.good } else { p.accent };
    egui::Frame::new()
        .fill(tint(accent, if p.dark { 0.10 } else { 0.08 }))
        .stroke(Stroke::new(1.0, tint(accent, 0.35)))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(24, 20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - 170.0).max(200.0));
                    let title = if running { "Clicking" } else { "Quick clicker" };
                    ui.label(RichText::new(title).font(bold(24.0)));
                    let text = match (running, run) {
                        (true, Some(run)) => {
                            format!("{} clicks, {:.0} per second", run.clicks(), run.rate())
                        }
                        (_, Some(run)) if run.clicks() > 0 => {
                            format!(
                                "Last time: {} clicks in {}",
                                run.clicks(),
                                clock(run.elapsed())
                            )
                        }
                        _ if !key.is_set() => "Set a hotkey to use it in any program.".to_owned(),
                        _ if hold => format!("Hold {key} in any program to click."),
                        _ => format!("Press {key} in any program to start and stop."),
                    };
                    dim(ui, text);
                    if let Some(Outcome::Failed { message, .. }) = run.and_then(|r| r.outcome()) {
                        ui.label(RichText::new(&message).size(12.5).color(p.bad));
                        if message.contains("as administrator")
                            && !cx.elevated
                            && button(ui, icons::SHIELD, "Restart as administrator", Style::Normal)
                                .clicked()
                        {
                            cx.cmd(Cmd::RestartAsAdmin);
                        }
                    }
                });
                from_right(ui, |ui| {
                    if hold && !running {
                        return;
                    }
                    let (icon, text, look) = if running {
                        (icons::STOP, "Stop", Style::Danger)
                    } else {
                        (icons::PLAY, "Start in 3 s", Style::Primary)
                    };
                    if button_sized(ui, icon, text, look, 42.0, 140.0).clicked() {
                        if running {
                            cx.runtime.toggle_clicker();
                        } else {
                            // Otherwise it would click this very button.
                            cx.runtime.start_clicker_soon();
                        }
                    }
                });
            });
        });
}

fn speed(ui: &mut Ui, cx: &mut Cx, pad: &mut TestPad) {
    card(ui, "Speed", |ui| {
        let config = &mut cx.settings.clicker;
        let mut fastest = config.interval_ms <= 0.0;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!fastest, |ui| {
                let id = Id::unique("interval");
                let mut text = pad
                    .interval_text
                    .clone()
                    .unwrap_or_else(|| pretty_ms(config.interval_ms));
                let response = ui
                    .add(
                        TextEdit::singleline(&mut text)
                            .id(id)
                            .font(bold(17.0))
                            .margin(vec2(10.0, 7.0))
                            .desired_width(110.0),
                    )
                    .accessible_name("Time between clicks");
                if response.changed() {
                    let plain = text.trim().parse::<f64>().ok().map(|ms| ms / 1000.0);
                    let seconds = plain.or_else(|| expr::eval_seconds(&text, &|_| None).ok());
                    if let Some(seconds) = seconds.filter(|s| *s > 0.0) {
                        config.interval_ms = seconds * 1000.0;
                    }
                    pad.interval_text = Some(text);
                }
                if response.lost_focus() {
                    pad.interval_text = None;
                }
                response.on_hover_text("Milliseconds, or with a unit: 250 ms, 1.5 s, 2 min");
            });
            let rate = 1000.0 / config.interval_ms;
            let text = match rate {
                _ if fastest => "as fast as Windows can".to_owned(),
                r if r >= 1.0 => {
                    format!("between clicks, {} per second", (r * 10.0).round() / 10.0)
                }
                r if r * 60.0 >= 1.0 => {
                    format!("between clicks, {} per minute", (r * 600.0).round() / 10.0)
                }
                _ => "between clicks".to_owned(),
            };
            dim(ui, text);
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            for (name, ms) in [
                ("10/s", 100.0),
                ("20/s", 50.0),
                ("50/s", 20.0),
                ("100/s", 10.0),
                ("1 s", 1000.0),
                ("1 min", 60_000.0),
            ] {
                let on = !fastest && config.interval_ms == ms;
                let color = if on { p().accent } else { p().dim };
                if chip(ui, "", name, color, Sense::click()).clicked() {
                    config.interval_ms = ms;
                    pad.interval_text = None;
                    fastest = false;
                }
            }
        });
        if switch(ui, &mut fastest, "As fast as possible").changed() {
            config.interval_ms = if fastest { 0.0 } else { 100.0 };
        }
        let mut vary = config.jitter_ms > 0.0;
        if switch(ui, &mut vary, "Vary the time").changed() {
            config.jitter_ms = if vary {
                (config.interval_ms * 0.3).max(5.0).round()
            } else {
                0.0
            };
        }
        if vary {
            ui.horizontal(|ui| {
                dim(ui, "Up to");
                ui.add(
                    egui::DragValue::new(&mut config.jitter_ms)
                        .range(1.0..=60_000.0)
                        .max_decimals(0)
                        .suffix(" ms"),
                )
                .accessible_name("Variation");
                dim(ui, "more or less");
            });
        }
    });
}

fn pretty_ms(ms: f64) -> String {
    let short = |n: f64| format!("{}", (n * 100.0).round() / 100.0);
    match ms {
        ms if ms <= 0.0 => "0 ms".to_owned(),
        ms if ms < 1000.0 => format!("{} ms", short(ms)),
        ms if ms < 60_000.0 => format!("{} s", short(ms / 1000.0)),
        ms => format!("{} min", short(ms / 60_000.0)),
    }
}

fn what(ui: &mut Ui, cx: &mut Cx) {
    card(ui, "What and how", |ui| {
        let mut is_key = matches!(cx.settings.clicker.what, ClickWhat::Key(_));
        if segmented(ui, &mut is_key, &[(false, "Mouse button"), (true, "Key")]) {
            cx.settings.clicker.what = if is_key {
                ClickWhat::Key(crate::keys::Combo::key(0x20))
            } else {
                ClickWhat::Mouse {
                    button: Button::Left,
                    double: false,
                }
            };
        }
        match cx.settings.clicker.what {
            ClickWhat::Mouse {
                mut button,
                mut double,
            } => {
                segmented(
                    ui,
                    &mut button,
                    &[
                        (Button::Left, "Left"),
                        (Button::Right, "Right"),
                        (Button::Middle, "Middle"),
                    ],
                );
                switch(ui, &mut double, "Double clicks");
                cx.settings.clicker.what = ClickWhat::Mouse { button, double };
            }
            ClickWhat::Key(mut keys) => {
                hotkey(ui, cx, Id::unique("click key"), &mut keys, true);
                cx.settings.clicker.what = ClickWhat::Key(keys);
            }
        }
        ui.add_space(4.0);
        label(ui, "Hotkey");
        let mut keys = cx.settings.clicker.hotkey;
        ui.horizontal(|ui| {
            hotkey(ui, cx, Id::unique("clicker hotkey"), &mut keys, false);
            let modes = [
                (ClickMode::Toggle, "On / off"),
                (ClickMode::Hold, "While held"),
            ];
            segmented(ui, &mut cx.settings.clicker.mode, &modes);
        });
        hotkey_note(ui, cx, keys, "the quick clicker");
        cx.settings.clicker.hotkey = keys;
    });
}

fn place(ui: &mut Ui, cx: &mut Cx) {
    card(ui, "Where and how long", |ui| {
        let id = Id::unique("clicker point");
        let mut fixed = cx.settings.clicker.at.is_some();
        if segmented(
            ui,
            &mut fixed,
            &[(false, "At the mouse"), (true, "At a fixed point")],
        ) {
            if fixed {
                cx.pick(id, picker::Mode::Point);
            } else {
                cx.settings.clicker.at = None;
            }
        }
        if let Some(picker::Picked::Point { x, y, .. }) = cx.take_picked(id) {
            cx.settings.clicker.at = Some((x, y));
        }
        if let Some((x, y)) = cx.settings.clicker.at {
            ui.horizontal(|ui| {
                dim(ui, format!("{x}, {y}"));
                if button_sized(ui, icons::TARGET, "Pick again", Style::Quiet, 24.0, 0.0).clicked()
                {
                    cx.pick(id, picker::Mode::Point);
                }
            });
        }
        let config = &mut cx.settings.clicker;
        let mut spread = config.scatter > 0;
        if switch(ui, &mut spread, "Spread the clicks a little").changed() {
            config.scatter = if spread { 6 } else { 0 };
        }
        if spread {
            ui.horizontal(|ui| {
                dim(ui, "Up to");
                ui.add(
                    egui::DragValue::new(&mut config.scatter)
                        .range(1..=500)
                        .suffix(" px"),
                )
                .accessible_name("Spread");
                dim(ui, "around it");
            });
        }
        let mut limited = config.limit > 0;
        if switch(ui, &mut limited, "Stop after some clicks").changed() {
            config.limit = if limited { 100 } else { 0 };
        }
        if limited {
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut config.limit).range(1..=1_000_000_000u64))
                    .accessible_name("Number of clicks");
                dim(ui, "clicks");
            });
        }
    });
}

fn test_pad(ui: &mut Ui, cx: &Cx, pad: &mut TestPad) {
    let p = p();
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 118.0), Sense::click());
    let now = Instant::now();
    // Counted from the raw events: several clicks can arrive within one frame.
    let hits = ui.input(|i| {
        i.events
            .iter()
            .filter(|e| matches!(e, egui::Event::PointerButton { pos, pressed: true, .. } if rect.contains(*pos)))
            .count()
    });
    pad.clicks += hits as u64;
    pad.recent.extend(std::iter::repeat_n(now, hits));
    while pad
        .recent
        .front()
        .is_some_and(|t| now.duration_since(*t).as_secs_f32() > 1.0)
    {
        pad.recent.pop_front();
    }
    let rate = pad.recent.len();
    if rate > 0 {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    let hot = (rate as f32 / 30.0).min(1.0);
    let fill = p.field.lerp_to_gamma(p.accent, 0.06 + 0.25 * hot);
    let border = if response.hovered() { p.accent } else { p.line };
    ui.painter().rect(
        rect,
        11.0,
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    let (big, small) = if pad.clicks == 0 {
        let key = cx.settings.clicker.hotkey;
        let how = if key.is_set() {
            format!("Put the mouse here and press {key}")
        } else {
            "Click here".to_owned()
        };
        ("Try it".to_owned(), how)
    } else {
        (pad.clicks.to_string(), format!("{rate} in the last second"))
    };
    ui.painter().text(
        rect.center() - vec2(0.0, 11.0),
        Align2::CENTER_CENTER,
        big,
        bold(24.0),
        p.text,
    );
    ui.painter().text(
        rect.center() + vec2(0.0, 18.0),
        Align2::CENTER_CENTER,
        small,
        font(12.5),
        p.dim,
    );
    if pad.clicks > 0 {
        let corner = Rect::from_min_size(rect.right_top() + vec2(-32.0, 6.0), vec2(26.0, 26.0));
        let reset = ui.interact(corner, Id::unique("reset pad"), Sense::click());
        icon_at(
            ui.painter(),
            corner.center(),
            "\u{E72C}",
            12.0,
            if reset.hovered() { p.text } else { p.faint },
        );
        if reset.clicked() {
            *pad = TestPad::new();
        }
    }
}

// ---------------------------------------------------------------- settings

pub fn settings_page(
    ui: &mut Ui,
    cx: &mut Cx,
    folder: &std::path::Path,
    autostart: &mut Option<bool>,
) {
    page_frame(ui, "settings", 660.0, |ui| {
        ui.label(RichText::new("Settings").font(bold(24.0)));
        ui.add_space(8.0);
        card(ui, "Appearance", |ui| {
            ui.horizontal(|ui| {
                segmented(
                    ui,
                    &mut cx.settings.dark,
                    &[(true, "Dark"), (false, "Light")],
                );
                ui.add_space(12.0);
                for accent in [
                    Accent::Rust,
                    Accent::Blue,
                    Accent::Green,
                    Accent::Violet,
                    Accent::Gold,
                ] {
                    let color = super::theme::Palette::new(cx.settings.dark, accent).accent;
                    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                    ui.painter().circle_filled(rect.center(), 8.5, color);
                    if cx.settings.accent == accent {
                        ui.painter()
                            .circle_stroke(rect.center(), 11.5, Stroke::new(1.5, p().text));
                    }
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{accent:?}"))
                    });
                    if response.on_hover_text(format!("{accent:?}")).clicked() {
                        cx.settings.accent = accent;
                    }
                }
            });
            switch(ui, &mut cx.settings.always_on_top, "Keep the window on top");
        });
        ui.add_space(6.0);
        card(ui, "Hotkeys", |ui| {
            let mut stop = cx.settings.stop_key;
            let mut record = cx.settings.record_key;
            for (name, id, keys, own) in [
                (
                    "Stop everything",
                    "stop key",
                    &mut stop,
                    "stopping everything",
                ),
                (
                    "Start and end a recording",
                    "record key",
                    &mut record,
                    "recording",
                ),
            ] {
                line(ui, 34.0, |ui| {
                    ui.label(name);
                    from_right(ui, |ui| {
                        let left = egui::Layout::left_to_right(egui::Align::Center);
                        let size = vec2(140.0, 32.0);
                        ui.allocate_ui_with_layout(size, left, |ui| {
                            hotkey(ui, cx, Id::unique(id), keys, false)
                        });
                    });
                });
                hotkey_note(ui, cx, *keys, own);
            }
            (cx.settings.stop_key, cx.settings.record_key) = (stop, record);
            dim(
                ui,
                "They work in every program. The quick clicker and each flow have their own.",
            );
        });
        ui.add_space(6.0);
        card(ui, "While a flow runs", |ui| {
            switch(
                ui,
                &mut cx.settings.hide_while_running,
                "Get this window out of the way",
            );
            switch(
                ui,
                &mut cx.settings.show_status,
                "Show what is running at the top of the screen",
            );
            switch(
                ui,
                &mut cx.settings.corner_stop,
                "Stop when I push the mouse into a corner of the screen",
            );
        });
        ui.add_space(6.0);
        card(ui, "In the background", |ui| {
            switch(
                ui,
                &mut cx.settings.close_to_tray,
                "Closing the window keeps RustyClicker in the tray",
            );
            let on = autostart.get_or_insert_with(files::starts_with_windows);
            if switch(ui, on, "Start with Windows").changed()
                && let Err(e) = files::set_start_with_windows(*on)
            {
                cx.toast_bad(e);
                *autostart = None;
            }
            dim(
                ui,
                "Hotkeys, schedules and other triggers only work while RustyClicker runs.",
            );
        });
        ui.add_space(6.0);
        card(ui, "Finding images", |ui| {
            ui.horizontal(|ui| {
                ui.label("Processor cores to use");
                segmented(
                    ui,
                    &mut cx.settings.match_threads,
                    &[(1, "1"), (2, "2"), (4, "4"), (8, "8")],
                );
            });
            dim(
                ui,
                "More finds images faster, fewer leaves more for your game.",
            );
        });
        ui.add_space(6.0);
        card(ui, "Programs that run as administrator", |ui| {
            if cx.elevated {
                dim(
                    ui,
                    "RustyClicker runs as administrator, so it can click everywhere.",
                );
            } else {
                dim(
                    ui,
                    "Windows ignores clicks and keys sent to them unless RustyClicker runs as administrator too.",
                );
                ui.add_space(2.0);
                if button(ui, icons::SHIELD, "Restart as administrator", Style::Normal).clicked() {
                    cx.cmd(Cmd::RestartAsAdmin);
                }
            }
        });
        ui.add_space(6.0);
        card(ui, "Your data", |ui| {
            dim(ui, folder.display().to_string());
            ui.horizontal(|ui| {
                if button(ui, icons::FOLDER, "Open folder", Style::Normal).clicked() {
                    let _ = std::process::Command::new("explorer").arg(folder).spawn();
                }
                if button(ui, icons::IMPORT, "Open a flow file", Style::Normal).clicked() {
                    cx.cmd(Cmd::ImportFlow);
                }
            });
        });
        ui.add_space(8.0);
        dim(ui, concat!("RustyClicker ", env!("CARGO_PKG_VERSION")));
    });
}
