//! Every kind of step, with its name, a one-line explanation and sensible starting values.

use super::{
    cx::{Cmd, Cx},
    icons,
    theme::{bold, font, p, tint},
    widgets::icon_at,
};
use crate::{
    flow::{Kind, *},
    keys::Combo,
};
use eframe::egui::{self, Align2, Color32, Key, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

pub struct Entry {
    pub name: &'static str,
    pub about: &'static str,
    /// Other words people may search for.
    words: &'static str,
    pub make: fn() -> Action,
}

const fn e(
    name: &'static str,
    about: &'static str,
    words: &'static str,
    make: fn() -> Action,
) -> Entry {
    Entry {
        name,
        about,
        words,
        make,
    }
}

fn t(text: &str) -> String {
    text.to_owned()
}
fn click(target: Target) -> Action {
    Action::Click {
        target,
        button: Button::Left,
        kind: ClickKind::Single,
        times: t("1"),
        wait: t("10"),
    }
}
fn no_point() -> Target {
    Target::Point {
        x: String::new(),
        y: String::new(),
        window: false,
    }
}
fn image_target() -> Target {
    Target::Image {
        look: Look::default(),
        dx: 0,
        dy: 0,
    }
}
fn image_cond() -> Cond {
    Cond::one(Check::Image {
        look: Look::default(),
    })
}

pub const ENTRIES: &[Entry] = &[
    e(
        "Click",
        "At a point, the mouse, or a color",
        "press tap mouse button point position double right",
        || click(no_point()),
    ),
    e(
        "Click an image",
        "Finds a picture on the screen",
        "picture find look visual template icon",
        || click(image_target()),
    ),
    e(
        "Click words",
        "Finds text on the screen (OCR)",
        "text ocr read find label",
        || {
            click(Target::Text {
                text: String::new(),
                area: Area::Everywhere,
            })
        },
    ),
    e(
        "Move the mouse",
        "Hover without clicking",
        "hover cursor pointer",
        || Action::Move {
            target: no_point(),
            seconds: t("0.2"),
            wait: t("10"),
        },
    ),
    e("Drag", "Hold, move, let go", "drop select slider", || {
        Action::Drag {
            from: no_point(),
            to: no_point(),
            seconds: t("0.4"),
            wait: t("10"),
        }
    }),
    e("Scroll", "Turn the mouse wheel", "wheel page", || {
        Action::Scroll {
            amount: t("3"),
            sideways: false,
        }
    }),
    e(
        "Type text",
        "Letters, {variables}, whole paragraphs",
        "write keyboard enter paste input",
        || Action::Type {
            text: String::new(),
            paste: false,
            delay: String::new(),
        },
    ),
    e(
        "Press keys",
        "Enter, Ctrl+C, media keys",
        "hotkey shortcut keyboard combination enter tab",
        || Action::Keys {
            keys: Combo::default(),
            kind: KeyKind::Press,
            times: t("1"),
        },
    ),
    e(
        "Wait",
        "A fixed or random time",
        "sleep delay pause seconds",
        || Action::Wait {
            seconds: t("1"),
            up_to: String::new(),
        },
    ),
    e(
        "Wait until",
        "Something appears, changes or opens",
        "sleep image visible appears condition",
        || Action::WaitUntil {
            cond: image_cond(),
            timeout: t("30"),
        },
    ),
    e(
        "If",
        "Do steps only when something is true",
        "condition else otherwise when check compare",
        || Action::If {
            cond: image_cond(),
            yes: Vec::new(),
            no: Vec::new(),
        },
    ),
    e(
        "Repeat",
        "Some times, or until stopped",
        "loop again forever times",
        || Action::Repeat {
            times: String::new(),
            body: Vec::new(),
        },
    ),
    e(
        "While",
        "Repeat as long as something is true",
        "loop condition until",
        || Action::While {
            cond: image_cond(),
            body: Vec::new(),
        },
    ),
    e(
        "For each",
        "Lines, files, CSV rows, images on screen",
        "loop list table excel spreadsheet every",
        || Action::ForEach {
            var: t("item"),
            items: Items::Lines {
                text: String::new(),
            },
            body: Vec::new(),
        },
    ),
    e(
        "Run another flow",
        "Then carry on here",
        "call subroutine function reuse",
        || Action::Call {
            flow: String::new(),
        },
    ),
    e(
        "Leave the loop",
        "Carry on after it",
        "break exit end",
        || Action::Break,
    ),
    e(
        "Next round",
        "Skip the rest of this round",
        "continue skip loop",
        || Action::Continue,
    ),
    e(
        "Stop the flow",
        "End here, with a message",
        "exit quit end finish",
        || Action::Stop {
            message: String::new(),
        },
    ),
    e(
        "Set a variable",
        "Keep a number, a text or a calculation",
        "calculate math count let assign",
        || Action::Set {
            var: t("count"),
            value: t("count + 1"),
            calc: true,
        },
    ),
    e(
        "Read text",
        "From the screen into a variable (OCR)",
        "ocr screen number recognize",
        || Action::ReadText {
            var: t("text"),
            area: Area::Everywhere,
        },
    ),
    e(
        "Read a color",
        "Of a pixel, into a variable",
        "pixel eyedropper",
        || Action::ReadColor {
            var: t("color"),
            target: no_point(),
        },
    ),
    e(
        "Ask me",
        "A question while the flow runs",
        "input prompt question dialog",
        || Action::Ask {
            question: String::new(),
            var: t("answer"),
            default: String::new(),
        },
    ),
    e(
        "Get the clipboard",
        "What was copied last",
        "paste copy",
        || Action::GetClipboard { var: t("copied") },
    ),
    e("Set the clipboard", "Copy a text", "copy", || {
        Action::SetClipboard {
            text: String::new(),
        }
    }),
    e("Read a file", "Into a variable", "load open text", || {
        Action::ReadFile {
            path: String::new(),
            var: t("content"),
        }
    }),
    e(
        "Write a file",
        "Save or add a line of text",
        "save log append csv",
        || Action::WriteFile {
            path: String::new(),
            text: String::new(),
            append: true,
        },
    ),
    e(
        "Open",
        "A program, file, folder or web page",
        "start launch run url browser",
        || Action::Open {
            what: String::new(),
            args: String::new(),
        },
    ),
    e(
        "Window",
        "Switch to, resize or close a window",
        "focus activate minimize maximize move",
        || Action::Window {
            title: String::new(),
            op: WindowOp::Focus,
            wait: t("10"),
        },
    ),
    e(
        "Run a command",
        "And keep what it prints",
        "cmd powershell terminal script shell",
        || Action::Command {
            command: String::new(),
            var: String::new(),
        },
    ),
    e(
        "Web request",
        "Call a web address or webhook",
        "http api webhook discord url get post",
        || Action::Http {
            method: t("GET"),
            url: String::new(),
            body: String::new(),
            var: String::new(),
        },
    ),
    e(
        "Screenshot",
        "Save the screen as a PNG",
        "capture image picture",
        || Action::Screenshot {
            path: t("%USERPROFILE%\\Pictures\\{now(\"yyyy-MM-dd HH-mm-ss\")}.png"),
            area: Area::Everywhere,
        },
    ),
    e(
        "Notify me",
        "A Windows notification or a log line",
        "message alert tell log print",
        || Action::Tell {
            text: String::new(),
            how: Tell::Notification,
        },
    ),
    e(
        "Play a sound",
        "Done, alert or error",
        "beep alarm audio",
        || Action::PlaySound { sound: Sound::Done },
    ),
    e(
        "Group",
        "Give a few steps a name",
        "folder section organize",
        || Action::Group {
            name: t("Group"),
            body: Vec::new(),
        },
    ),
    e("Comment", "A note between the steps", "note remark", || {
        Action::Comment {
            text: String::new(),
        }
    }),
];

const KINDS: [(Kind, &str); 7] = [
    (Kind::Mouse, "Mouse"),
    (Kind::Keyboard, "Keyboard"),
    (Kind::Wait, "Waiting"),
    (Kind::Logic, "Logic"),
    (Kind::Data, "Data"),
    (Kind::System, "Computer"),
    (Kind::Note, "Order"),
];

pub fn name_of(action: &Action) -> &'static str {
    let same = |e: &&Entry| std::mem::discriminant(&(e.make)()) == std::mem::discriminant(action);
    ENTRIES.iter().find(same).map_or("Step", |e| e.name)
}

