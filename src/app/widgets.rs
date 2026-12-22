//! The small building blocks everything is made of.

use super::{
    icons,
    theme::{bold, font, icons as icon_font, p, tint},
};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Margin, Painter, Pos2, Rect,
    Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Primary,
    Normal,
    /// No border until hovered.
    Quiet,
    Danger,
}

pub fn icon_at(painter: &Painter, at: Pos2, icon: &str, size: f32, color: Color32) {
    painter.text(at, Align2::CENTER_CENTER, icon, icon_font(size), color);
}

pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), font, Color32::WHITE)
        .size()
        .x
}

/// A button with an optional icon; either part may be empty.
pub fn button(ui: &mut Ui, icon: &str, text: &str, look: Style) -> Response {
    button_sized(ui, icon, text, look, 30.0, 0.0)
}

pub fn button_sized(
    ui: &mut Ui,
    icon: &str,
    text: &str,
    look: Style,
    height: f32,
    min_width: f32,
) -> Response {
    let p = p();
    let label = if look == Style::Primary {
        bold(13.5)
    } else {
        font(13.5)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), label, Color32::PLACEHOLDER);
    let icon_w = if icon.is_empty() { 0.0 } else { 15.0 };
    let gap = if icon.is_empty() || text.is_empty() {
        0.0
    } else {
        7.0
    };
    let pad = if text.is_empty() {
        (height - icon_w) / 2.0
    } else {
        12.0
    };
    let inner = icon_w + gap + galley.size().x;
    let width = (inner + pad * 2.0).max(min_width);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    if ui.is_rect_visible(rect) {
        let hot = response.hovered() || response.has_focus();
        let down = response.is_pointer_button_down_on();
        let (fill, border, color) = match look {
            Style::Primary => {
                let fill = if down {
                    p.accent.lerp_to_gamma(Color32::BLACK, 0.12)
                } else if hot {
                    p.accent.lerp_to_gamma(Color32::WHITE, 0.12)
                } else {
                    p.accent
                };
                (fill, Color32::TRANSPARENT, p.on_accent)
            }
            Style::Normal => (
                if hot { p.hover } else { p.raised },
                if hot { p.faint } else { p.line },
                p.text,
            ),
            Style::Quiet => (
                if hot { p.hover } else { Color32::TRANSPARENT },
                Color32::TRANSPARENT,
                if hot { p.text } else { p.dim },
            ),
            Style::Danger => (
                tint(p.bad, if hot { 0.28 } else { 0.16 }),
                tint(p.bad, 0.5),
                p.bad,
            ),
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            7.0,
            fill,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let mut x = rect.center().x - inner / 2.0;
        if !icon.is_empty() {
            icon_at(
                painter,
                pos2(x + icon_w / 2.0, rect.center().y),
                icon,
                13.5,
                color,
            );
            x += icon_w + gap;
        }
        let y = rect.center().y - galley.size().y / 2.0;
        painter.galley(pos2(x, y), galley, color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub fn icon_button(ui: &mut Ui, icon: &str, tip: &str) -> Response {
    let response = button(ui, icon, "", Style::Quiet);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    response.on_hover_text(tip)
}

/// A small icon-only button for tight spots.
pub fn mini_button(ui: &mut Ui, icon: &str, tip: &str) -> Response {
    let response = button_sized(ui, icon, "", Style::Quiet, 22.0, 0.0);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    response.on_hover_text(tip)
}

/// An on/off switch with its label to the right.
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let p = p();
    let galley = ui.painter().layout(
        label.to_owned(),
        font(13.5),
        p.text,
        (ui.available_width() - 44.0).max(40.0),
    );
    let size = vec2(44.0 + galley.size().x, galley.size().y.max(24.0));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, label)
    });
    let t = ui.ctx().animate_bool(response.id, *on);
    let track = Rect::from_min_size(rect.min + vec2(0.0, 3.0), vec2(34.0, 18.0));
    let off = if response.hovered() {
        p.faint
    } else {
        p.line.lerp_to_gamma(p.faint, 0.45)
    };
    ui.painter()
        .rect_filled(track, 9.0, off.lerp_to_gamma(p.accent, t));
    let knob = pos2(
        egui::lerp(track.left() + 9.0..=track.right() - 9.0, t),
        track.center().y,
    );
    ui.painter()
        .circle_filled(knob, 6.5, if *on { p.on_accent } else { p.text });
    let y = if galley.rows.len() > 1 {
        rect.top()
    } else {
        track.center().y - galley.size().y / 2.0
    };
    ui.painter()
        .galley(pos2(rect.left() + 44.0, y), galley, p.text);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A row of options of which one is chosen.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let p = p();
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, t)| text_width(ui, t, font(13.0)) + 20.0)
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total, 28.0), Sense::hover());
    ui.painter().rect(
        rect,
        7.0,
        p.field,
        Stroke::new(1.0, p.line),
        StrokeKind::Inside,
    );
    let mut changed = false;
    let mut x = rect.left() + 2.0;
    for ((option, text), width) in options.iter().zip(widths) {
        let cell = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(width, 24.0));
        x += width;
        let response = ui.interact(
            cell,
            ui.scope_id().with(("seg", rect.min.y as i32, x as i32)),
            Sense::click(),
        );
        let chosen = *value == *option;
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::RadioButton, true, chosen, *text)
        });
        if chosen {
            ui.painter()
                .rect_filled(cell, 5.0, tint(p.accent, if p.dark { 0.24 } else { 0.16 }));
        } else if response.hovered() {
            ui.painter().rect_filled(cell, 5.0, p.hover);
        }
        let color = if chosen { p.text } else { p.dim };
        ui.painter().text(
            cell.center(),
            Align2::CENTER_CENTER,
            *text,
            font(13.0),
            color,
        );
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() && !chosen {
            *value = *option;
            changed = true;
        }
    }
    changed
}

