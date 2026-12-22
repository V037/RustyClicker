//! The right side: everything about the selected step, or about the flow as a whole.

use super::{
    catalog::name_of,
    cx::{Cmd, Cx},
    document::{Doc, images_used},
    fields::*,
    icons,
    theme::{bold, p, tint},
    widgets::*,
};
use crate::{
    flow::{self, *},
    keys::Combo,
};
use eframe::egui::{
    self, CornerRadius, Id, Popup, Rect, RichText, Sense, TextEdit, Ui, pos2, vec2,
};

pub fn show(ui: &mut Ui, cx: &mut Cx, doc: &mut Doc) {
    let Some(id) = doc.single() else {
        if doc.selection.len() > 1 {
            many(ui, doc);
        } else {
            about_flow(ui, cx, doc);
        }
        return;
    };
    let problem = doc.problem(id).map(str::to_owned);
    let flow = &mut doc.flow;
    let Some(step) = flow::find_mut(&mut flow.steps, id) else {
        return;
    };
    header(ui, cx, step);
    ui.add_space(4.0);
    if let Some(problem) = problem {
        banner(ui, icons::WARNING, &problem, p().warn);
    }
    let base = Id::unique(("step", id));
    action(ui, cx, &mut flow.images, &flow.id, base, &mut step.action);
    if can_fail(&step.action) {
        ui.add_space(8.0);
        on_error(ui, base, &mut step.on_error);
    }
    if !matches!(step.action, Action::Comment { .. }) {
        ui.add_space(8.0);
        text(
            ui,
            cx,
            base.with("note"),
            "Note",
            &mut step.note,
            Input::Area,
            "Why this step is here",
        );
        switch(ui, &mut step.enabled, "This step is on");
    }
    // A picture that was captured again is dropped once nothing uses it.
    if let Some(old) = cx.replaced_image.take()
        && !images_used(&flow.steps).contains(&old)
    {
        flow.images.remove(&old);
    }
}

fn header(ui: &mut Ui, cx: &mut Cx, step: &Step) {
    let p = p();
    let color = p.kind(kind(&step.action));
    line(ui, 36.0, |ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        ui.painter().rect_filled(rect, 8.0, tint(color, 0.17));
        icon_at(
            ui.painter(),
            rect.center(),
            icons::of_action(&step.action),
            15.0,
            color,
        );
        ui.label(RichText::new(name_of(&step.action)).font(bold(16.0)));
        from_right(ui, |ui| {
            let can_try = !matches!(
                step.action,
                Action::Comment { .. } | Action::Break | Action::Continue
            );
            if can_try && icon_button(ui, icons::PLAY, "Try just this step (Ctrl+Enter)").clicked()
            {
                cx.cmd(Cmd::TryStep(Box::new(step.clone())));
            }
        });
    });
}

fn can_fail(action: &Action) -> bool {
    !matches!(
        action,
        Action::Comment { .. }
            | Action::Group { .. }
            | Action::Repeat { .. }
            | Action::While { .. }
            | Action::If { .. }
            | Action::Break
            | Action::Continue
            | Action::Stop { .. }
            | Action::Wait { .. }
            | Action::PlaySound { .. }
    )
}

fn on_error(ui: &mut Ui, id: Id, value: &mut OnError) {
    label(ui, "If this step fails");
    let times = if let OnError::Retry(n) = *value { n } else { 3 };
    ui.horizontal(|ui| {
        segmented(
            ui,
            value,
            &[
                (OnError::Stop, "Stop"),
                (OnError::Continue, "Carry on"),
                (OnError::Retry(times), "Try again"),
            ],
        );
    });
    if let OnError::Retry(n) = value {
        ui.horizontal(|ui| {
            dim(ui, "Up to");
            ui.push_id(id, |ui| {
                ui.add(egui::DragValue::new(n).range(1..=1000).speed(0.1))
                    .accessible_name("How many more times")
            });
            dim(ui, "more times, a second apart");
        });
    }
}

