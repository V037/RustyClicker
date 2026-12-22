//! The list of steps: readable sentences, nested, that can be selected, dragged and run.

use super::{
    cx::{Cmd, Cx},
    document::Doc,
    icons,
    theme::{bold, font, p, tint},
    widgets::*,
};
use crate::{
    flow::{self, Branch, Kind, OnError, Part, Place, Step, StepId, describe, kind},
    run::RunState,
};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, DragAndDrop, Galley, Id, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, pos2, text::LayoutJob, vec2,
};
use std::sync::Arc;

const ROW: f32 = 38.0;
const ADD_ROW: f32 = 28.0;
const INDENT: f32 = 27.0;

/// What is dragged: the selected steps.
struct Dragged;

enum What<'a> {
    Step(&'a Step),
    /// The "otherwise" line of an "if".
    Else(StepId),
    /// "+ Add step" at the end of a container.
    Add(StepId, Branch, /* offer "otherwise" */ bool),
}

struct Row<'a> {
    what: What<'a>,
    /// The colors of the containers around it.
    around: Vec<Color32>,
    dimmed: bool,
    number: usize,
}

fn collect<'a>(
    steps: &'a [Step],
    doc: &Doc,
    around: &[Color32],
    dimmed: bool,
    number: &mut usize,
    out: &mut Vec<Row<'a>>,
) {
    let row = |what, dimmed, number| Row {
        what,
        around: around.to_vec(),
        dimmed,
        number,
    };
    for step in steps {
        *number += 1;
        let dimmed = dimmed || !step.enabled;
        out.push(row(What::Step(step), dimmed, *number));
        let bodies = step.action.bodies();
        if bodies.is_empty() || doc.collapsed.contains(&step.id) {
            continue;
        }
        let mut inner = around.to_vec();
        inner.push(p().kind(kind(&step.action)));
        for (i, body) in bodies.iter().enumerate() {
            let branch = if i == 0 { Branch::Main } else { Branch::Else };
            if branch == Branch::Else {
                if body.is_empty() {
                    continue;
                }
                out.push(row(What::Else(step.id), dimmed, 0));
            }
            collect(body, doc, &inner, dimmed, number, out);
            let offer_else = i == 0 && bodies.get(1).is_some_and(|b| b.is_empty());
            out.push(Row {
                what: What::Add(step.id, branch, offer_else),
                around: inner.clone(),
                dimmed,
                number: 0,
            });
        }
    }
}