fn score(entry: &Entry, query: &str) -> Option<u32> {
    let name = entry.name.to_lowercase();
    let everything = format!("{name} {} {}", entry.about.to_lowercase(), entry.words);
    if !query
        .split_whitespace()
        .all(|word| everything.contains(word))
    {
        return None;
    }
    Some(if name.starts_with(query) {
        0
    } else if name.contains(query) {
        1
    } else if entry.words.split(' ').any(|w| w.starts_with(query)) {
        2
    } else {
        3
    })
}

/// The "add a step" window.
pub struct Chooser {
    pub place: Place,
    query: String,
    chosen: usize,
}

impl Chooser {
    pub fn new(place: Place) -> Self {
        Self {
            place,
            query: String::new(),
            chosen: 0,
        }
    }

    /// Returns `Some(None)` when closed without a choice.
    pub fn show(&mut self, cx: &mut Cx) -> Option<Option<Action>> {
        let ctx = cx.egui.clone();
        let mut result = None;
        let modal = egui::Modal::new(egui::Id::unique("choose step")).show(&ctx, |ui| {
            // Leaves room around it even in a small window.
            let room = ui.ctx().content_rect().size();
            ui.set_width((room.x - 80.0).clamp(320.0, 760.0));
            let search = egui::TextEdit::singleline(&mut self.query)
                .hint_text("Search: click, loop, text, file…")
                .font(font(15.0))
                .margin(vec2(12.0, 9.0))
                .desired_width(f32::INFINITY);
            let response = ui.add(search).accessible_name("Search steps");
            response.request_focus();
            if response.changed() {
                self.chosen = 0;
            }
            ui.add_space(6.0);
            let query = self.query.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .max_height((room.y - 180.0).clamp(150.0, 640.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if query.is_empty() {
                        result = self.by_kind(ui);
                    } else {
                        result = self.found(ui, &query);
                    }
                });
        });
        if modal.should_close() && result.is_none() {
            result = Some(None);
        }
        result
    }