/// A drop-down that lists every option.
pub fn dropdown<T: PartialEq + Clone>(
    ui: &mut Ui,
    id: egui::Id,
    name: &str,
    value: &mut T,
    options: &[(T, &str)],
    width: f32,
) -> bool {
    let current = options
        .iter()
        .find(|(o, _)| o == value)
        .map_or("", |(_, t)| t);
    let mut changed = false;
    let combo = egui::ComboBox::from_id_salt(id)
        .selected_text(current)
        .width(width)
        .height(420.0)
        .icon(|ui, rect, _, _| icon_at(ui.painter(), rect.center(), icons::DOWN, 10.0, p().dim))
        .show_ui(ui, |ui| {
            for (option, text) in options {
                if menu_item(ui, "", text, *option == *value).clicked() {
                    *value = option.clone();
                    changed = true;
                }
            }
        });
    combo.response.accessible_name(name);
    changed
}

/// One line of a menu.
pub fn menu_item(ui: &mut Ui, icon: &str, text: &str, chosen: bool) -> Response {
    menu_item_key(ui, icon, text, "", chosen)
}

pub fn menu_item_key(ui: &mut Ui, icon: &str, text: &str, key: &str, chosen: bool) -> Response {
    let p = p();
    let key_w = if key.is_empty() {
        0.0
    } else {
        text_width(ui, key, font(12.0)) + 24.0
    };
    let left = if icon.is_empty() { 10.0 } else { 32.0 };
    let need = left + text_width(ui, text, font(13.5)) + key_w + 12.0;
    let width = need
        .max(ui.available_width().min(ui.spacing().menu_width))
        .max(ui.min_rect().width());
    let (rect, response) = ui.allocate_exact_size(vec2(width, 27.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, p.hover);
    } else if chosen {
        ui.painter().rect_filled(rect, 6.0, tint(p.accent, 0.18));
    }
    if !icon.is_empty() {
        icon_at(
            ui.painter(),
            pos2(rect.left() + 16.0, rect.center().y),
            icon,
            13.0,
            p.dim,
        );
    }
    let y = rect.center().y;
    ui.painter().text(
        pos2(rect.left() + left, y),
        Align2::LEFT_CENTER,
        text,
        font(13.5),
        p.text,
    );
    ui.painter().text(
        pos2(rect.right() - 8.0, y),
        Align2::RIGHT_CENTER,
        key,
        font(12.0),
        p.faint,
    );
    response
}

/// A small rounded label.
pub fn chip(ui: &mut Ui, icon: &str, text: &str, color: Color32, sense: Sense) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font(12.0), color);
    let icon_w = if icon.is_empty() { 0.0 } else { 17.0 };
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + icon_w + 18.0, 23.0), sense);
    let strength = if response.hovered() && sense != Sense::hover() {
        0.26
    } else {
        0.14
    };
    ui.painter().rect_filled(rect, 11.5, tint(color, strength));
    if !icon.is_empty() {
        icon_at(
            ui.painter(),
            pos2(rect.left() + 15.0, rect.center().y),
            icon,
            11.0,
            color,
        );
    }
    ui.painter().galley(
        pos2(
            rect.left() + 9.0 + icon_w,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color,
    );
    response
}

pub fn dim(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.label(RichText::new(text).color(p().dim).size(12.5))
}

pub fn label(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).color(p().dim).size(12.0))
}

pub fn heading(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).font(bold(15.0)))
}

/// A titled box for a group of settings.
pub fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let p = p();
    Frame::new()
        .fill(p.raised)
        .stroke(Stroke::new(1.0, p.line))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::symmetric(18, 15))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                heading(ui, title);
                ui.add_space(5.0);
            }
            add(ui)
        })
        .inner
}

/// A colored message box.
pub fn banner(ui: &mut Ui, icon: &str, text: &str, color: Color32) -> Response {
    let width = ui.available_width();
    let galley = ui
        .painter()
        .layout(text.to_owned(), font(12.5), p().text, width - 42.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, galley.size().y + 14.0), Sense::click());
    ui.painter().rect_filled(rect, 7.0, tint(color, 0.14));
    icon_at(
        ui.painter(),
        pos2(
            rect.left() + 17.0,
            rect.top() + 7.0 + galley.rows[0].height() / 2.0,
        ),
        icon,
        13.0,
        color,
    );
    ui.painter()
        .galley(rect.min + vec2(33.0, 7.0), galley, p().text);
    response
}

/// The thin line between groups of buttons.
pub fn divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
    ui.painter()
        .vline(rect.center().x, rect.y_range(), Stroke::new(1.0, p().line));
}

/// Paints an image into a box without distorting it.
pub fn picture(painter: &Painter, texture: &egui::TextureHandle, into: Rect) -> Rect {
    let size = texture.resolution_vec2();
    let scale = (into.width() / size.x).min(into.height() / size.y);
    let rect = Rect::from_center_size(into.center(), size * scale);
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    painter.image(texture.id(), rect, uv, Color32::WHITE);
    rect
}

/// "0:07", "1:02:03"
pub fn clock(time: std::time::Duration) -> String {
    let s = time.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Lays out children left to right, vertically centered, in a line of fixed height.
pub fn line<R>(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let size = Vec2::new(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), add)
        .inner
}

/// Like [`line`], from the right edge.
pub fn from_right<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add)
        .inner
}

pub fn chevron(open: bool) -> &'static str {
    if open { icons::DOWN } else { icons::RIGHT }
}