fn many(ui: &mut Ui, doc: &mut Doc) {
    ui.label(RichText::new(format!("{} steps", doc.selection.len())).font(bold(16.0)));
    dim(ui, "Drag them somewhere else, or:");
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if button(ui, icons::COPY, "Duplicate", Style::Normal).clicked() {
            doc.duplicate_selected();
        }
        if button(ui, icons::FOLDER, "Group", Style::Normal).clicked() {
            doc.wrap_selected(|body| {
                Action::Group {
                    name: "Group".to_owned(),
                    body,
                }
                .into()
            });
        }
        if button(ui, "\u{E8EE}", "Repeat", Style::Normal).clicked() {
            doc.wrap_selected(|body| {
                Action::Repeat {
                    times: String::new(),
                    body,
                }
                .into()
            });
        }
        if button(ui, icons::DELETE, "Delete", Style::Danger).clicked() {
            doc.delete_selected();
        }
    });
}

fn action(ui: &mut Ui, cx: &mut Cx, images: &mut Images, own: &str, id: Id, action: &mut Action) {
    let wait_help = "Forever if empty";
    match action {
        Action::Click {
            target: t,
            button,
            kind,
            times,
            wait,
        } => {
            target(ui, cx, images, id.with("target"), "Where", t);
            ui.add_space(4.0);
            label(ui, "Button");
            segmented(
                ui,
                button,
                &[
                    (Button::Left, "Left"),
                    (Button::Right, "Right"),
                    (Button::Middle, "Middle"),
                ],
            );
            segmented(
                ui,
                kind,
                &[
                    (ClickKind::Single, "Click"),
                    (ClickKind::Double, "Double"),
                    (ClickKind::Down, "Hold"),
                    (ClickKind::Up, "Let go"),
                ],
            );
            if matches!(kind, ClickKind::Single | ClickKind::Double) {
                text(ui, cx, id.with("times"), "Times", times, Input::Calc, "1");
            }
            if t.searches() {
                text(
                    ui,
                    cx,
                    id.with("wait"),
                    "Give up after (seconds)",
                    wait,
                    Input::Calc,
                    wait_help,
                );
            }
        }
        Action::Move {
            target: t,
            seconds,
            wait,
        } => {
            target(ui, cx, images, id.with("target"), "Where to", t);
            text(
                ui,
                cx,
                id.with("seconds"),
                "Seconds it takes",
                seconds,
                Input::Calc,
                "0",
            );
            if t.searches() {
                text(
                    ui,
                    cx,
                    id.with("wait"),
                    "Give up after (seconds)",
                    wait,
                    Input::Calc,
                    wait_help,
                );
            }
        }
        Action::Drag {
            from,
            to,
            seconds,
            wait,
        } => {
            target(ui, cx, images, id.with("from"), "From", from);
            ui.add_space(6.0);
            ui.separator();
            target(ui, cx, images, id.with("to"), "To", to);
            text(
                ui,
                cx,
                id.with("seconds"),
                "Seconds it takes",
                seconds,
                Input::Calc,
                "0.4",
            );
            if from.searches() || to.searches() {
                text(
                    ui,
                    cx,
                    id.with("wait"),
                    "Give up after (seconds)",
                    wait,
                    Input::Calc,
                    wait_help,
                );
            }
        }
        Action::Scroll { amount, sideways } => {
            segmented(
                ui,
                sideways,
                &[(false, "Up / down"), (true, "Left / right")],
            );
            let title = if *sideways {
                "Notches (negative = left)"
            } else {
                "Notches (negative = up)"
            };
            text(ui, cx, id.with("amount"), title, amount, Input::Calc, "3");
        }
        Action::Type {
            text: t,
            paste,
            delay,
        } => {
            text(
                ui,
                cx,
                id.with("text"),
                "Text",
                t,
                Input::Area,
                "Hello {name}",
            );
            dim(
                ui,
                "{ } holds a variable or calculation. A new line presses Enter.",
            );
            switch(ui, paste, "Paste it in one go");
            if !*paste {
                text(
                    ui,
                    cx,
                    id.with("delay"),
                    "Milliseconds between letters",
                    delay,
                    Input::Calc,
                    "As fast as possible",
                );
            }
        }
        Action::Keys { keys, kind, times } => {
            label(ui, "Keys");
            hotkey(ui, cx, id.with("keys"), keys, true);
            segmented(
                ui,
                kind,
                &[
                    (KeyKind::Press, "Press"),
                    (KeyKind::Down, "Hold down"),
                    (KeyKind::Up, "Let go"),
                ],
            );
            if *kind == KeyKind::Press {
                text(ui, cx, id.with("times"), "Times", times, Input::Calc, "1");
            }
        }
        Action::Wait { seconds, up_to } => {
            text(
                ui,
                cx,
                id.with("seconds"),
                "Seconds",
                seconds,
                Input::Calc,
                "1",
            );
            dim(ui, "250ms, 2 min and calculations work too.");
            let mut random = !up_to.is_empty();
            if switch(ui, &mut random, "A random time").changed() {
                *up_to = if random {
                    "3".to_owned()
                } else {
                    String::new()
                };
            }
            if random {
                text(
                    ui,
                    cx,
                    id.with("up_to"),
                    "Up to (seconds)",
                    up_to,
                    Input::Calc,
                    "3",
                );
            }
        }
        Action::WaitUntil { cond: c, timeout } => {
            cond(ui, cx, images, id.with("cond"), c);
            text(
                ui,
                cx,
                id.with("timeout"),
                "Give up after (seconds)",
                timeout,
                Input::Calc,
                wait_help,
            );
        }
        Action::If { cond: c, .. } | Action::While { cond: c, .. } => {
            cond(ui, cx, images, id.with("cond"), c)
        }
        Action::Repeat { times, .. } => {
            text(
                ui,
                cx,
                id.with("times"),
                "Times",
                times,
                Input::Calc,
                "Until stopped",
            );
            dim(ui, "\"round\" counts the rounds, starting at 1.");
        }
        Action::ForEach { var, items, .. } => for_each(ui, cx, images, id, var, items),
        Action::Group { name, .. } => {
            text(ui, cx, id.with("name"), "Name", name, Input::Text, "");
        }
        Action::Break | Action::Continue => {
            dim(ui, "Applies to the innermost loop around this step.");
        }
        Action::Stop { message } => {
            text(
                ui,
                cx,
                id.with("message"),
                "Message",
                message,
                Input::Text,
                "Optional",
            );
        }
        Action::Call { flow } => {
            label(ui, "Flow");
            let options: Vec<(String, &str)> = cx
                .flows
                .iter()
                .filter(|(i, _)| i != own)
                .map(|(i, n)| (i.clone(), n.as_str()))
                .collect();
            if options.is_empty() {
                dim(ui, "There is no other flow yet.");
            } else {
                let width = ui.available_width() - 8.0;
                dropdown(ui, id.with("flow"), "Flow", flow, &options, width);
                dim(ui, "Both flows share their variables.");
            }
            if !flow.is_empty()
                && button_sized(ui, icons::LINK, "Open it", Style::Quiet, 24.0, 0.0).clicked()
            {
                cx.cmd(Cmd::OpenFlow(flow.clone()));
            }
        }
        Action::Comment { text: t } => {
            text(
                ui,
                cx,
                id.with("text"),
                "Text",
                t,
                Input::Area,
                "What the next steps do",
            );
        }
        Action::Set { var, value, calc } => {
            text(
                ui,
                cx,
                id.with("var"),
                "Variable",
                var,
                Input::Name,
                "count",
            );
            segmented(ui, calc, &[(true, "Calculation"), (false, "Text")]);
            let (kind, hint) = if *calc {
                (Input::Calc, "count + 1")
            } else {
                (Input::Area, "Hello {name}")
            };
            text(ui, cx, id.with("value"), "Value", value, kind, hint);
        }
        Action::ReadText { var, area: a } => {
            area(ui, cx, id.with("area"), "Read from", a);
            read_now(ui, cx, id, *a);
            text(
                ui,
                cx,
                id.with("var"),
                "Keep it in",
                var,
                Input::Name,
                "text",
            );
            dim(ui, "Use number(text) to calculate with a number in it.");
        }
        Action::ReadColor { var, target: t } => {
            target(ui, cx, images, id.with("target"), "Where", t);
            text(
                ui,
                cx,
                id.with("var"),
                "Keep it in",
                var,
                Input::Name,
                "color",
            );
        }
        Action::Ask {
            question,
            var,
            default,
        } => {
            text(
                ui,
                cx,
                id.with("question"),
                "Question",
                question,
                Input::Text,
                "How many?",
            );
            text(
                ui,
                cx,
                id.with("default"),
                "Suggested answer",
                default,
                Input::Text,
                "Optional",
            );
            text(
                ui,
                cx,
                id.with("var"),
                "Keep it in",
                var,
                Input::Name,
                "answer",
            );
        }
        Action::GetClipboard { var } => {
            text(
                ui,
                cx,
                id.with("var"),
                "Keep it in",
                var,
                Input::Name,
                "copied",
            );
        }
        Action::SetClipboard { text: t } => {
            text(ui, cx, id.with("text"), "Text", t, Input::Area, "");
        }
        Action::ReadFile { path, var } => {
            text(
                ui,
                cx,
                id.with("path"),
                "File",
                path,
                Input::File,
                "C:\\list.txt",
            );
            text(
                ui,
                cx,
                id.with("var"),
                "Keep it in",
                var,
                Input::Name,
                "content",
            );
        }
        Action::WriteFile {
            path,
            text: t,
            append,
        } => {
            text(
                ui,
                cx,
                id.with("path"),
                "File",
                path,
                Input::SaveFile,
                "C:\\log.txt",
            );
            text(
                ui,
                cx,
                id.with("text"),
                "Text",
                t,
                Input::Area,
                "{now(\"HH:mm\")} {text}",
            );
            segmented(
                ui,
                append,
                &[(true, "Add a line"), (false, "Replace the file")],
            );
        }
        Action::Open { what, args } => {
            text(
                ui,
                cx,
                id.with("what"),
                "Program, file, folder or address",
                what,
                Input::File,
                "https://example.com",
            );
            text(
                ui,
                cx,
                id.with("args"),
                "Arguments",
                args,
                Input::Text,
                "Optional",
            );
        }
        Action::Window { title, op, wait } => {
            window_title(ui, cx, id, title);
            window_op(ui, cx, id, op);
            text(
                ui,
                cx,
                id.with("wait"),
                "Wait for it (seconds)",
                wait,
                Input::Calc,
                "0",
            );
        }
        Action::Command { command, var } => {
            text(
                ui,
                cx,
                id.with("command"),
                "Command",
                command,
                Input::Area,
                "ipconfig",
            );
            text(
                ui,
                cx,
                id.with("var"),
                "Keep the output in",
                var,
                Input::Name,
                "Optional",
            );
        }
        Action::Http {
            method,
            url,
            body,
            var,
        } => {
            let options = ["GET", "POST", "PUT", "PATCH", "DELETE"].map(|m| (m.to_owned(), m));
            label(ui, "Method");
            dropdown(ui, id.with("method"), "Method", method, &options, 90.0);
            text(
                ui,
                cx,
                id.with("url"),
                "Address",
                url,
                Input::Text,
                "https://",
            );
            if method != "GET" {
                text(
                    ui,
                    cx,
                    id.with("body"),
                    "Content",
                    body,
                    Input::Area,
                    "{\"content\": \"Hello\"}",
                );
            }
            text(
                ui,
                cx,
                id.with("var"),
                "Keep the answer in",
                var,
                Input::Name,
                "Optional",
            );
            if !var.is_empty() {
                dim(
                    ui,
                    format!(
                        "{var}.status holds the status code. json({var}, \"a.b\") reads a value."
                    ),
                );
            }
        }
        Action::Screenshot { path, area: a } => {
            area(ui, cx, id.with("area"), "Of", a);
            text(
                ui,
                cx,
                id.with("path"),
                "Save as",
                path,
                Input::SaveFile,
                "C:\\shot.png",
            );
        }
        Action::Tell { text: t, how } => {
            text(
                ui,
                cx,
                id.with("text"),
                "Message",
                t,
                Input::Area,
                "Done: {count} files",
            );
            segmented(
                ui,
                how,
                &[
                    (Tell::Notification, "Notification"),
                    (Tell::Log, "Activity log"),
                ],
            );
        }
        Action::PlaySound { sound } => {
            segmented(
                ui,
                sound,
                &[
                    (Sound::Done, "Done"),
                    (Sound::Alert, "Alert"),
                    (Sound::Error, "Error"),
                ],
            );
        }
    }
}

