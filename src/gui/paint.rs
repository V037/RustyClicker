//! Low-level painting: a double-buffered canvas with anti-aliased shapes (GDI+), crisp
//! ClearType text (GDI), the app's fonts and the icon font.

use super::gdi::OwnedGdiObject;
use windows::{
    Win32::{
        Foundation::{COLORREF, RECT, SIZE},
        Graphics::{
            Gdi::{
                BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap,
                CreateCompatibleDC, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH, DT_CENTER,
                DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
                DT_WORDBREAK, DeleteDC, DrawTextW, FW_NORMAL, FW_SEMIBOLD, GetTextExtentPoint32W,
                GetTextFaceW, HBITMAP, HDC, HFONT, HGDIOBJ, IntersectClipRect, OUT_DEFAULT_PRECIS,
                RestoreDC, SRCCOPY, SaveDC, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
            },
            GdiPlus::{
                CombineModeReplace, FillModeAlternate, FlushIntentionFlush, GdipAddPathArc,
                GdipClosePathFigure, GdipCreateFromHDC, GdipCreatePath, GdipCreatePen1,
                GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteGraphics, GdipDeletePath,
                GdipDeletePen, GdipDrawPath, GdipFillEllipse, GdipFillPath, GdipFlush,
                GdipResetClip, GdipSetClipRectI, GdipSetPixelOffsetMode, GdipSetSmoothingMode,
                GdiplusStartup, GdiplusStartupInput, GpBrush, GpGraphics, GpPath, GpPen,
                PixelOffsetModeHalf, SmoothingModeAntiAlias, UnitPixel,
            },
        },
    },
    core::{PCWSTR, w},
};

/// Icon glyphs (Segoe Fluent Icons / Segoe MDL2 Assets code points).
pub(crate) mod icon {
    pub(crate) const MOUSE: char = '\u{E962}';
    pub(crate) const PHOTO: char = '\u{E91B}';
    pub(crate) const FLOW: char = '\u{F003}';
    pub(crate) const SETTINGS: char = '\u{E713}';
    pub(crate) const PLAY: char = '\u{E768}';
    pub(crate) const STOP: char = '\u{E71A}';
    pub(crate) const PIN: char = '\u{E718}';
    pub(crate) const PINNED: char = '\u{E840}';
    pub(crate) const CLOSE: char = '\u{E8BB}';
    pub(crate) const MINIMIZE: char = '\u{E921}';
    pub(crate) const ADD: char = '\u{E710}';
    pub(crate) const DELETE: char = '\u{E74D}';
    pub(crate) const UP: char = '\u{E74A}';
    pub(crate) const DOWN: char = '\u{E74B}';
    pub(crate) const OPEN: char = '\u{E8E5}';
    pub(crate) const SAVE: char = '\u{E74E}';
    pub(crate) const TARGET: char = '\u{E81D}';
    pub(crate) const WARNING: char = '\u{E7BA}';
    pub(crate) const SHIELD: char = '\u{EA18}';
}

static GDIPLUS: std::sync::Once = std::sync::Once::new();

/// Starts GDI+ once for the process (needed before any shape is drawn).
pub(crate) fn init_gdiplus() {
    GDIPLUS.call_once(|| unsafe {
        let mut token = 0usize;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let _ = GdiplusStartup(&mut token, &input, std::ptr::null_mut());
        // Never shut down: GDI+ lives as long as the process.
    });
}

