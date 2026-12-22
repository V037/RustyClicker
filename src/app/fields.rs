//! Input fields that know about variables, keys, images and places on the screen.

use super::{
    cx::{Cx, Probe},
    icons,
    theme::{font, mono, p, tint},
    widgets::*,
};
use crate::{
    expr,
    flow::*,
    keys::{Combo, key_name, modifier_of, named_keys},
    win::{
        picker::{Mode, Picked},
        service,
    },
};
use eframe::egui::{
    self, Color32, CornerRadius, Id, Popup, PopupCloseBehavior, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, TextEdit, TextFormat, Ui, pos2, text::LayoutJob, vec2,
};
use std::collections::BTreeMap;

pub type Images = BTreeMap<String, ImageAsset>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// A calculation or number.
    Calc,
    /// One line of text with `{variables}`.
    Text,
    /// Several lines.
    Area,
    /// A file to open.
    File,
    /// A file to write.
    SaveFile,
    /// The name of a variable.
    Name,
}

/// A labeled text field.
pub fn text(
    ui: &mut Ui,
    cx: &mut Cx,
    id: Id,
    title: &str,
    value: &mut String,
    kind: Input,
    hint: &str,
) -> Response {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        let mut insert = None;
        line(ui, 22.0, |ui| {
            label(ui, title);
            from_right(ui, |ui| {
                if kind != Input::Name {
                    insert = variable_menu(ui, cx, id, kind == Input::Calc);
                }
                if matches!(kind, Input::File | Input::SaveFile)
                    && mini_button(ui, icons::FOLDER, "Browse").clicked()
                {
                    let dialog = rfd::FileDialog::new();
                    let path = if kind == Input::File {
                        dialog.pick_file()
                    } else {
                        dialog.save_file()
                    };
                    if let Some(path) = path {
                        *value = path.display().to_string();
                    }
                }
            });
        });
        if let Some(insert) = insert {
            put_at_cursor(ui.ctx(), id, value, &insert);
        }
        edit(ui, cx, id, value, kind, hint).accessible_name(title)
    })
    .inner
}

/// The bare field, without a label.
pub fn edit(
    ui: &mut Ui,
    cx: &mut Cx,
    id: Id,
    value: &mut String,
    kind: Input,
    hint: &str,
) -> Response {
    let calc = kind == Input::Calc;
    let wrong = match kind {
        Input::Calc if !value.trim().is_empty() => expr::check(value).err(),
        Input::Name if !value.is_empty() && !expr::valid_name(value) => {
            Some("Use letters, digits and _, without spaces".to_owned())
        }
        _ => None,
    };
    let face = if matches!(kind, Input::Calc | Input::Name) {
        mono(12.5)
    } else {
        font(13.5)
    };
    let mut highlight = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
        let (p, text) = (p(), text.as_str());
        let mut job = LayoutJob::default();
        let format = |color| TextFormat::simple(face.clone(), color);
        let mut at = 0;
        let holes = if matches!(kind, Input::Calc | Input::Name) {
            Vec::new()
        } else {
            expr::hole_ranges(text)
        };
        for hole in holes {
            job.append(&text[at..hole.start], 0.0, format(p.text));
            job.append(&text[hole.clone()], 0.0, format(p.accent));
            at = hole.end;
        }
        job.append(&text[at..], 0.0, format(p.text));
        job.wrap.max_width = if kind == Input::Area {
            width
        } else {
            f32::INFINITY
        };
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let field = if kind == Input::Area {
        TextEdit::multiline(value).desired_rows(3)
    } else {
        TextEdit::singleline(value).align(egui::Align2::LEFT_CENTER)
    };
    let response = ui
        .scope(|ui| {
            if wrong.is_some() {
                let red = Stroke::new(1.0, p().bad);
                ui.visuals_mut().widgets.inactive.bg_stroke = red;
                ui.visuals_mut().widgets.hovered.bg_stroke = red;
            }
            ui.add(
                field
                    .id(id)
                    .hint_text(RichText::new(hint).color(p().faint))
                    .margin(vec2(9.0, 6.0))
                    .desired_width(ui.available_width())
                    .layouter(&mut highlight),
            )
        })
        .inner;
    if std::mem::take(&mut cx.focus_first) {
        response.request_focus();
    }
    if let Some(wrong) = wrong {
        ui.label(RichText::new(wrong).size(12.0).color(p().bad));
    } else if calc && let Some(now) = preview(cx, value) {
        ui.label(
            RichText::new(format!("now {now}"))
                .size(12.0)
                .color(p().faint),
        );
    }
    response
}