    fn found(&mut self, ui: &mut Ui, query: &str) -> Option<Option<Action>> {
        let mut hits: Vec<(u32, &Entry)> = ENTRIES
            .iter()
            .filter_map(|e| Some((score(e, query)?, e)))
            .collect();
        hits.sort_by_key(|(score, _)| *score);
        if hits.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                super::widgets::dim(ui, "Nothing matches. Try another word.")
            });
            ui.add_space(20.0);
            return None;
        }
        let (down, up, enter) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::Enter),
            )
        });
        self.chosen = (self.chosen + usize::from(down))
            .min(hits.len() - 1)
            .saturating_sub(usize::from(up));
        let mut result = None;
        for (i, (_, entry)) in hits.iter().enumerate() {
            let width = ui.available_width();
            let response = tile(ui, entry, width, i == self.chosen);
            if i == self.chosen && (down || up) {
                response.scroll_to_me(None);
            }
            if response.clicked() || (enter && i == self.chosen) {
                result = Some(Some((entry.make)()));
            }
        }
        result
    }

    fn by_kind(&self, ui: &mut Ui) -> Option<Option<Action>> {
        let mut result = None;
        let columns = if ui.available_width() > 620.0 { 3 } else { 2 };
        let gap = 6.0;
        let width = (ui.available_width() - gap * (columns as f32 - 1.0)) / columns as f32;
        for (kind_, title) in KINDS {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(title)
                    .font(bold(12.0))
                    .color(p().kind(kind_)),
            );
            let entries: Vec<&Entry> = ENTRIES
                .iter()
                .filter(|e| kind(&(e.make)()) == kind_)
                .collect();
            for row in entries.chunks(columns) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for entry in row {
                        if tile(ui, entry, width, false).clicked() {
                            result = Some(Some((entry.make)()));
                        }
                    }
                });
            }
        }
        result
    }
}

