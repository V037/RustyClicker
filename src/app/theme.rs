//! Colors, fonts and spacing.

use crate::{flow::Kind, store::Accent};
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Shadow,
    Stroke, TextStyle, vec2,
};
use std::{cell::Cell, sync::Arc};

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    /// Window background; the sidebar sits directly on it.
    pub base: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub field: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    pub accent: Color32,
    /// Text on an accent-colored surface.
    pub on_accent: Color32,
    pub good: Color32,
    pub warn: Color32,
    pub bad: Color32,
}

const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

impl Palette {
    pub const fn new(dark: bool, accent: Accent) -> Self {
        let accent = hex(match (accent, dark) {
            (Accent::Rust, true) => 0xE0_66_3C,
            (Accent::Rust, false) => 0xC4_4E_25,
            (Accent::Blue, true) => 0x5B_9D_F5,
            (Accent::Blue, false) => 0x2A_6F_D6,
            (Accent::Green, true) => 0x4C_B8_7E,
            (Accent::Green, false) => 0x1F_85_50,
            (Accent::Violet, true) => 0xA1_82_EE,
            (Accent::Violet, false) => 0x74_50_CE,
            (Accent::Gold, true) => 0xE2_B1_4A,
            (Accent::Gold, false) => 0x9A_6B_0B,
        });
        if dark {
            Self {
                dark,
                base: hex(0x17_18_1B),
                panel: hex(0x1E_1F_23),
                raised: hex(0x27_28_2D),
                hover: hex(0x2F_30_37),
                field: hex(0x15_16_19),
                line: hex(0x33_34_3B),
                text: hex(0xE9_E7_E4),
                dim: hex(0x9F_9D_A6),
                faint: hex(0x6B_6A_74),
                accent,
                on_accent: hex(0x16_12_10),
                good: hex(0x57_C7_8B),
                warn: hex(0xE3_B3_41),
                bad: hex(0xF0_6A_6A),
            }
        } else {
            Self {
                dark,
                base: hex(0xEC_EA_E6),
                panel: hex(0xF8_F7_F5),
                raised: hex(0xFF_FF_FF),
                hover: hex(0xEE_EC_E8),
                field: hex(0xFF_FF_FF),
                line: hex(0xD9_D6_D0),
                text: hex(0x25_24_28),
                dim: hex(0x66_64_6C),
                faint: hex(0x97_95_9C),
                accent,
                on_accent: hex(0xFF_FF_FF),
                good: hex(0x1F_85_50),
                warn: hex(0x9A_6B_0B),
                bad: hex(0xC7_38_38),
            }
        }
    }

    pub fn kind(&self, kind: Kind) -> Color32 {
        hex(match (kind, self.dark) {
            (Kind::Mouse, true) => 0x6A_A8_F7,
            (Kind::Keyboard, true) => 0xAE_90_F2,
            (Kind::Wait, true) => 0xE3_B3_41,
            (Kind::Logic, true) => 0x57_C7_8B,
            (Kind::Data, true) => 0x3F_BF_CC,
            (Kind::System, true) => 0xEE_7C_96,
            (Kind::Note, true) => 0x9F_9D_A6,
            (Kind::Mouse, false) => 0x2A_6F_D6,
            (Kind::Keyboard, false) => 0x74_50_CE,
            (Kind::Wait, false) => 0x9A_6B_0B,
            (Kind::Logic, false) => 0x1F_85_50,
            (Kind::Data, false) => 0x0E_7D_8A,
            (Kind::System, false) => 0xBE_3A_5B,
            (Kind::Note, false) => 0x66_64_6C,
        })
    }
}

thread_local!(static CURRENT: Cell<Palette> = const { Cell::new(Palette::new(true, Accent::Rust)) });

/// The palette in use.
pub fn p() -> Palette {
    CURRENT.get()
}

/// A see-through version of a color, for tinted surfaces.
pub fn tint(color: Color32, amount: f32) -> Color32 {
    color.gamma_multiply(amount)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}
pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}
pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

/// Uses the fonts Windows already has, so the program does not have to carry them.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let folder = std::env::var_os("WINDIR")
        .map_or_else(|| "C:\\Windows".into(), std::path::PathBuf::from)
        .join("Fonts");
    let mut load = |name: &str, files: &[&str]| {
        for file in files {
            if let Ok(bytes) = std::fs::read(folder.join(file)) {
                fonts
                    .font_data
                    .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
                return true;
            }
        }
        false
    };
    let regular = load("ui", &["segoeui.ttf"]);
    let semibold = load("ui bold", &["seguisb.ttf", "segoeuib.ttf"]);
    let code = load("code", &["consola.ttf", "CascadiaMono.ttf"]);
    let glyphs = load("icons", &["SegoeIcons.ttf", "segmdl2.ttf"]);

    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let family = |own: bool, name: &str| {
        let mut list: Vec<String> = own.then(|| name.to_owned()).into_iter().collect();
        list.extend(fallback.iter().cloned());
        list
    };
    fonts
        .families
        .insert(FontFamily::Proportional, family(regular, "ui"));
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), family(semibold, "ui bold"));
    fonts
        .families
        .insert(FontFamily::Name("icons".into()), family(glyphs, "icons"));
    if code {
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "code".to_owned());
    }
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context, dark: bool, accent: Accent) {
    let p = Palette::new(dark, accent);
    CURRENT.set(p);
    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    let mut style = (*ctx.style_of(theme)).clone();

    style.text_styles = [
        (TextStyle::Heading, bold(20.0)),
        (TextStyle::Body, font(13.5)),
        (TextStyle::Button, font(13.5)),
        (TextStyle::Small, font(12.0)),
        (TextStyle::Monospace, mono(12.5)),
    ]
    .into();
    let s = &mut style.spacing;
    s.item_spacing = vec2(8.0, 6.0);
    s.button_padding = vec2(10.0, 5.0);
    s.interact_size = vec2(28.0, 28.0);
    s.menu_margin = Margin::same(6);
    s.icon_width = 17.0;
    s.icon_width_inner = 9.0;
    s.combo_width = 60.0;
    s.scroll = egui::style::ScrollStyle::thin();
    style.interaction.selectable_labels = false;
    style.interaction.tooltip_delay = 0.35;
    style.animation_time = 0.1;

    let v = &mut style.visuals;
    v.dark_mode = dark;
    v.override_text_color = Some(p.text);
    v.weak_text_color = Some(p.dim);
    v.panel_fill = p.panel;
    v.window_fill = p.raised;
    v.window_stroke = Stroke::new(1.0, p.line);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(9);
    v.extreme_bg_color = p.field;
    v.text_edit_bg_color = Some(p.field);
    v.faint_bg_color = p.raised;
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.warn;
    v.error_fg_color = p.bad;
    v.selection.bg_fill = tint(p.accent, 0.35);
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.slider_trailing_fill = true;
    let shade = Color32::from_black_alpha(if dark { 110 } else { 36 });
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: shade,
    };
    v.window_shadow = Shadow {
        offset: [0, 12],
        blur: 40,
        spread: 0,
        color: shade,
    };
    let radius = CornerRadius::same(7);
    let set =
        |w: &mut egui::style::WidgetVisuals, fill: Color32, border: Color32, text: Color32| {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, border);
            w.fg_stroke = Stroke::new(1.0, text);
            w.corner_radius = radius;
            w.expansion = 0.0;
        };
    set(&mut v.widgets.noninteractive, p.panel, p.line, p.text);
    set(&mut v.widgets.inactive, p.raised, p.line, p.text);
    set(&mut v.widgets.hovered, p.hover, p.faint, p.text);
    set(&mut v.widgets.active, p.hover, p.accent, p.text);
    set(&mut v.widgets.open, p.hover, p.faint, p.text);
    ctx.set_style_of(theme, style);
}