/// What a calculation gives with the values of the last run.
fn preview(cx: &Cx, src: &str) -> Option<String> {
    let used = expr::check(src).ok()?;
    if used.is_empty() || ["random", "pick", "now"].iter().any(|f| src.contains(f)) {
        return None;
    }
    let find = |name: &str| {
        cx.values
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    };
    if !used.iter().all(|name| find(name).is_some()) {
        return None;
    }
    let text = expr::eval(src, &find).ok()?.to_string();
    let line = text.lines().next().unwrap_or("").chars().take(40).collect();
    Some(line)
}

fn put_at_cursor(ctx: &egui::Context, id: Id, value: &mut String, insert: &str) {
    let state = TextEdit::load_state(ctx, id);
    let at = state
        .and_then(|s| s.cursor.char_range())
        .map(|r| usize::from(r.primary.index));
    let byte = at
        .and_then(|at| value.char_indices().nth(at).map(|(i, _)| i))
        .unwrap_or(value.len());
    value.insert_str(byte, insert);
    ctx.memory_mut(|m| m.request_focus(id));
}

/// The `{ }` button: variables and functions to insert.
fn variable_menu(ui: &mut Ui, cx: &Cx, id: Id, calc: bool) -> Option<String> {
    let button = mini_button(ui, icons::VARIABLE, "Insert a variable or function");
    let mut chosen = None;
    let wrap = |name: &str| {
        if calc {
            name.to_owned()
        } else {
            format!("{{{name}}}")
        }
    };
    Popup::menu(&button)
        .id(id.with("vars"))
        .width(300.0)
        .show(|ui| {
            egui::ScrollArea::vertical()
                .max_height(380.0)
                .show(ui, |ui| {
                    let mut entry = |ui: &mut Ui, name: &str, about: &str, insert: String| {
                        let response = menu_item_key(ui, "", name, about, false);
                        if response.clicked() {
                            chosen = Some(insert);
                        }
                    };
                    let own: Vec<&String> = cx.vars.iter().filter(|v| !v.ends_with(".*")).collect();
                    if !own.is_empty() {
                        label(ui, "This flow");
                    }
                    for name in own {
                        let value = cx
                            .values
                            .get(name)
                            .map(|v| v.to_string())
                            .unwrap_or_default();
                        let short: String = value
                            .lines()
                            .next()
                            .unwrap_or("")
                            .chars()
                            .take(18)
                            .collect();
                        entry(ui, name, &short, wrap(name));
                    }
                    label(ui, "Always there");
                    for (name, about) in BUILT_IN_VARS {
                        let about = about.split(',').next().unwrap_or(about);
                        entry(ui, name, about, wrap(name));
                    }
                    label(ui, "Functions");
                    for f in expr::FUNCTIONS {
                        let response =
                            menu_item_key(ui, "", f.usage, "", false).on_hover_text(f.help);
                        if response.clicked() {
                            chosen = Some(wrap(f.usage));
                        }
                    }
                });
        });
    chosen
}