fn tile(ui: &mut Ui, entry: &Entry, width: f32, chosen: bool) -> egui::Response {
    let p = p();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 44.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, entry.name));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let action = (entry.make)();
    let color = p.kind(kind(&action));
    let hot = response.hovered() || chosen;
    let fill = if hot { p.hover } else { tint(p.hover, 0.4) };
    let border = if chosen {
        p.accent
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect(
        rect,
        8.0,
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    let badge =
        egui::Rect::from_center_size(pos2(rect.left() + 23.0, rect.center().y), vec2(28.0, 28.0));
    ui.painter().rect_filled(badge, 7.0, tint(color, 0.17));
    icon_at(
        ui.painter(),
        badge.center(),
        icons::of_action(&action),
        14.0,
        color,
    );
    let painter = ui.painter().with_clip_rect(rect.shrink(4.0));
    let x = badge.right() + 10.0;
    painter.text(
        pos2(x, rect.center().y - 9.0),
        Align2::LEFT_CENTER,
        entry.name,
        font(13.5),
        p.text,
    );
    painter.text(
        pos2(x, rect.center().y + 9.0),
        Align2::LEFT_CENTER,
        entry.about,
        font(11.5),
        p.dim,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The start page: ready-made flows, recording, or an empty flow.
pub fn gallery(ui: &mut Ui, cx: &mut Cx) {
    let p = p();
    ui.add_space(10.0);
    ui.label(egui::RichText::new("New flow").font(bold(24.0)));
    super::widgets::dim(
        ui,
        "A flow is a list of steps that runs from top to bottom, whenever you want or by itself.",
    );
    ui.add_space(14.0);
    let columns = if ui.available_width() > 720.0 { 3 } else { 2 };
    let gap = 12.0;
    let width = (ui.available_width() - gap * (columns as f32 - 1.0)) / columns as f32;

    let key = cx.settings.record_key;
    let how = if key.is_set() {
        format!("Do it once while RustyClicker watches. {key} ends the recording.")
    } else {
        "Do it once while RustyClicker watches.".to_owned()
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        if big_tile(
            ui,
            icons::ADD,
            "Start empty",
            "Put it together step by step.",
            width,
            p.accent,
        )
        .clicked()
        {
            let mut flow = Flow::new("New flow");
            flow.name = free_name(cx, &flow.name);
            cx.cmd(Cmd::AddFlow(Box::new(flow)));
        }
        if big_tile(ui, icons::RECORD, "Record", &how, width, p.bad).clicked() {
            let flow = Flow::new(free_name(cx, "Recording"));
            cx.cmd(Cmd::AddFlow(Box::new(flow)));
            cx.cmd(Cmd::ToggleRecording);
        }
        if columns == 3
            && big_tile(
                ui,
                icons::IMPORT,
                "Open a file",
                "A flow someone sent you.",
                width,
                p.dim,
            )
            .clicked()
        {
            cx.cmd(Cmd::ImportFlow);
        }
    });
    ui.add_space(16.0);
    super::widgets::heading(ui, "Or begin with an example");
    ui.add_space(4.0);
    for row in TEMPLATES.chunks(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for template in row {
                let flow = (template.build)();
                let plain = |s: &&Step| !matches!(kind(&s.action), Kind::Note | Kind::Wait);
                let icon = flow
                    .triggers
                    .first()
                    .map(|t| icons::of_trigger(&t.when))
                    .or_else(|| {
                        flow.steps
                            .iter()
                            .find(plain)
                            .map(|s| icons::of_action(&s.action))
                    });
                let color = flow
                    .steps
                    .iter()
                    .find(plain)
                    .map_or(Kind::Logic, |s| kind(&s.action));
                if big_tile(
                    ui,
                    icon.unwrap_or(icons::FLOW),
                    template.name,
                    template.about,
                    width,
                    p.kind(color),
                )
                .clicked()
                {
                    let mut flow = flow;
                    flow.name = free_name(cx, template.name);
                    cx.cmd(Cmd::AddFlow(Box::new(flow)));
                }
            }
        });
        ui.add_space(gap - 6.0);
    }
}

/// "Name", or "Name 2" if that is taken.
pub fn free_name(cx: &Cx, name: &str) -> String {
    let taken = |n: &str| {
        cx.flows
            .iter()
            .any(|(_, other)| other.eq_ignore_ascii_case(n))
    };
    if !taken(name) {
        return name.to_owned();
    }
    (2..)
        .map(|i| format!("{name} {i}"))
        .find(|n| !taken(n))
        .expect("endless names")
}

fn big_tile(
    ui: &mut Ui,
    icon: &str,
    title: &str,
    about: &str,
    width: f32,
    color: Color32,
) -> egui::Response {
    let p = p();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 112.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let hot = response.hovered();
    let border = if hot { color } else { p.line };
    ui.painter().rect(
        rect,
        11.0,
        if hot { p.hover } else { p.raised },
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    let badge = egui::Rect::from_min_size(rect.min + vec2(14.0, 14.0), vec2(30.0, 30.0));
    ui.painter().rect_filled(badge, 8.0, tint(color, 0.17));
    icon_at(ui.painter(), badge.center(), icon, 15.0, color);
    ui.painter().text(
        pos2(badge.right() + 11.0, badge.center().y),
        Align2::LEFT_CENTER,
        title,
        bold(14.0),
        p.text,
    );
    let galley = ui
        .painter()
        .layout(about.to_owned(), font(12.5), p.dim, width - 28.0);
    ui.painter()
        .galley(rect.min + vec2(14.0, 54.0), galley, p.dim);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_puts_the_obvious_first() {
        let first = |query: &str| {
            let mut hits: Vec<_> = ENTRIES
                .iter()
                .filter_map(|e| Some((score(e, query)?, e.name)))
                .collect();
            hits.sort_by_key(|h| h.0);
            hits.first().map(|h| h.1)
        };
        assert_eq!(first("cl"), Some("Click"));
        assert_eq!(first("loop"), Some("Leave the loop"));
        assert_eq!(first("else"), Some("If"));
        assert_eq!(first("ocr"), Some("Click words"));
        assert_eq!(first("webhook"), Some("Web request"));
        assert_eq!(first("zzz"), None);
    }
}