pub fn show(ui: &mut Ui, cx: &mut Cx, doc: &mut Doc, run: Option<&Arc<RunState>>) {
    if doc.flow.steps.is_empty() {
        empty(ui, cx);
        return;
    }
    // The rows borrow this copy, so that the document itself can change while they are shown.
    let shared = doc.flow.steps.clone();
    let mut rows = Vec::new();
    collect(&shared, doc, &[], false, &mut 0, &mut rows);

    ui.spacing_mut().item_spacing.y = 2.0;
    let pointer = ui.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));
    let dragging = DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx());
    let mut drop: Option<(Place, Pos2)> = None;
    let mut edit: Option<Edit> = None;

    for row in &rows {
        let height = if matches!(row.what, What::Add(..)) {
            ADD_ROW
        } else {
            ROW
        };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let x = rect.left() + 26.0 + row.around.len() as f32 * INDENT;
        if ui.is_rect_visible(rect) {
            for (depth, color) in row.around.iter().enumerate() {
                let x = rect.left() + 26.0 + depth as f32 * INDENT + 13.0;
                let y = rect.top() - 1.0..=rect.bottom() + 1.0;
                ui.painter()
                    .vline(x, y, Stroke::new(1.5, tint(*color, 0.4)));
            }
        }
        let row_rect = Rect::from_min_max(pos2(x, rect.top()), rect.max);
        if dragging
            && let Some(at) =
                pointer.filter(|at| at.y >= rect.top() - 1.0 && at.y < rect.bottom() + 1.0)
        {
            drop = place_at(row, at, row_rect, doc, &shared);
        }
        match &row.what {
            What::Step(step) => {
                if let Some(e) = step_row(ui, cx, doc, run, step, row, row_rect) {
                    edit = Some(e);
                }
            }
            What::Else(_) => {
                let y = rect.center().y;
                let color = p().kind(Kind::Logic);
                icon_at(
                    ui.painter(),
                    pos2(x + 13.0, y),
                    icons::IF,
                    12.0,
                    tint(color, 0.8),
                );
                ui.painter().text(
                    pos2(x + 34.0, y),
                    Align2::LEFT_CENTER,
                    "Otherwise",
                    font(13.5),
                    p().dim,
                );
            }
            What::Add(id, branch, offer_else) => {
                let mut ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(row_rect)
                        .id_salt(("add", id, branch)),
                );
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if button_sized(ui, icons::ADD, "Add step", Style::Quiet, 24.0, 0.0).clicked() {
                        cx.cmd(Cmd::AddStep(Place::Last(*id, *branch)));
                    }
                    if *offer_else
                        && button_sized(ui, icons::IF, "Otherwise…", Style::Quiet, 24.0, 0.0)
                            .clicked()
                    {
                        cx.cmd(Cmd::AddStep(Place::First(*id, Branch::Else)));
                    }
                });
            }
        }
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(26.0);
        if button(ui, icons::ADD, "Add step", Style::Normal)
            .on_hover_text("Ctrl+K")
            .clicked()
        {
            cx.cmd(Cmd::AddStep(Place::End));
        }
    });
    // The empty space below: clears the selection, and takes dropped steps.
    let rest = vec2(ui.available_width(), ui.available_height().max(90.0));
    let (rect, below) = ui.allocate_exact_size(rest, Sense::click());
    if below.clicked() {
        doc.selection.clear();
    }
    if dragging
        && drop.is_none()
        && pointer.is_some_and(|at| at.y > rect.top() - 50.0 && rect.x_range().contains(at.x))
    {
        drop = Some((Place::End, pos2(rect.left() + 26.0, rect.top() - 44.0)));
    }

    if dragging {
        if let Some((_, at)) = drop {
            let line = Stroke::new(2.0, p().accent);
            ui.painter().circle_stroke(at + vec2(3.0, 0.0), 3.0, line);
            ui.painter()
                .hline(at.x + 6.0..=rect.right() - 6.0, at.y, line);
        }
        drag_feedback(ui, doc, pointer);
        if ui.input(|i| i.pointer.any_released()) {
            DragAndDrop::clear_payload(ui.ctx());
            if let Some((place, _)) = drop {
                let steps = flow::take_all(&mut doc.flow.steps, &doc.selection);
                doc.insert(place, steps);
            }
        }
    }
    if let Some(edit) = edit {
        apply(cx, doc, edit);
    }
}

/// Where a drop at this point would go, and where to draw the line.
fn place_at(row: &Row, at: Pos2, rect: Rect, doc: &Doc, steps: &[Step]) -> Option<(Place, Pos2)> {
    let upper = at.y < rect.center().y;
    let (top, bottom) = (
        pos2(rect.left(), rect.top() - 1.0),
        pos2(rect.left(), rect.bottom() + 1.0),
    );
    let (anchor, place, line) = match &row.what {
        What::Step(step) => {
            let open = !step.action.bodies().is_empty() && !doc.collapsed.contains(&step.id);
            if upper {
                (step.id, Place::Before(step.id), top)
            } else if open {
                (
                    step.id,
                    Place::First(step.id, Branch::Main),
                    bottom + vec2(INDENT, 0.0),
                )
            } else {
                (step.id, Place::After(step.id), bottom)
            }
        }
        What::Else(id) => (
            *id,
            Place::First(*id, Branch::Else),
            bottom + vec2(INDENT, 0.0),
        ),
        // Dropping far to the left of "add step" means "after the container".
        What::Add(id, _, _) if at.x < rect.left() - 4.0 => {
            (*id, Place::After(*id), bottom - vec2(INDENT, 0.0))
        }
        What::Add(id, branch, _) => (*id, Place::Last(*id, *branch), top),
    };
    // Steps cannot go into themselves.
    let inside = doc
        .selection
        .iter()
        .any(|id| flow::find(steps, *id).is_some_and(|s| flow::contains(s, anchor)));
    (!inside).then_some((place, line))
}