fn for_each(
    ui: &mut Ui,
    cx: &mut Cx,
    images: &mut Images,
    id: Id,
    var: &mut String,
    items: &mut Items,
) {
    label(ui, "Go through");
    let index = match items {
        Items::Lines { .. } => 0,
        Items::File { .. } => 1,
        Items::Csv { .. } => 2,
        Items::Matches { .. } => 3,
        Items::Calc { .. } => 4,
    };
    let mut chosen = index;
    let options = [
        (0, "Lines I type here"),
        (1, "The lines of a file"),
        (2, "The rows of a CSV table"),
        (3, "Every match of an image"),
        (4, "A list from a calculation"),
    ];
    let width = ui.available_width() - 8.0;
    if dropdown(
        ui,
        id.with("items"),
        "Go through",
        &mut chosen,
        &options,
        width,
    ) && chosen != index
    {
        *items = match chosen {
            0 => Items::Lines {
                text: String::new(),
            },
            1 => Items::File {
                path: String::new(),
            },
            2 => Items::Csv {
                path: String::new(),
            },
            3 => Items::Matches {
                look: Default::default(),
            },
            _ => Items::Calc {
                expr: String::new(),
            },
        };
    }
    match items {
        Items::Lines { text: t } => {
            text(
                ui,
                cx,
                id.with("lines"),
                "One per line",
                t,
                Input::Area,
                "first\nsecond\nthird",
            );
        }
        Items::File { path } => {
            text(
                ui,
                cx,
                id.with("path"),
                "File",
                path,
                Input::File,
                "C:\\list.txt",
            );
        }
        Items::Csv { path } => {
            text(
                ui,
                cx,
                id.with("path"),
                "File",
                path,
                Input::File,
                "C:\\people.csv",
            );
            let var = if var.is_empty() { "item" } else { var.as_str() };
            dim(
                ui,
                format!(
                    "The first row names the columns: {{{var}.email}} is the \"email\" column."
                ),
            );
        }
        Items::Matches { look: l } => {
            look(ui, cx, images, id.with("matches"), l, None);
            dim(
                ui,
                format!("{var}.x and {var}.y say where; \"the thing found last\" clicks it."),
            );
        }
        Items::Calc { expr } => {
            text(
                ui,
                cx,
                id.with("calc"),
                "List",
                expr,
                Input::Calc,
                "split(text, \",\")",
            );
        }
    }
    text(
        ui,
        cx,
        id.with("var"),
        "Keep the current one in",
        var,
        Input::Name,
        "item",
    );
}