/// A field that takes its key combination from the keyboard. `any` also allows Escape.
pub fn hotkey(ui: &mut Ui, cx: &mut Cx, id: Id, keys: &mut Combo, any: bool) -> bool {
    let p = p();
    let before = *keys;
    let waiting = cx.capturing.as_ref().is_some_and(|(i, _)| *i == id);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        let text = match (waiting, keys.is_set()) {
            (true, _) => "Press a key…".to_owned(),
            (false, true) => keys.to_string(),
            (false, false) => "Not set".to_owned(),
        };
        let width = (text_width(ui, &text, font(13.5)) + 26.0).max(112.0);
        let (rect, response) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &text));
        let border = if waiting {
            p.accent
        } else if response.hovered() {
            p.faint
        } else {
            p.line
        };
        ui.painter().rect(
            rect,
            7.0,
            p.field,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let color = if waiting {
            p.accent
        } else if keys.is_set() {
            p.text
        } else {
            p.faint
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            &text,
            font(13.5),
            color,
        );
        let response = response.on_hover_text("Click, then press the keys");
        if response.clicked() && !waiting {
            cx.capturing = Some((id, crate::win::keys_down()));
            service::suspend_hotkeys(true);
        } else if waiting && response.clicked_elsewhere() {
            stop_capture(cx);
        }
        let more = mini_button(ui, icons::DOWN, "Choose from a list");
        Popup::menu(&more)
            .id(id.with("keys"))
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(220.0);
                ui.horizontal(|ui| {
                    for (name, on) in [
                        ("Ctrl", &mut keys.ctrl),
                        ("Alt", &mut keys.alt),
                        ("Shift", &mut keys.shift),
                        ("Win", &mut keys.win),
                    ] {
                        if ui.selectable_label(*on, name).clicked() {
                            *on = !*on;
                        }
                    }
                });
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        if menu_item(ui, icons::CANCEL, "Not set", false).clicked() {
                            *keys = Combo::default();
                            Popup::close_all(ui.ctx());
                        }
                        let letters = (0x41..=0x5A).chain(0x30..=0x39).chain(0x70..=0x7B);
                        for vk in named_keys().map(|(vk, _)| vk).chain(letters) {
                            if menu_item(ui, "", &key_name(vk), keys.vk == vk).clicked() {
                                keys.vk = vk;
                                Popup::close_all(ui.ctx());
                            }
                        }
                    });
            });
    });
    if let Some((_, known)) = cx.capturing.as_mut().filter(|(i, _)| *i == id) {
        let down = crate::win::keys_down();
        // Keys that were down when the capture began do not count until released.
        known.retain(|vk| down.contains(vk));
        let mut combo = Combo::default();
        for vk in &down {
            match modifier_of(*vk) {
                Some(0x11) => combo.ctrl = true,
                Some(0x12) => combo.alt = true,
                Some(0x10) => combo.shift = true,
                Some(_) => combo.win = true,
                None => {}
            }
        }
        let main = down
            .iter()
            .find(|vk| modifier_of(**vk).is_none() && !known.contains(vk));
        if let Some(vk) = main {
            if *vk != 0x1B || any {
                *keys = Combo { vk: *vk, ..combo };
            }
            stop_capture(cx);
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(15));
    }
    *keys != before
}

pub fn stop_capture(cx: &mut Cx) {
    cx.capturing = None;
    service::suspend_hotkeys(false);
}

/// Says why a global hotkey will not work, if so.
pub fn hotkey_note(ui: &mut Ui, cx: &Cx, keys: Combo, own_use: &str) {
    if !keys.is_set() {
        return;
    }
    let other = cx
        .key_uses
        .iter()
        .find(|(k, what)| *k == keys && what != own_use);
    let note = if let Some((_, what)) = other {
        format!("{keys} is also used for {what}.")
    } else if service::is_refused(keys) {
        format!("Another program already uses {keys}.")
    } else {
        return;
    };
    ui.label(RichText::new(note).size(12.0).color(p().warn));
}

