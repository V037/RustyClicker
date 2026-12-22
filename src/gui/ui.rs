//! Immediate-mode widgets. The same view code runs in two passes:
//! - layout: places the native child controls (text fields, the logic tree);
//! - paint: draws everything else and records where each action can be clicked.
//!
//! Keeping both in one function means what is drawn and what is clickable can never
//! drift apart.

use super::paint::{Align, Canvas, Font, Rect};
use super::preferences::{ClassicalLocationMode, ClassicalRepeatMode, Theme};
use super::state::ActivePanel;
use super::theme::{Palette, mix};
use crate::input::{ClickButton, ClickType};
use windows::Win32::Foundation::HWND;

/// Something the user can do by clicking.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    Nav(ActivePanel),
    /// Clicking a field's frame (around the native edit) focuses the edit.
    Focus(HWND),
    Minimize,
    Close,
    TogglePin,
    Start,
    Stop,
    ClassicButton(ClickButton),
    ClassicType(ClickType),
    RepeatMode(ClassicalRepeatMode),
    LocationMode(ClassicalLocationMode),
    ToggleRandom,
    PickLocation,
    ChooseImage(usize),
    ClearImage(usize),
    AddSlot,
    Threads(usize),
    LogicAdd(LogicStep),
    LogicDelete,
    LogicMove(bool),
    LogicImport,
    LogicExport,
    Theme(Theme),
    ToggleHide,
    RelaunchAdmin,
    DismissInputError,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LogicStep {
    Click,
    Wait,
    Loop,
    If,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    pub(crate) rect: Rect,
    pub(crate) action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ButtonStyle {
    Primary,
    Danger,
    Secondary,
    Ghost,
}

/// A native child control placed by the layout pass.
pub(crate) struct Placement {
    pub(crate) control: HWND,
    pub(crate) rect: Rect,
}

pub(crate) struct Ui<'a> {
    canvas: Option<&'a Canvas<'a>>,
    pub(crate) p: Palette,
    pub(crate) scale: f32,
    pub(crate) hits: Vec<Hit>,
    pub(crate) placements: Vec<Placement>,
    mouse: Option<(i32, i32)>,
    pressed: Option<Action>,
    /// The text field that has keyboard focus (drawn with an accent border).
    focused: HWND,
    /// Text height of the body font, for vertically centering text fields.
    pub(crate) body_height: i32,
    /// Rows of the image grid that do not fit (set by the images view).
    pub(crate) max_scroll: i32,
}

impl<'a> Ui<'a> {
    pub(crate) fn new(
        canvas: Option<&'a Canvas<'a>>,
        palette: Palette,
        scale: f32,
        mouse: Option<(i32, i32)>,
        pressed: Option<Action>,
        focused: HWND,
    ) -> Self {
        Self {
            canvas,
            p: palette,
            scale,
            hits: Vec::new(),
            placements: Vec::new(),
            mouse,
            pressed,
            focused,
            body_height: super::scale(19, scale),
            max_scroll: 0,
        }
    }

    /// Logical pixels (96 DPI) to device pixels.
    pub(crate) fn px(&self, logical: i32) -> i32 {
        super::scale(logical, self.scale)
    }

