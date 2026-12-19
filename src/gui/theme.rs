//! Color palettes for the five themes. Every color the UI paints comes from here.

use super::preferences::{Theme, rgb};

pub(crate) const THEMES: [Theme; 5] = [
    Theme::Light,
    Theme::Dark,
    Theme::Blue,
    Theme::Green,
    Theme::Purple,
];

/// Colors as GDI `COLORREF` values (`0x00BBGGRR`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Palette {
    /// Window background behind the cards.
    pub(crate) bg: u32,
    /// Sidebar background.
    pub(crate) rail: u32,
    /// Cards and tiles.
    pub(crate) card: u32,
    /// Hairline borders and separators.
    pub(crate) border: u32,
    /// Text fields and segmented-control tracks.
    pub(crate) field: u32,
    pub(crate) field_border: u32,
    /// Hover wash for ghost buttons and nav items.
    pub(crate) hover: u32,
    pub(crate) text: u32,
    pub(crate) text_secondary: u32,
    pub(crate) muted: u32,
    pub(crate) accent: u32,
    /// Text and icons on an accent fill.
    pub(crate) on_accent: u32,
    /// Selected segment / nav item background.
    pub(crate) accent_soft: u32,
    pub(crate) success: u32,
    pub(crate) danger: u32,
    pub(crate) warning: u32,
    pub(crate) is_light: bool,
}

/// Mixes `a` toward `b`: `t_percent` 0 is `a`, 100 is `b`.
pub(crate) const fn mix(a: u32, b: u32, t_percent: u32) -> u32 {
    const fn channel(a: u32, b: u32, t: u32, shift: u32) -> u32 {
        let x = (a >> shift) & 0xff;
        let y = (b >> shift) & 0xff;
        (x * (100 - t) + y * t) / 100
    }
    channel(a, b, t_percent, 0)
        | channel(a, b, t_percent, 8) << 8
        | channel(a, b, t_percent, 16) << 16
}

impl Theme {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::Blue => "Ocean",
            Self::Green => "Forest",
            Self::Purple => "Violet",
        }
    }

    pub(crate) fn palette(self) -> Palette {
        // (bg, rail, card, border, accent)
        let (bg, rail, card, border, accent) = match self {
            Self::Light => (
                rgb(243, 244, 247),
                rgb(234, 236, 241),
                rgb(255, 255, 255),
                rgb(222, 226, 232),
                rgb(37, 99, 235),
            ),
            Self::Dark => (
                rgb(13, 17, 23),
                rgb(9, 12, 17),
                rgb(21, 27, 35),
                rgb(36, 43, 54),
                rgb(45, 212, 191),
            ),
            Self::Blue => (
                rgb(10, 19, 36),
                rgb(7, 14, 28),
                rgb(16, 30, 54),
                rgb(31, 50, 80),
                rgb(56, 189, 248),
            ),
            Self::Green => (
                rgb(10, 20, 16),
                rgb(7, 15, 12),
                rgb(16, 32, 25),
                rgb(30, 56, 44),
                rgb(52, 211, 153),
            ),
            Self::Purple => (
                rgb(18, 14, 27),
                rgb(13, 10, 20),
                rgb(28, 22, 41),
                rgb(47, 38, 66),
                rgb(192, 132, 252),
            ),
        };
        let is_light = self == Self::Light;
        let (text, text_secondary, muted) = if is_light {
            (rgb(17, 24, 39), rgb(55, 65, 81), rgb(107, 114, 128))
        } else {
            (rgb(230, 237, 243), rgb(176, 186, 198), rgb(118, 130, 145))
        };
        Palette {
            bg,
            rail,
            card,
            border,
            field: if is_light {
                rgb(246, 247, 249)
            } else {
                mix(bg, card, 30)
            },
            field_border: if is_light {
                rgb(209, 213, 220)
            } else {
                mix(border, text, 12)
            },
            hover: mix(card, text, if is_light { 6 } else { 8 }),
            text,
            text_secondary,
            muted,
            accent,
            on_accent: if is_light {
                rgb(255, 255, 255)
            } else {
                mix(bg, rgb(0, 0, 0), 40)
            },
            accent_soft: mix(card, accent, if is_light { 12 } else { 18 }),
            success: if is_light {
                rgb(22, 163, 74)
            } else {
                rgb(74, 222, 128)
            },
            danger: if is_light {
                rgb(220, 38, 38)
            } else {
                rgb(248, 113, 113)
            },
            warning: if is_light {
                rgb(217, 119, 6)
            } else {
                rgb(251, 191, 36)
            },
            is_light,
        }
    }
}