/// "Everywhere", "active window" or a marked area.
pub fn area(ui: &mut Ui, cx: &mut Cx, id: Id, title: &str, value: &mut Area) {
    #[derive(Clone, Copy, PartialEq)]
    enum Which {
        Everywhere,
        Window,
        Rect,
    }
    label(ui, title);
    let mut which = match value {
        Area::Everywhere => Which::Everywhere,
        Area::Window => Which::Window,
        Area::Rect { .. } => Which::Rect,
    };
    let options = [
        (Which::Everywhere, "Everywhere"),
        (Which::Window, "Active window"),
        (Which::Rect, "Area"),
    ];
    if segmented(ui, &mut which, &options) {
        match which {
            Which::Everywhere => *value = Area::Everywhere,
            Which::Window => *value = Area::Window,
            // Becomes an area once one is marked.
            Which::Rect => cx.pick(id, Mode::Region),
        }
    }
    if let Some(Picked::Region { rect, .. }) = cx.take_picked(id) {
        *value = Area::Rect {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
        };
    }
    if let Area::Rect { x, y, w, h } = *value {
        ui.horizontal(|ui| {
            dim(ui, format!("{w} × {h} at {x}, {y}"));
            if button_sized(ui, icons::CROP, "Mark again", Style::Quiet, 24.0, 0.0).clicked() {
                cx.pick(id, Mode::Region);
            }
        });
    }
}

/// The result of "Find now".
fn probe_line(
    ui: &mut Ui,
    cx: &mut Cx,
    id: Id,
    probe: impl FnOnce() -> Option<Probe>,
) -> Option<f32> {
    let mut suggested = None;
    ui.horizontal_wrapped(|ui| {
        let searching = cx.probing(id);
        let text = if searching {
            "Looking…"
        } else {
            "Find it now"
        };
        if button_sized(ui, icons::SEARCH, text, Style::Normal, 27.0, 0.0).clicked()
            && let Some(probe) = probe()
        {
            cx.probe(id, probe);
        }
        if let Some(result) = cx.probe_result(id).cloned() {
            let color = if result.good { p().good } else { p().warn };
            ui.label(RichText::new(&result.text).size(12.5).color(color));
            if let Some(strict) = result.suggest
                && button_sized(
                    ui,
                    "",
                    &format!("Yes, accept {:.0}%", strict * 100.0),
                    Style::Quiet,
                    24.0,
                    0.0,
                )
                .clicked()
            {
                suggested = Some(strict);
                cx.forget_probe(id);
            }
        }
    });
    suggested
}