    pub(crate) fn painting(&self) -> Option<&Canvas<'a>> {
        self.canvas
    }

    pub(crate) fn hovered(&self, rect: Rect) -> bool {
        self.mouse.is_some_and(|(x, y)| rect.contains(x, y))
    }

    fn state_fill(&self, rect: Rect, action: Action, base: u32, hover: u32) -> u32 {
        if self.pressed == Some(action) && self.hovered(rect) {
            mix(hover, self.p.text, 8)
        } else if self.hovered(rect) {
            hover
        } else {
            base
        }
    }

    pub(crate) fn hit(&mut self, rect: Rect, action: Action) {
        self.hits.push(Hit { rect, action });
    }

    // ------------------------------------------------------------------ basics

    pub(crate) fn fill(&self, rect: Rect, color: u32) {
        if let Some(c) = self.canvas {
            c.fill(rect, color);
        }
    }

    pub(crate) fn card(&self, rect: Rect) {
        if let Some(c) = self.canvas {
            c.round_rect(rect, self.px(10), Some(self.p.card), Some(self.p.border));
        }
    }

    pub(crate) fn text(&self, rect: Rect, text: &str, font: Font, color: u32, align: Align) {
        if let Some(c) = self.canvas {
            c.text(rect, text, font, color, align);
        }
    }

    pub(crate) fn paragraph(&self, rect: Rect, text: &str, font: Font, color: u32) {
        if let Some(c) = self.canvas {
            c.paragraph(rect, text, font, color);
        }
    }

    /// Small uppercase heading at the top of a card.
    pub(crate) fn section(&self, rect: Rect, text: &str) {
        self.text(
            rect,
            &text.to_uppercase(),
            Font::SmallStrong,
            self.p.muted,
            Align::Left,
        );
    }

    // ----------------------------------------------------------------- controls

    /// A push button with optional icon and an optional right-aligned hint (e.g. "F1").
    pub(crate) fn button(
        &mut self,
        rect: Rect,
        text: &str,
        glyph: Option<char>,
        hint: Option<&str>,
        style: ButtonStyle,
        action: Action,
    ) {
        self.hit(rect, action);
        let Some(c) = self.canvas else {
            return;
        };
        let p = self.p;
        let (base, hover, fg, border) = match style {
            ButtonStyle::Primary => (p.accent, mix(p.accent, p.text, 12), p.on_accent, None),
            ButtonStyle::Danger => (p.danger, mix(p.danger, p.text, 12), p.on_accent, None),
            ButtonStyle::Secondary => (p.field, p.hover, p.text, Some(p.field_border)),
            ButtonStyle::Ghost => (p.card, p.hover, p.text_secondary, None),
        };
        let fill = self.state_fill(rect, action, base, hover);
        if style == ButtonStyle::Ghost && fill == base {
            // Ghost buttons have no resting background.
        } else {
            c.round_rect(rect, self.px(8), Some(fill), border);
        }
        let font = if matches!(style, ButtonStyle::Primary | ButtonStyle::Danger) {
            Font::BodyStrong
        } else {
            Font::Body
        };
        let icon_w = if glyph.is_some() { self.px(22) } else { 0 };
        let text_w = c.measure(text, font);
        let content_w = icon_w + text_w;
        // The hint sits at the right edge; drop it when the label would run into it.
        let hint_w = hint.map_or(0, |h| c.measure(h, Font::Small) + self.px(14));
        let hint = hint.filter(|_| content_w + 2 * hint_w + self.px(8) <= rect.w);
        let mut x = rect.x + (rect.w - content_w) / 2;
        if let Some(glyph) = glyph {
            c.icon(Rect::new(x, rect.y, self.px(18), rect.h), glyph, false, fg);
            x += icon_w;
        }
        c.text(
            Rect::new(x, rect.y, text_w + 2, rect.h),
            text,
            font,
            fg,
            Align::Left,
        );
        if let Some(hint) = hint {
            let hint_rect = Rect::new(rect.right() - hint_w, rect.y, hint_w - self.px(12), rect.h);
            c.text(
                hint_rect,
                hint,
                Font::Small,
                mix(fg, base, 35),
                Align::Right,
            );
        }
    }

    /// Square, borderless icon button.
    pub(crate) fn icon_button(
        &mut self,
        rect: Rect,
        glyph: char,
        action: Action,
        active: bool,
        danger_hover: bool,
    ) {
        self.hit(rect, action);
        let Some(c) = self.canvas else {
            return;
        };
        let p = self.p;
        let hovered = self.hovered(rect);
        let fill = if hovered && danger_hover {
            Some(p.danger)
        } else if hovered {
            Some(self.state_fill(rect, action, p.hover, p.hover))
        } else if active {
            Some(p.accent_soft)
        } else {
            None
        };
        if let Some(fill) = fill {
            c.round_rect(rect, self.px(7), Some(fill), None);
        }
        let color = if hovered && danger_hover {
            p.on_accent.max(0xffffff * u32::from(!p.is_light))
        } else if active {
            p.accent
        } else {
            p.text_secondary
        };
        c.icon(rect, glyph, false, color);
    }

    /// A row of mutually exclusive options.
    pub(crate) fn segmented(
        &mut self,
        rect: Rect,
        options: &[&str],
        selected: usize,
        action: impl Fn(usize) -> Action,
    ) {
        let p = self.p;
        if let Some(c) = self.canvas {
            c.round_rect(rect, self.px(8), Some(p.field), Some(p.field_border));
        }
        let inner = rect.inset(self.px(3), self.px(3));
        for (index, (cell, label)) in inner
            .columns(options.len() as i32, self.px(2))
            .into_iter()
            .zip(options)
            .enumerate()
        {
            let act = action(index);
            self.hit(cell, act);
            let Some(c) = self.canvas else {
                continue;
            };
            let is_selected = index == selected;
            if is_selected {
                c.round_rect(cell, self.px(6), Some(p.accent_soft), None);
            } else if self.hovered(cell) {
                c.round_rect(cell, self.px(6), Some(p.hover), None);
            }
            let (font, color) = if is_selected {
                (Font::BodyStrong, p.accent)
            } else {
                (Font::Body, p.text_secondary)
            };
            c.text(cell, label, font, color, Align::Center);
        }
    }

    /// An on/off switch. `rect` is the whole clickable row; the switch is drawn at its left.
    pub(crate) fn toggle(&mut self, rect: Rect, on: bool, action: Action) -> Rect {
        self.hit(rect, action);
        let switch = Rect::new(
            rect.x,
            rect.y + (rect.h - self.px(20)) / 2,
            self.px(36),
            self.px(20),
        );
        if let Some(c) = self.canvas {
            let p = self.p;
            let track = if on {
                p.accent
            } else {
                mix(
                    p.field_border,
                    p.text,
                    if self.hovered(rect) { 15 } else { 0 },
                )
            };
            c.round_rect(switch, switch.h / 2, Some(track), None);
            let knob_size = switch.h - self.px(6);
            let knob_x = if on {
                switch.right() - self.px(3) - knob_size
            } else {
                switch.x + self.px(3)
            };
            let knob_color = if on {
                p.on_accent
            } else if p.is_light {
                p.card
            } else {
                p.text_secondary
            };
            c.circle(
                Rect::new(knob_x, switch.y + self.px(3), knob_size, knob_size),
                knob_color,
            );
        }
        Rect::new(
            switch.right() + self.px(10),
            rect.y,
            rect.w - switch.w - self.px(10),
            rect.h,
        )
    }

    /// A text field: draws the frame and places the native edit control inside it.
    pub(crate) fn field(
        &mut self,
        rect: Rect,
        control: HWND,
        prefix: Option<&str>,
        suffix: Option<&str>,
    ) {
        let pad = self.px(10);
        let prefix_w = if prefix.is_some() { self.px(18) } else { 0 };
        // Small-font text is about 6.5 px per character; leave a little air.
        let suffix_w = suffix.map_or(0, |s| self.px(4 + (13 * s.chars().count() as i32 + 1) / 2));
        let edit_h = self.body_height;
        let inner = Rect::new(
            rect.x + pad + prefix_w,
            rect.y + (rect.h - edit_h) / 2,
            (rect.w - 2 * pad - prefix_w - suffix_w).max(self.px(10)),
            edit_h,
        );
        self.hit(rect, Action::Focus(control));
        self.placements.push(Placement {
            control,
            rect: inner,
        });
        let Some(c) = self.canvas else {
            return;
        };
        let p = self.p;
        let border = if control == self.focused {
            p.accent
        } else if self.hovered(rect) {
            mix(p.field_border, p.text, 20)
        } else {
            p.field_border
        };
        c.round_rect(rect, self.px(8), Some(p.field), Some(border));
        if let Some(prefix) = prefix {
            c.text(
                Rect::new(rect.x + pad, rect.y, prefix_w, rect.h),
                prefix,
                Font::Small,
                p.muted,
                Align::Left,
            );
        }
        if let Some(suffix) = suffix {
            c.text(
                Rect::new(rect.right() - pad - suffix_w, rect.y, suffix_w, rect.h),
                suffix,
                Font::Small,
                p.muted,
                Align::Right,
            );
        }
    }

    /// A statistic tile: small label over a large value.
    pub(crate) fn stat(&self, rect: Rect, label: &str, value: &str, unit: &str, value_font: Font) {
        let Some(c) = self.canvas else {
            return;
        };
        let p = self.p;
        c.round_rect(rect, self.px(9), Some(p.card), Some(p.border));
        let inner = rect.inset(self.px(12), self.px(7));
        let (label_rect, value_rect) = inner.take_top(self.px(16), self.px(1));
        c.text(label_rect, label, Font::Small, p.muted, Align::Left);
        let value_w = c.measure(value, value_font);
        c.text(value_rect, value, value_font, p.text, Align::Left);
        if !unit.is_empty() {
            c.text(
                Rect::new(
                    value_rect.x + value_w + self.px(4),
                    value_rect.y + self.px(3),
                    value_rect.w - value_w,
                    value_rect.h,
                ),
                unit,
                Font::Small,
                p.muted,
                Align::Left,
            );
        }
    }

    /// A rounded status badge with a dot, right-aligned so it ends at `right`.
    /// Returns its rectangle.
    pub(crate) fn pill(&self, right: i32, y: i32, h: i32, text: &str, color: u32) -> Rect {
        let Some(c) = self.canvas else {
            return Rect::default();
        };
        let text_w = c.measure(text, Font::SmallStrong);
        let w = text_w + self.px(30);
        let rect = Rect::new(right - w, y, w, h);
        c.round_rect(rect, h / 2, Some(mix(self.p.card, color, 16)), None);
        let dot = self.px(7);
        c.circle(
            Rect::new(rect.x + self.px(11), rect.y + (h - dot) / 2, dot, dot),
            color,
        );
        c.text(
            Rect::new(rect.x + self.px(23), rect.y, text_w + self.px(4), h),
            text,
            Font::SmallStrong,
            color,
            Align::Left,
        );
        rect
    }
}