/// GDI+ wants ARGB; GDI colors are 0x00BBGGRR.
fn argb(color: u32, alpha: u8) -> u32 {
    let r = color & 0xff;
    let g = (color >> 8) & 0xff;
    let b = (color >> 16) & 0xff;
    (u32::from(alpha) << 24) | (r << 16) | (g << 8) | b
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rect {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: i32,
    pub(crate) h: i32,
}

impl Rect {
    pub(crate) const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub(crate) fn right(self) -> i32 {
        self.x + self.w
    }
    pub(crate) fn bottom(self) -> i32 {
        self.y + self.h
    }
    pub(crate) fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
    pub(crate) fn inset(self, dx: i32, dy: i32) -> Self {
        Self::new(
            self.x + dx,
            self.y + dy,
            (self.w - 2 * dx).max(0),
            (self.h - 2 * dy).max(0),
        )
    }
    /// Splits off `size` from the left; returns (left, rest).
    pub(crate) fn take_left(self, size: i32, gap: i32) -> (Self, Self) {
        let size = size.min(self.w);
        (
            Self::new(self.x, self.y, size, self.h),
            Self::new(
                self.x + size + gap,
                self.y,
                (self.w - size - gap).max(0),
                self.h,
            ),
        )
    }
    pub(crate) fn take_right(self, size: i32, gap: i32) -> (Self, Self) {
        let size = size.min(self.w);
        (
            Self::new(self.right() - size, self.y, size, self.h),
            Self::new(self.x, self.y, (self.w - size - gap).max(0), self.h),
        )
    }
    pub(crate) fn take_top(self, size: i32, gap: i32) -> (Self, Self) {
        let size = size.min(self.h);
        (
            Self::new(self.x, self.y, self.w, size),
            Self::new(
                self.x,
                self.y + size + gap,
                self.w,
                (self.h - size - gap).max(0),
            ),
        )
    }
    pub(crate) fn take_bottom(self, size: i32, gap: i32) -> (Self, Self) {
        let size = size.min(self.h);
        (
            Self::new(self.x, self.bottom() - size, self.w, size),
            Self::new(self.x, self.y, self.w, (self.h - size - gap).max(0)),
        )
    }
    /// Splits into `n` equal columns separated by `gap`.
    pub(crate) fn columns(self, n: i32, gap: i32) -> Vec<Self> {
        let n = n.max(1);
        let width = (self.w - gap * (n - 1)) / n;
        (0..n)
            .map(|i| {
                let x = self.x + i * (width + gap);
                let w = if i == n - 1 { self.right() - x } else { width };
                Self::new(x, self.y, w, self.h)
            })
            .collect()
    }
    pub(crate) fn centered(self, w: i32, h: i32) -> Self {
        Self::new(self.x + (self.w - w) / 2, self.y + (self.h - h) / 2, w, h)
    }
    fn to_win(self) -> RECT {
        RECT {
            left: self.x,
            top: self.y,
            right: self.right(),
            bottom: self.bottom(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Font {
    Body,
    BodyStrong,
    Small,
    SmallStrong,
    Title,
    Stat,
    Icon,
    IconLarge,
}

/// All fonts, created for one DPI.
#[derive(Default)]
pub(crate) struct Fonts {
    body: OwnedGdiObject<HFONT>,
    body_strong: OwnedGdiObject<HFONT>,
    small: OwnedGdiObject<HFONT>,
    small_strong: OwnedGdiObject<HFONT>,
    title: OwnedGdiObject<HFONT>,
    stat: OwnedGdiObject<HFONT>,
    icon: OwnedGdiObject<HFONT>,
    icon_large: OwnedGdiObject<HFONT>,
}

fn create_font(face: PCWSTR, px: i32, weight: i32) -> OwnedGdiObject<HFONT> {
    OwnedGdiObject::new(unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32,
            face,
        )
    })
}

/// The icon font: Segoe Fluent Icons (Windows 11), else Segoe MDL2 Assets (Windows 10).
fn icon_face(dc: HDC) -> PCWSTR {
    let probe = create_font(w!("Segoe Fluent Icons"), 16, FW_NORMAL.0 as i32);
    let mut name = [0u16; 64];
    let len = unsafe {
        let old = SelectObject(dc, HGDIOBJ(probe.get().0));
        let len = GetTextFaceW(dc, Some(&mut name));
        SelectObject(dc, old);
        len
    };
    let found =
        String::from_utf16_lossy(&name[..usize::try_from(len).unwrap_or(0).saturating_sub(1)]);
    if found.eq_ignore_ascii_case("Segoe Fluent Icons") {
        w!("Segoe Fluent Icons")
    } else {
        w!("Segoe MDL2 Assets")
    }
}

impl Fonts {
    pub(crate) fn new(dc: HDC, scale: f32) -> Self {
        let px = |logical: f32| (logical * scale).round() as i32;
        let ui = w!("Segoe UI");
        let normal = FW_NORMAL.0 as i32;
        let semibold = FW_SEMIBOLD.0 as i32;
        let icons = icon_face(dc);
        Self {
            body: create_font(ui, px(14.0), normal),
            body_strong: create_font(ui, px(14.0), semibold),
            small: create_font(ui, px(12.0), normal),
            small_strong: create_font(ui, px(11.5), semibold),
            title: create_font(ui, px(19.0), semibold),
            stat: create_font(ui, px(19.0), semibold),
            icon: create_font(icons, px(15.0), normal),
            icon_large: create_font(icons, px(19.0), normal),
        }
    }

    pub(crate) fn get(&self, font: Font) -> HFONT {
        match font {
            Font::Body => self.body.get(),
            Font::BodyStrong => self.body_strong.get(),
            Font::Small => self.small.get(),
            Font::SmallStrong => self.small_strong.get(),
            Font::Title => self.title.get(),
            Font::Stat => self.stat.get(),
            Font::Icon => self.icon.get(),
            Font::IconLarge => self.icon_large.get(),
        }
    }
}

/// Paints into an off-screen bitmap, then copies it to the window in one go.
pub(crate) struct Canvas<'a> {
    target: HDC,
    dc: HDC,
    bitmap: OwnedGdiObject<HBITMAP>,
    old_bitmap: HGDIOBJ,
    graphics: *mut GpGraphics,
    width: i32,
    height: i32,
    pub(crate) fonts: &'a Fonts,
    pub(crate) scale: f32,
}

impl<'a> Canvas<'a> {
    pub(crate) fn new(target: HDC, width: i32, height: i32, fonts: &'a Fonts, scale: f32) -> Self {
        unsafe {
            let dc = CreateCompatibleDC(Some(target));
            let bitmap =
                OwnedGdiObject::new(CreateCompatibleBitmap(target, width.max(1), height.max(1)));
            let old_bitmap = SelectObject(dc, HGDIOBJ(bitmap.get().0));
            SetBkMode(dc, TRANSPARENT);
            let mut graphics = std::ptr::null_mut();
            let _ = GdipCreateFromHDC(dc, &mut graphics);
            if !graphics.is_null() {
                let _ = GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
                let _ = GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
            }
            Self {
                target,
                dc,
                bitmap,
                old_bitmap,
                graphics,
                width,
                height,
                fonts,
                scale,
            }
        }
    }

    fn flush(&self) {
        if !self.graphics.is_null() {
            unsafe {
                let _ = GdipFlush(self.graphics, FlushIntentionFlush);
            }
        }
    }

    pub(crate) fn fill(&self, rect: Rect, color: u32) {
        self.round_rect(rect, 0, Some(color), None);
    }

    /// Rounded rectangle with optional fill and 1-pixel border.
    pub(crate) fn round_rect(
        &self,
        rect: Rect,
        radius: i32,
        fill: Option<u32>,
        border: Option<u32>,
    ) {
        if self.graphics.is_null() || rect.w <= 0 || rect.h <= 0 {
            return;
        }
        unsafe {
            let mut path: *mut GpPath = std::ptr::null_mut();
            let _ = GdipCreatePath(FillModeAlternate, &mut path);
            if path.is_null() {
                return;
            }
            // Borders sit on pixel centers so 1 px lines stay sharp.
            let inset = if border.is_some() { 0.5 } else { 0.0 };
            let (x, y) = (rect.x as f32 + inset, rect.y as f32 + inset);
            let (w, h) = (rect.w as f32 - 2.0 * inset, rect.h as f32 - 2.0 * inset);
            let d = (2 * radius).min(rect.w).min(rect.h) as f32;
            if d < 1.0 {
                let _ = windows::Win32::Graphics::GdiPlus::GdipAddPathRectangle(path, x, y, w, h);
            } else {
                let _ = GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
                let _ = GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
                let _ = GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
                let _ = GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
                let _ = GdipClosePathFigure(path);
            }
            if let Some(color) = fill {
                let mut brush = std::ptr::null_mut();
                let _ = GdipCreateSolidFill(argb(color, 255), &mut brush);
                if !brush.is_null() {
                    let _ = GdipFillPath(self.graphics, brush.cast::<GpBrush>(), path);
                    let _ = GdipDeleteBrush(brush.cast::<GpBrush>());
                }
            }
            if let Some(color) = border {
                let mut pen: *mut GpPen = std::ptr::null_mut();
                let _ = GdipCreatePen1(
                    argb(color, 255),
                    1.0_f32.max(self.scale.floor()),
                    UnitPixel,
                    &mut pen,
                );
                if !pen.is_null() {
                    let _ = GdipDrawPath(self.graphics, pen, path);
                    let _ = GdipDeletePen(pen);
                }
            }
            let _ = GdipDeletePath(path);
        }
    }

    pub(crate) fn circle(&self, rect: Rect, color: u32) {
        if self.graphics.is_null() {
            return;
        }
        unsafe {
            let mut brush = std::ptr::null_mut();
            let _ = GdipCreateSolidFill(argb(color, 255), &mut brush);
            if !brush.is_null() {
                let _ = GdipFillEllipse(
                    self.graphics,
                    brush.cast::<GpBrush>(),
                    rect.x as f32,
                    rect.y as f32,
                    rect.w as f32,
                    rect.h as f32,
                );
                let _ = GdipDeleteBrush(brush.cast::<GpBrush>());
            }
        }
    }

    pub(crate) fn text(&self, rect: Rect, text: &str, font: Font, color: u32, align: Align) {
        self.draw_text(rect, text, font, color, align, false);
    }

    /// Multi-line text, wrapped to the rectangle's width.
    pub(crate) fn paragraph(&self, rect: Rect, text: &str, font: Font, color: u32) {
        self.draw_text(rect, text, font, color, Align::Left, true);
    }

    fn draw_text(&self, rect: Rect, text: &str, font: Font, color: u32, align: Align, wrap: bool) {
        if text.is_empty() {
            return;
        }
        self.flush();
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let mut win = rect.to_win();
        let align_flag = match align {
            Align::Left => DT_LEFT,
            Align::Center => DT_CENTER,
            Align::Right => DT_RIGHT,
        };
        let flags = if wrap {
            DT_WORDBREAK | DT_NOPREFIX | align_flag
        } else {
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX | align_flag
        };
        unsafe {
            let old = SelectObject(self.dc, HGDIOBJ(self.fonts.get(font).0));
            SetTextColor(self.dc, COLORREF(color));
            DrawTextW(self.dc, &mut wide, &mut win, flags);
            SelectObject(self.dc, old);
        }
    }

    pub(crate) fn icon(&self, rect: Rect, glyph: char, large: bool, color: u32) {
        let mut buf = [0u8; 4];
        let text: &str = glyph.encode_utf8(&mut buf);
        self.text(
            rect,
            text,
            if large { Font::IconLarge } else { Font::Icon },
            color,
            Align::Center,
        );
    }

    pub(crate) fn measure(&self, text: &str, font: Font) -> i32 {
        measure(self.dc, self.fonts, text, font)
    }

    /// Restricts painting to `rect` until [`Self::unclip`].
    pub(crate) fn clip(&self, rect: Rect) {
        self.flush();
        unsafe {
            SaveDC(self.dc);
            IntersectClipRect(self.dc, rect.x, rect.y, rect.right(), rect.bottom());
            if !self.graphics.is_null() {
                let _ = GdipSetClipRectI(
                    self.graphics,
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    CombineModeReplace,
                );
            }
        }
    }

    pub(crate) fn unclip(&self) {
        self.flush();
        unsafe {
            let _ = RestoreDC(self.dc, -1);
            if !self.graphics.is_null() {
                let _ = GdipResetClip(self.graphics);
            }
        }
    }

    /// Copies a bitmap (e.g. a thumbnail) onto the canvas.
    pub(crate) fn bitmap(&self, bitmap: HBITMAP, rect: Rect) {
        self.flush();
        unsafe {
            let source = CreateCompatibleDC(Some(self.dc));
            let old = SelectObject(source, HGDIOBJ(bitmap.0));
            let _ = BitBlt(
                self.dc,
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                Some(source),
                0,
                0,
                SRCCOPY,
            );
            SelectObject(source, old);
            let _ = DeleteDC(source);
        }
    }

    /// Draws an icon (e.g. the app icon) scaled to `rect`.
    pub(crate) fn draw_icon(
        &self,
        icon: windows::Win32::UI::WindowsAndMessaging::HICON,
        rect: Rect,
    ) {
        use windows::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx};
        if icon.0.is_null() {
            return;
        }
        self.flush();
        unsafe {
            let _ = DrawIconEx(
                self.dc, rect.x, rect.y, icon, rect.w, rect.h, 0, None, DI_NORMAL,
            );
        }
    }

    /// Copies the finished frame to the window.
    pub(crate) fn present(self) {
        self.flush();
        unsafe {
            let _ = BitBlt(
                self.target,
                0,
                0,
                self.width,
                self.height,
                Some(self.dc),
                0,
                0,
                SRCCOPY,
            );
        }
    }
}

impl Drop for Canvas<'_> {
    fn drop(&mut self) {
        unsafe {
            if !self.graphics.is_null() {
                let _ = GdipDeleteGraphics(self.graphics);
            }
            SelectObject(self.dc, self.old_bitmap);
            let _ = DeleteDC(self.dc);
        }
        let _ = &self.bitmap;
    }
}

/// Width of `text` in device pixels.
pub(crate) fn measure(dc: HDC, fonts: &Fonts, text: &str, font: Font) -> i32 {
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut size = SIZE::default();
    unsafe {
        let old = SelectObject(dc, HGDIOBJ(fonts.get(font).0));
        let _ = GetTextExtentPoint32W(dc, &wide, &mut size);
        SelectObject(dc, old);
    }
    size.cx
}