/// Choosing a picture and how closely it must match. `offset` is where to act, seen from
/// the picture's center.
pub fn look(
    ui: &mut Ui,
    cx: &mut Cx,
    images: &mut Images,
    id: Id,
    value: &mut Look,
    offset: Option<(&mut i32, &mut i32)>,
) {
    let p = p();
    let texture = images
        .get(&value.image)
        .cloned()
        .and_then(|asset| cx.texture(&asset));
    if let Some(texture) = &texture {
        let size = vec2(ui.available_width(), 118.0);
        let sense = if offset.is_some() {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(size, sense);
        ui.painter().rect(
            rect,
            9.0,
            p.field,
            Stroke::new(1.0, p.line),
            StrokeKind::Inside,
        );
        // Small pictures are shown larger, but not blown up beyond recognition.
        let room = rect.shrink(8.0);
        let grown = Rect::from_center_size(
            room.center(),
            (texture.resolution_vec2() * 3.0).min(room.size()),
        );
        let shown = picture(ui.painter(), texture, grown);
        if let Some((dx, dy)) = offset {
            let scale = shown.width() / texture.resolution_vec2().x;
            if let Some(at) = response
                .interact_pointer_pos()
                .filter(|_| response.clicked())
            {
                let from_center = (at - shown.center()) / scale;
                (*dx, *dy) = (from_center.x.round() as i32, from_center.y.round() as i32);
            }
            let spot = shown.center() + vec2(*dx as f32, *dy as f32) * scale;
            let spot = spot.clamp(rect.min, rect.max);
            for (width, color) in [(4.0, Color32::from_black_alpha(140)), (1.6, Color32::WHITE)] {
                ui.painter()
                    .circle_stroke(spot, 6.0, Stroke::new(width, color));
            }
            ui.painter().circle_filled(spot, 1.8, p.accent);
            response.on_hover_text("Click where the mouse should go");
            if (*dx, *dy) != (0, 0) {
                ui.horizontal(|ui| {
                    dim(ui, format!("{dx:+}, {dy:+} from the center"));
                    if button_sized(ui, "", "Center", Style::Quiet, 22.0, 0.0).clicked() {
                        (*dx, *dy) = (0, 0);
                    }
                });
            }
        }
    }

    ui.horizontal_wrapped(|ui| {
        let style = if texture.is_some() {
            Style::Normal
        } else {
            Style::Primary
        };
        let text = if texture.is_some() {
            "Capture again"
        } else {
            "Capture"
        };
        if button(ui, icons::CROP, text, style)
            .on_hover_text("Mark it on the screen")
            .clicked()
        {
            cx.pick(id.with("image"), Mode::Region);
        }
        if button(ui, icons::FOLDER, "File", Style::Normal).clicked()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Pictures", &["png", "jpg", "jpeg", "bmp"])
                .pick_file()
        {
            match image::open(&path) {
                Ok(image) => {
                    let name = path
                        .file_stem()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    replace_image(cx, images, value, &name, &image.to_rgba8());
                }
                Err(e) => cx.toast_bad(format!("This picture cannot be opened: {e}")),
            }
        }
        if images.len() > usize::from(texture.is_some()) {
            let more = button(ui, icons::DOWN, "Used before", Style::Normal);
            Popup::menu(&more).id(id.with("others")).show(|ui| {
                egui::ScrollArea::vertical()
                    .max_height(320.0)
                    .show(ui, |ui| {
                        for (image, asset) in images.iter() {
                            if image_item(ui, cx, asset).clicked() {
                                value.image.clone_from(image);
                                cx.forget_probe(id);
                            }
                        }
                    });
            });
        }
    });
    if let Some(Picked::Region { image, .. }) = cx.take_picked(id.with("image")) {
        let name = (1..)
            .map(|n| format!("Image {n}"))
            .find(|n| images.values().all(|a| a.name != *n));
        replace_image(cx, images, value, &name.unwrap_or_default(), &image);
        cx.forget_probe(id);
    }
    if texture.is_none() {
        dim(
            ui,
            "Mark a small, distinctive part: a button's label or icon, without changing background.",
        );
        return;
    }

    label(ui, "How exactly must it match?");
    let mut percent = (value.strict * 100.0).round();
    ui.spacing_mut().slider_width = ui.available_width() - 62.0;
    if ui
        .add(
            egui::Slider::new(&mut percent, 50.0..=99.0)
                .step_by(1.0)
                .fixed_decimals(0)
                .suffix("%"),
        )
        .accessible_name("Strictness")
        .changed()
    {
        value.strict = percent / 100.0;
        cx.forget_probe(id);
    }
    switch(ui, &mut value.color, "Colors must match too");
    area(ui, cx, id.with("area"), "Look in", &mut value.area);
    let (look, asset) = (value.clone(), images.get(&value.image).cloned());
    if let Some(strict) = probe_line(ui, cx, id, || {
        Some(Probe::Image {
            look,
            asset: asset?,
        })
    }) {
        value.strict = strict.clamp(0.5, 0.99);
    }
}

fn image_item(ui: &mut Ui, cx: &mut Cx, asset: &ImageAsset) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(210.0, 40.0), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, p().hover);
    }
    if let Some(texture) = cx.texture(asset) {
        picture(
            ui.painter(),
            &texture,
            Rect::from_min_size(rect.min + vec2(4.0, 4.0), vec2(70.0, 32.0)),
        );
    }
    let at = pos2(rect.left() + 84.0, rect.center().y);
    ui.painter().text(
        at,
        egui::Align2::LEFT_CENTER,
        &asset.name,
        font(13.0),
        p().text,
    );
    response
}