fn window_op(ui: &mut Ui, cx: &mut Cx, id: Id, op: &mut WindowOp) {
    let index = match op {
        WindowOp::Focus => 0,
        WindowOp::Maximize => 1,
        WindowOp::Minimize => 2,
        WindowOp::Restore => 3,
        WindowOp::Place { .. } => 4,
        WindowOp::Close => 5,
    };
    let mut chosen = index;
    let options = [
        (0, "Bring to the front"),
        (1, "Maximize"),
        (2, "Minimize"),
        (3, "Restore"),
        (4, "Move and resize"),
        (5, "Close"),
    ];
    label(ui, "What to do");
    let width = ui.available_width() - 8.0;
    if dropdown(
        ui,
        id.with("op"),
        "What to do",
        &mut chosen,
        &options,
        width,
    ) && chosen != index
    {
        *op = match chosen {
            0 => WindowOp::Focus,
            1 => WindowOp::Maximize,
            2 => WindowOp::Minimize,
            3 => WindowOp::Restore,
            4 => WindowOp::Place {
                x: 0,
                y: 0,
                w: 1280,
                h: 720,
            },
            _ => WindowOp::Close,
        };
    }
    if let WindowOp::Place { x, y, w, h } = op {
        ui.horizontal(|ui| {
            for (name, value, min) in [
                ("X", x, -20000),
                ("Y", y, -20000),
                ("W", w, 50),
                ("H", h, 50),
            ] {
                label(ui, name);
                ui.add(egui::DragValue::new(value).range(min..=20000))
                    .accessible_name(name);
            }
        });
        if button_sized(
            ui,
            icons::CROP,
            "Mark on the screen",
            Style::Normal,
            27.0,
            0.0,
        )
        .clicked()
        {
            cx.pick(id.with("place"), crate::win::picker::Mode::Region);
        }
        if let Some(crate::win::picker::Picked::Region { rect, .. }) =
            cx.take_picked(id.with("place"))
        {
            *op = WindowOp::Place {
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
            };
        }
    }
}