fn drag_feedback(ui: &Ui, doc: &Doc, pointer: Option<Pos2>) {
    let Some(at) = pointer else { return };
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    let text = match doc.selected_steps().len() {
        1 => "1 step".to_owned(),
        n => format!("{n} steps"),
    };
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        Id::unique("dragged steps"),
    ));
    let galley = painter.layout_no_wrap(text, font(12.5), p().on_accent);
    let rect = Rect::from_min_size(at + vec2(14.0, 10.0), galley.size() + vec2(18.0, 8.0));
    painter.rect_filled(rect, 7.0, p().accent);
    painter.galley(rect.min + vec2(9.0, 4.0), galley, p().on_accent);
    // Scroll when held near the edge.
    let view = ui.clip_rect();
    let speed = if at.y < view.top() + 36.0 {
        view.top() + 36.0 - at.y
    } else if at.y > view.bottom() - 36.0 {
        view.bottom() - 36.0 - at.y
    } else {
        0.0
    };
    if speed != 0.0 {
        ui.scroll_with_delta(vec2(0.0, speed * 0.3));
        ui.ctx().request_repaint();
    }
}

fn step_row(
    ui: &mut Ui,
    cx: &mut Cx,
    doc: &mut Doc,
    run: Option<&Arc<RunState>>,
    step: &Step,
    row: &Row,
    rect: Rect,
) -> Option<Edit> {
    let p = p();
    let id = step.id;
    let mut edit = None;
    let response = ui.interact(rect, Id::unique(("step row", id)), Sense::click_and_drag());
    let selected = doc.selection.contains(&id);
    let container = !step.action.bodies().is_empty();
    let collapsed = doc.collapsed.contains(&id);

    if response.clicked() {
        let modifiers = ui.input(|i| i.modifiers);
        if modifiers.command {
            if selected {
                doc.selection.retain(|s| *s != id);
            } else {
                doc.selection.push(id);
                doc.anchor = Some(id);
            }
        } else if modifiers.shift
            && let Some(anchor) = doc.anchor
        {
            let order = doc.visible_order();
            let at = |id| order.iter().position(|s| *s == id);
            if let (Some(a), Some(b)) = (at(anchor), at(id)) {
                doc.selection = order[a.min(b)..=a.max(b)].to_vec();
            }
        } else {
            doc.select(id);
        }
    }
    if response.double_clicked() {
        if container {
            edit = Some(Edit::Fold(id));
        } else {
            cx.focus_first = true;
        }
    }
    if response.secondary_clicked() && !selected {
        doc.select(id);
    }
    if response.drag_started() {
        if !selected {
            doc.select(id);
        }
        DragAndDrop::set_payload(ui.ctx(), Dragged);
    }
    response.context_menu(|ui| {
        if let Some(e) = menu(ui, cx, doc, step) {
            edit = Some(e);
        }
    });
    if !ui.is_rect_visible(rect) {
        return edit;
    }

    let current = run.filter(|r| r.running()).and_then(|r| r.current()) == Some(id);
    let mark = run.and_then(|r| r.mark(id));
    let failed = mark.is_some_and(|m| m.failed);
    let fill = match (selected, response.hovered()) {
        (true, _) => tint(p.accent, if p.dark { 0.17 } else { 0.13 }),
        (false, true) => p.hover,
        (false, false) => p.raised,
    };
    let border = if current {
        p.good
    } else if selected {
        tint(p.accent, 0.65)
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
    if current {
        let bar = Rect::from_min_size(rect.min + vec2(0.0, 9.0), vec2(3.0, rect.height() - 18.0));
        ui.painter().rect_filled(bar, 1.5, p.good);
    }
    // Line number, in the margin.
    let margin = ui.min_rect().left() + 9.0;
    ui.painter().text(
        pos2(margin, rect.center().y),
        Align2::CENTER_CENTER,
        row.number.to_string(),
        font(10.5),
        if current { p.good } else { tint(p.faint, 0.8) },
    );

    let fade = if row.dimmed { 0.45 } else { 1.0 };
    let color = tint(p.kind(kind(&step.action)), fade);
    let badge = Rect::from_center_size(pos2(rect.left() + 21.0, rect.center().y), vec2(26.0, 26.0));
    ui.painter().rect_filled(badge, 7.0, tint(color, 0.17));
    icon_at(
        ui.painter(),
        badge.center(),
        icons::of_action(&step.action),
        13.5,
        color,
    );

    // From the right: what happened, what is wrong, options.
    let mut right = rect.right() - 12.0;
    let y = rect.center().y;
    let mut badge_text = |text: &str, face: egui::FontId, color: Color32| {
        let r = ui
            .painter()
            .text(pos2(right, y), Align2::RIGHT_CENTER, text, face, color);
        right = r.left() - 9.0;
        r
    };
    let mut tips: Vec<(Rect, String)> = Vec::new();
    if container {
        let r = badge_text(chevron(!collapsed), super::theme::icons(10.0), p.dim);
        let toggle = r.expand(9.0);
        if ui
            .interact(toggle, Id::unique(("fold", id)), Sense::click())
            .clicked()
        {
            edit = Some(Edit::Fold(id));
        }
    }
    if let Some(problem) = doc.problem(id) {
        let r = badge_text(icons::WARNING, super::theme::icons(13.0), p.warn);
        tips.push((r, problem.to_owned()));
    }
    if failed {
        let r = badge_text(icons::ERROR, super::theme::icons(13.0), p.bad);
        tips.push((r, "This step failed in the last run".to_owned()));
    }
    if let Some(mark) = mark.filter(|m| m.runs > 0) {
        let r = badge_text(
            &format!("{}×", mark.runs),
            font(11.5),
            if current { p.good } else { p.faint },
        );
        tips.push((r, "How often it ran in the last run".to_owned()));
    }
    match step.on_error {
        OnError::Stop => {}
        OnError::Continue => {
            let r = badge_text(icons::NEXT, super::theme::icons(11.0), p.faint);
            tips.push((r, "If it fails, the flow carries on".to_owned()));
        }
        OnError::Retry(n) => {
            let r = badge_text("\u{E72C}", super::theme::icons(11.0), p.faint);
            tips.push((r, format!("If it fails, it is tried {n} more times")));
        }
    }
    if collapsed {
        let hidden = step.action.bodies().iter().map(|b| b.len()).sum::<usize>();
        badge_text(&format!("{hidden} inside"), font(11.5), p.faint);
    }
    for (r, tip) in tips {
        ui.interact(r.expand(4.0), Id::unique(("tip", id, &tip)), Sense::hover())
            .on_hover_text(tip);
    }

    let from = pos2(badge.right() + 10.0, y);
    let room = Rect::from_min_max(pos2(from.x, rect.top()), pos2(right, rect.bottom()));
    let names = cx.flows.clone();
    let parts = describe(&step.action, &|id| {
        names.iter().find(|(i, _)| i == id).map(|(_, n)| n.clone())
    });
    let heavy = matches!(step.action, flow::Action::Group { .. });
    let end = sentence(ui, cx, doc, &parts, from, room, fade, heavy);
    if !step.note.trim().is_empty() && end + 24.0 < right {
        let note = step.note.lines().next().unwrap_or("");
        let clip = ui.painter().with_clip_rect(room);
        clip.text(
            pos2(end + 8.0, y),
            Align2::LEFT_CENTER,
            format!("— {note}"),
            font(12.0),
            tint(p.faint, fade),
        );
    }
    edit
}

/// Paints a described step on one line, cutting off what does not fit.
#[expect(clippy::too_many_arguments)]
fn sentence(
    ui: &Ui,
    cx: &mut Cx,
    doc: &Doc,
    parts: &[Part],
    from: Pos2,
    room: Rect,
    fade: f32,
    heavy: bool,
) -> f32 {
    let p = p();
    let painter = ui.painter().with_clip_rect(room);
    let mut x = from.x;
    let galley = |text: &str, color: Color32, width: f32| -> Arc<Galley> {
        let face = if heavy { bold(13.5) } else { font(13.5) };
        let mut job = LayoutJob::simple_singleline(text.to_owned(), face, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
        ui.fonts_mut(|f| f.layout_job(job))
    };
    for part in parts {
        let left = room.right() - x;
        if left < 12.0 {
            break;
        }
        match part {
            Part::Word(text) => {
                let g = galley(text, tint(p.dim, fade), left);
                let w = g.size().x;
                painter.galley(pos2(x, from.y - g.size().y / 2.0), g, p.dim);
                x += w + 6.0;
            }
            Part::Value(text) => {
                let g = galley(text, tint(p.text, fade), left - 14.0);
                let size = g.size();
                if !heavy {
                    let pill = Rect::from_center_size(
                        pos2(x + size.x / 2.0 + 6.0, from.y),
                        vec2(size.x + 12.0, size.y + 5.0),
                    );
                    painter.rect_filled(pill, 5.0, tint(p.text, if p.dark { 0.08 } else { 0.06 }));
                    x += 6.0;
                }
                painter.galley(pos2(x, from.y - size.y / 2.0), g, p.text);
                x += size.x + if heavy { 6.0 } else { 12.0 };
            }
            Part::Image(id) => {
                let texture = doc.flow.images.get(id).and_then(|asset| cx.texture(asset));
                match texture {
                    Some(texture) => {
                        let size = texture.resolution_vec2();
                        let scale = (24.0 / size.y).min(110.0 / size.x).min(1.4);
                        let frame = Rect::from_min_size(
                            pos2(x, from.y - size.y * scale / 2.0),
                            size * scale,
                        );
                        picture(&painter, &texture, frame);
                        painter.rect_stroke(
                            frame,
                            2.0,
                            Stroke::new(1.0, tint(p.text, 0.25)),
                            StrokeKind::Outside,
                        );
                        x += frame.width() + 8.0;
                    }
                    None => {
                        let g = galley("choose an image", p.warn, left);
                        let w = g.size().x;
                        painter.galley(pos2(x, from.y - g.size().y / 2.0), g, p.warn);
                        x += w + 6.0;
                    }
                }
            }
            Part::Color(code) => {
                if let Some([r, g, b]) = flow::parse_color(code) {
                    let swatch = Rect::from_center_size(pos2(x + 8.0, from.y), vec2(16.0, 16.0));
                    let fill = Color32::from_rgb(r, g, b);
                    painter.rect(
                        swatch,
                        4.0,
                        fill,
                        Stroke::new(1.0, tint(p.text, 0.3)),
                        StrokeKind::Inside,
                    );
                    x += 24.0;
                } else {
                    let g = galley("choose a color", p.warn, left);
                    let w = g.size().x;
                    painter.galley(pos2(x, from.y - g.size().y / 2.0), g, p.warn);
                    x += w + 6.0;
                }
            }
        }
    }
    x
}

/// A change to the list, applied once all rows are done.
enum Edit {
    Fold(StepId),
    Unwrap(StepId),
    Enable(bool),
    Duplicate,
    Delete,
    Cut,
    Copy,
    Wrap(fn(Vec<Step>) -> Step),
}

fn apply(cx: &mut Cx, doc: &mut Doc, edit: Edit) {
    match edit {
        Edit::Fold(id) => {
            if !doc.collapsed.remove(&id) {
                doc.collapsed.insert(id);
            }
        }
        Edit::Unwrap(id) => doc.unwrap(id),
        Edit::Enable(on) => {
            for id in doc.selection.clone() {
                if let Some(step) = flow::find_mut(&mut doc.flow.steps, id) {
                    step.enabled = on;
                }
            }
        }
        Edit::Duplicate => doc.duplicate_selected(),
        Edit::Delete => doc.delete_selected(),
        Edit::Copy | Edit::Cut => {
            if let Some(text) = doc.copy_selected() {
                cx.egui.copy_text(text);
                if matches!(edit, Edit::Cut) {
                    doc.delete_selected();
                }
            }
        }
        Edit::Wrap(make) => doc.wrap_selected(make),
    }
}

fn menu(ui: &mut Ui, cx: &mut Cx, doc: &Doc, step: &Step) -> Option<Edit> {
    use crate::flow::{Action, Check, Cond};
    ui.set_width(230.0);
    let one = doc.selection.len() <= 1;
    let mut edit = None;
    if one {
        if menu_item_key(ui, icons::PLAY, "Try just this step", "Ctrl+Enter", false).clicked() {
            cx.cmd(Cmd::TryStep(Box::new(step.clone())));
        }
        if menu_item(ui, icons::NEXT, "Run from here", false).clicked() {
            cx.cmd(Cmd::RunFrom(step.id));
        }
        ui.separator();
    }
    if menu_item_key(ui, icons::CUT, "Cut", "Ctrl+X", false).clicked() {
        edit = Some(Edit::Cut);
    }
    if menu_item_key(ui, icons::COPY, "Copy", "Ctrl+C", false).clicked() {
        edit = Some(Edit::Copy);
    }
    if menu_item_key(ui, icons::COPY, "Duplicate", "Ctrl+D", false).clicked() {
        edit = Some(Edit::Duplicate);
    }
    if menu_item_key(ui, icons::ADD, "Add a step below", "Ctrl+K", false).clicked() {
        cx.cmd(Cmd::AddStep(Place::After(step.id)));
    }
    ui.separator();
    if menu_item(ui, "\u{E8EE}", "Put into a loop", false).clicked() {
        edit = Some(Edit::Wrap(|body| {
            Action::Repeat {
                times: String::new(),
                body,
            }
            .into()
        }));
    }
    if menu_item(ui, icons::IF, "Put into an \"if\"", false).clicked() {
        edit = Some(Edit::Wrap(|yes| {
            Action::If {
                cond: Cond::one(Check::Calc {
                    expr: String::new(),
                }),
                yes,
                no: Vec::new(),
            }
            .into()
        }));
    }
    if menu_item(ui, icons::FOLDER, "Put into a group", false).clicked() {
        edit = Some(Edit::Wrap(|body| {
            Action::Group {
                name: "Group".to_owned(),
                body,
            }
            .into()
        }));
    }
    if one
        && step.action.bodies().iter().any(|b| !b.is_empty())
        && menu_item(ui, icons::EXPORT, "Take the steps out", false).clicked()
    {
        edit = Some(Edit::Unwrap(step.id));
    }
    ui.separator();
    let (icon, text) = if step.enabled {
        (icons::PAUSE, "Turn off")
    } else {
        (icons::PLAY, "Turn on")
    };
    if menu_item_key(ui, icon, text, "Space", false).clicked() {
        edit = Some(Edit::Enable(!step.enabled));
    }
    if menu_item_key(ui, icons::DELETE, "Delete", "Del", false).clicked() {
        edit = Some(Edit::Delete);
    }
    edit
}

fn empty(ui: &mut Ui, cx: &mut Cx) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.28).max(30.0));
        ui.label(
            RichText::new(icons::FLOW)
                .font(super::theme::icons(34.0))
                .color(p().faint),
        );
        ui.add_space(8.0);
        ui.label(RichText::new("This flow has no steps yet").font(bold(17.0)));
        dim(
            ui,
            "Add steps one by one, or record what you do and tidy it up afterwards.",
        );
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let width = 246.0;
            ui.add_space((ui.available_width() - width) / 2.0);
            if button(ui, icons::ADD, "Add a step", Style::Primary).clicked() {
                cx.cmd(Cmd::AddStep(Place::End));
            }
            if button(ui, icons::RECORD, "Record", Style::Normal).clicked() {
                cx.cmd(Cmd::ToggleRecording);
            }
        });
    });
}