pub fn encode_png(image: &image::RgbaImage) -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut png, image::ImageFormat::Png)
        .expect("writing to memory works");
    png.into_inner()
}

fn replace_image(
    cx: &mut Cx,
    images: &mut Images,
    look: &mut Look,
    name: &str,
    image: &image::RgbaImage,
) {
    let id = format!("img{:08x}", expr::random_u64() as u32);
    let old = images.get(&look.image).map(|a| a.name.clone());
    images.insert(
        id.clone(),
        ImageAsset {
            // Capturing again keeps the name.
            name: old.unwrap_or_else(|| name.to_owned()),
            png: std::sync::Arc::new(encode_png(image)),
        },
    );
    let old = std::mem::replace(&mut look.image, id);
    cx.replaced_image = Some(old);
}

/// A color with a swatch, its code, and a picker.
pub fn color(ui: &mut Ui, cx: &mut Cx, id: Id, value: &mut String, tolerance: &mut u8) {
    label(ui, "Color");
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
        let shown =
            parse_color(value).map_or(Color32::TRANSPARENT, |[r, g, b]| Color32::from_rgb(r, g, b));
        ui.painter().rect(
            rect,
            7.0,
            shown,
            Stroke::new(1.0, p().line),
            StrokeKind::Inside,
        );
        ui.add(
            TextEdit::singleline(value)
                .id(id.with("code"))
                .font(mono(12.5))
                .hint_text("#rrggbb")
                .margin(vec2(9.0, 7.0))
                .desired_width(76.0),
        )
        .accessible_name("Color code");
        if button(ui, icons::TARGET, "Pick", Style::Normal).clicked() {
            cx.pick(id, Mode::Point);
        }
    });
    if let Some(Picked::Point { rgb, .. }) = cx.take_picked(id) {
        *value = color_text(rgb);
    }
    label(ui, "How different may it be?");
    ui.spacing_mut().slider_width = ui.available_width() - 62.0;
    ui.add(egui::Slider::new(tolerance, 0..=100))
        .accessible_name("Tolerance");
}

/// X and Y, typed or picked on the screen. Also picks the color there, if wanted.
pub fn point(
    ui: &mut Ui,
    cx: &mut Cx,
    id: Id,
    x: &mut String,
    y: &mut String,
    mut rgb: Option<&mut String>,
) {
    let empty = x.is_empty() && y.is_empty();
    let look = if empty { Style::Primary } else { Style::Normal };
    if button(ui, icons::TARGET, "Pick on the screen", look).clicked() {
        cx.pick(id, Mode::Point);
    }
    if let Some(Picked::Point {
        x: px,
        y: py,
        rgb: color,
    }) = cx.take_picked(id)
    {
        (*x, *y) = (px.to_string(), py.to_string());
        if let Some(rgb) = &mut rgb {
            **rgb = color_text(color);
        }
    }
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 8.0) / 2.0;
        for (name, value) in [("X", x), ("Y", y)] {
            ui.allocate_ui(vec2(width, 0.0), |ui| {
                text(ui, cx, id.with(name), name, value, Input::Calc, "0")
            });
        }
    });
}