// ---------------------------------------------------------------- the flow itself

fn about_flow(ui: &mut Ui, cx: &mut Cx, doc: &mut Doc) {
    let base = Id::unique(("flow", &doc.flow.id));
    let used = images_used(&doc.flow.steps);
    let flow = &mut doc.flow;
    ui.label(RichText::new("About this flow").font(bold(16.0)));
    text(
        ui,
        cx,
        base.with("note"),
        "Description",
        &mut flow.note,
        Input::Area,
        "What it does",
    );

    ui.add_space(10.0);
    line(ui, 24.0, |ui| {
        heading(ui, "Starts by itself");
        from_right(ui, |ui| add_trigger(ui, &mut flow.triggers));
    });
    if flow.triggers.is_empty() {
        dim(ui, "Add a hotkey, a schedule or an event with +.");
    }
    let mut remove = None;
    for (i, trigger) in flow.triggers.iter_mut().enumerate() {
        if trigger_box(ui, cx, base.with(("trigger", i)), &flow.name, trigger) {
            remove = Some(i);
        }
    }
    if let Some(i) = remove {
        flow.triggers.remove(i);
    }

    ui.add_space(10.0);
    line(ui, 24.0, |ui| {
        heading(ui, "Variables");
        from_right(ui, |ui| {
            if mini_button(ui, icons::ADD, "Add a variable").clicked() {
                flow.vars.push(VarDecl::default());
            }
        });
    });
    if flow.vars.is_empty() {
        dim(
            ui,
            "Values the flow starts with. Steps can also create variables as they go.",
        );
    }
    let mut remove = None;
    for (i, var) in flow.vars.iter_mut().enumerate() {
        let id = base.with(("var", i));
        ui.horizontal_top(|ui| {
            let width = ui.available_width() - 76.0;
            ui.allocate_ui(vec2(width * 0.42, 30.0), |ui| {
                edit(ui, cx, id.with("name"), &mut var.name, Input::Name, "name")
                    .accessible_name("Variable name")
            });
            ui.allocate_ui(vec2(width * 0.58, 30.0), |ui| {
                edit(
                    ui,
                    cx,
                    id.with("value"),
                    &mut var.value,
                    Input::Text,
                    "value",
                )
                .accessible_name("Starting value")
            });
            let tip = "Ask for this value every time I start the flow";
            let color = if var.ask { p().accent } else { p().faint };
            let (rect, ask) = ui.allocate_exact_size(vec2(20.0, 28.0), Sense::click());
            icon_at(ui.painter(), rect.center(), "\u{E897}", 13.0, color);
            if ask.on_hover_text(tip).clicked() {
                var.ask = !var.ask;
            }
            if mini_button(ui, icons::CANCEL, "Remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        flow.vars.remove(i);
    }

    if !flow.images.is_empty() {
        ui.add_space(10.0);
        heading(ui, "Images");
        for (id, asset) in &mut flow.images {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(58.0, 30.0), Sense::hover());
                if let Some(texture) = cx.texture(asset) {
                    picture(ui.painter(), &texture, rect);
                }
                ui.add(
                    TextEdit::singleline(&mut asset.name)
                        .margin(vec2(8.0, 6.0))
                        .desired_width(150.0),
                )
                .accessible_name("Image name");
                if !used.contains(id) {
                    dim(ui, "unused");
                }
            });
        }
        let unused = flow.images.keys().filter(|id| !used.contains(*id)).count();
        if unused > 0
            && button_sized(
                ui,
                icons::DELETE,
                &format!("Remove {unused} unused"),
                Style::Normal,
                27.0,
                0.0,
            )
            .clicked()
        {
            flow.images.retain(|id, _| used.contains(id));
        }
    }
}