/// Any place on the screen.
pub fn target(
    ui: &mut Ui,
    cx: &mut Cx,
    images: &mut Images,
    id: Id,
    title: &str,
    value: &mut Target,
) {
    label(ui, title);
    let index = match value {
        Target::Point { .. } => 0,
        Target::Image { .. } => 1,
        Target::Text { .. } => 2,
        Target::Color { .. } => 3,
        Target::Cursor => 4,
        Target::Last => 5,
    };
    let mut chosen = index;
    let options = [
        (0, "A point"),
        (1, "An image on the screen"),
        (2, "Words on the screen"),
        (3, "A color on the screen"),
        (4, "Where the mouse is"),
        (5, "The thing found last"),
    ];
    let width = ui.available_width() - 8.0;
    if dropdown(ui, id.with("kind"), title, &mut chosen, &options, width) && chosen != index {
        *value = match chosen {
            0 => Target::Point {
                x: String::new(),
                y: String::new(),
                window: false,
            },
            1 => Target::Image {
                look: Default::default(),
                dx: 0,
                dy: 0,
            },
            2 => Target::Text {
                text: String::new(),
                area: Area::Everywhere,
            },
            3 => Target::Color {
                color: String::new(),
                tolerance: 12,
                area: Area::Everywhere,
            },
            4 => Target::Cursor,
            _ => Target::Last,
        };
    }
    match value {
        Target::Point { x, y, window } => {
            point(ui, cx, id, x, y, None);
            switch(ui, window, "Measured from the active window's corner");
        }
        Target::Image { look: l, dx, dy } => look(ui, cx, images, id, l, Some((dx, dy))),
        Target::Text { text: t, area: a } => words(ui, cx, id, t, a),
        Target::Color {
            color: c,
            tolerance,
            area: a,
        } => {
            color(ui, cx, id, c, tolerance);
            area(ui, cx, id.with("area"), "Look in", a);
            let (rgb, tolerance, area) = (parse_color(c), *tolerance, *a);
            probe_line(ui, cx, id, || {
                Some(Probe::Color {
                    rgb: rgb?,
                    tolerance,
                    area,
                })
            });
        }
        Target::Cursor => {}
        Target::Last => {
            dim(
                ui,
                "Where the last image, text or color was found, for example by an \"If\" or \"Wait until\".",
            );
        }
    }
}

fn words(ui: &mut Ui, cx: &mut Cx, id: Id, value: &mut String, a: &mut Area) {
    text(ui, cx, id.with("words"), "Text", value, Input::Text, "Save");
    area(ui, cx, id.with("area"), "Look in", a);
    let (text, area) = (value.clone(), *a);
    let find = || (!text.trim().is_empty()).then_some(Probe::Text { text, area });
    probe_line(ui, cx, id, find);
}

/// "Read it now", for steps that read text off the screen.
pub fn read_now(ui: &mut Ui, cx: &mut Cx, id: Id, area: Area) {
    let text = if cx.probing(id) {
        "Reading…"
    } else {
        "Read it now"
    };
    if button_sized(ui, icons::SEARCH, text, Style::Normal, 27.0, 0.0).clicked() {
        cx.probe(id, Probe::Read { area });
    }
    if let Some(result) = cx.probe_result(id) {
        let color = if result.good { p().text } else { p().warn };
        ui.label(
            RichText::new(result.text.chars().take(400).collect::<String>())
                .size(12.5)
                .color(color),
        );
    }
}

/// The conditions of "if", "while" and "wait until".
pub fn cond(ui: &mut Ui, cx: &mut Cx, images: &mut Images, id: Id, value: &mut Cond) {
    let mut remove = None;
    let count = value.tests.len();
    for (i, test) in value.tests.iter_mut().enumerate() {
        if i > 0 {
            segmented(ui, &mut value.all, &[(true, "and"), (false, "or")]);
        }
        let id = id.with(i);
        egui::Frame::new()
            .fill(tint(p().hover, 0.45))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(10.0)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if one_test(ui, cx, images, id, test, count > 1) {
                    remove = Some(i);
                }
            });
    }
    if let Some(i) = remove {
        value.tests.remove(i);
    }
    if button_sized(ui, icons::ADD, "Another condition", Style::Quiet, 26.0, 0.0).clicked() {
        value.tests.push(
            Check::Calc {
                expr: String::new(),
            }
            .into(),
        );
    }
}

fn one_test(
    ui: &mut Ui,
    cx: &mut Cx,
    images: &mut Images,
    id: Id,
    test: &mut Test,
    removable: bool,
) -> bool {
    let index = match test.check {
        Check::Image { .. } => 0,
        Check::Text { .. } => 1,
        Check::Pixel { .. } => 2,
        Check::Window { .. } => 3,
        Check::KeyHeld { .. } => 4,
        Check::FileExists { .. } => 5,
        Check::Calc { .. } => 6,
    };
    let mut chosen = index;
    let options = [
        (0, "Image"),
        (1, "Words"),
        (2, "Pixel color"),
        (3, "Window"),
        (4, "Key"),
        (5, "File"),
        (6, "Calculation"),
    ];
    let mut remove = false;
    ui.horizontal(|ui| {
        if dropdown(
            ui,
            id.with("kind"),
            "Kind of condition",
            &mut chosen,
            &options,
            104.0,
        ) && chosen != index
        {
            let empty = String::new;
            test.check = match chosen {
                0 => Check::Image {
                    look: Default::default(),
                },
                1 => Check::Text {
                    text: empty(),
                    area: Area::Everywhere,
                },
                2 => Check::Pixel {
                    x: empty(),
                    y: empty(),
                    color: empty(),
                    tolerance: 12,
                },
                3 => Check::Window {
                    title: empty(),
                    active: false,
                },
                4 => Check::KeyHeld {
                    key: Combo::default(),
                },
                5 => Check::FileExists { path: empty() },
                _ => Check::Calc { expr: empty() },
            };
        }
        let (yes, no) = match test.check {
            Check::Image { .. } | Check::Text { .. } => ("visible", "not visible"),
            Check::Pixel { .. } => ("is", "is not"),
            Check::Window { .. } => ("open", "not open"),
            Check::KeyHeld { .. } => ("held", "not held"),
            Check::FileExists { .. } => ("exists", "missing"),
            Check::Calc { .. } => ("true", "false"),
        };
        segmented(ui, &mut test.not, &[(false, yes), (true, no)]);
        if removable {
            remove = mini_button(ui, icons::CANCEL, "Remove this condition").clicked();
        }
    });
    match &mut test.check {
        Check::Image { look: l } => look(ui, cx, images, id, l, None),
        Check::Text { text: t, area: a } => words(ui, cx, id, t, a),
        Check::Pixel {
            x,
            y,
            color: c,
            tolerance,
        } => {
            point(ui, cx, id, x, y, Some(c));
            color(ui, cx, id.with("color"), c, tolerance);
        }
        Check::Window { title, active } => {
            window_title(ui, cx, id, title);
            switch(ui, active, "It must be the active window");
        }
        Check::KeyHeld { key } => {
            hotkey(ui, cx, id.with("key"), key, true);
        }
        Check::FileExists { path } => {
            text(
                ui,
                cx,
                id.with("path"),
                "File or folder",
                path,
                Input::File,
                "C:\\report.pdf",
            );
        }
        Check::Calc { expr } => {
            text(
                ui,
                cx,
                id.with("calc"),
                "Calculation",
                expr,
                Input::Calc,
                "count > 10 and ok",
            );
        }
    }
    remove
}

/// Part of a window title or program name, with a list of the open windows.
pub fn window_title(ui: &mut Ui, cx: &mut Cx, id: Id, title: &mut String) {
    text(
        ui,
        cx,
        id.with("title"),
        "Title or program contains",
        title,
        Input::Text,
        "notepad.exe",
    );
    let open = button_sized(ui, icons::DOWN, "Open windows", Style::Quiet, 24.0, 0.0);
    Popup::menu(&open)
        .id(id.with("windows"))
        .width(320.0)
        .show(|ui| {
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for window in crate::win::host::list_windows() {
                        let name: String = window.title.chars().take(38).collect();
                        if menu_item_key(ui, "", &name, &window.program, false).clicked() {
                            // The program name stays the same; titles change with the document.
                            *title = window.program;
                        }
                    }
                });
        });
}