pub fn add_trigger(ui: &mut Ui, triggers: &mut Vec<Trigger>) {
    let add = mini_button(ui, icons::ADD, "Add a way to start it");
    Popup::menu(&add).show(|ui| {
        ui.set_width(230.0);
        let options = [
            (
                "A hotkey",
                When::Hotkey {
                    keys: Combo::default(),
                },
            ),
            ("Every few minutes", When::Every { minutes: 10.0 }),
            (
                "At a time of day",
                When::Daily {
                    hour: 9,
                    minute: 0,
                    days: 0x7F,
                },
            ),
            (
                "A window opens",
                When::WindowOpens {
                    title: String::new(),
                },
            ),
            ("I copy something", When::ClipboardChanges),
            ("RustyClicker starts", When::AppStarts),
        ];
        for (name, when) in options {
            if menu_item(ui, icons::of_trigger(&when), name, false).clicked() {
                triggers.push(Trigger { on: true, when });
            }
        }
    });
}

fn trigger_box(ui: &mut Ui, cx: &mut Cx, id: Id, flow_name: &str, trigger: &mut Trigger) -> bool {
    let mut remove = false;
    egui::Frame::new()
        .fill(tint(p().hover, 0.45))
        .corner_radius(CornerRadius::same(9))
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let title = match trigger.when {
                When::Hotkey { .. } => "Hotkey",
                When::Every { .. } => "Every few minutes",
                When::Daily { .. } => "Time of day",
                When::WindowOpens { .. } => "A window opens",
                When::ClipboardChanges => "I copy something",
                When::AppStarts => "RustyClicker starts",
            };
            line(ui, 26.0, |ui| {
                let width = ui.available_width() - 34.0;
                ui.allocate_ui(vec2(width, 26.0), |ui| switch(ui, &mut trigger.on, title));
                from_right(ui, |ui| {
                    remove = mini_button(ui, icons::CANCEL, "Remove").clicked()
                });
            });
            match &mut trigger.when {
                When::Hotkey { keys } => {
                    hotkey(ui, cx, id.with("keys"), keys, false);
                    hotkey_note(ui, cx, *keys, &format!("\"{flow_name}\""));
                    dim(ui, "Press it to start, again to stop.");
                }
                When::Every { minutes } => {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(minutes)
                                .range(0.1..=10080.0)
                                .speed(0.2)
                                .max_decimals(1),
                        )
                        .accessible_name("Minutes");
                        dim(ui, "minutes, while RustyClicker runs");
                    });
                }
                When::Daily { hour, minute, days } => {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(hour)
                                .range(0..=23)
                                .speed(0.1)
                                .custom_formatter(|n, _| format!("{n:02}")),
                        )
                        .accessible_name("Hour");
                        dim(ui, ":");
                        ui.add(
                            egui::DragValue::new(minute)
                                .range(0..=59)
                                .speed(0.2)
                                .custom_formatter(|n, _| format!("{n:02}")),
                        )
                        .accessible_name("Minute");
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (i, day) in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
                            .iter()
                            .enumerate()
                        {
                            day_button(ui, day, days, i);
                        }
                    });
                }
                When::WindowOpens { title } => window_title(ui, cx, id, title),
                When::ClipboardChanges => {
                    dim(ui, "{clipboard} holds the copied text.");
                }
                When::AppStarts => {}
            }
        });
    remove
}

fn day_button(ui: &mut Ui, name: &str, days: &mut u8, i: usize) {
    let p = p();
    let on = *days & (1 << i) != 0;
    let (rect, response): (Rect, _) = ui.allocate_exact_size(vec2(30.0, 26.0), Sense::click());
    ui.painter()
        .rect_filled(rect, 6.0, if on { tint(p.accent, 0.28) } else { p.field });
    let color = if on { p.text } else { p.faint };
    let at = pos2(rect.center().x, rect.center().y);
    ui.painter().text(
        at,
        egui::Align2::CENTER_CENTER,
        name,
        super::theme::font(12.0),
        color,
    );
    if response.clicked() {
        *days ^= 1 << i;
    }
}
