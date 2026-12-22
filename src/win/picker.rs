//! Freezes the screen and lets the user mark a part of it or a point, with a magnifier.

use super::{
    overlay::{scaled, ui_font},
    wide,
};
use crate::{
    capture::desktop::{Frame, grab},
    flow::color_text,
    run::Rect,
};
use std::cell::RefCell;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Region,
    Point,
}

pub enum Picked {
    Region { rect: Rect, image: image::RgbaImage },
    Point { x: i32, y: i32, rgb: [u8; 3] },
}

struct Picker {
    mode: Mode,
    frame: Frame,
    bright: Canvas,
    dim: Canvas,
    back: Canvas,
    mouse: (i32, i32),
    /// Where dragging began, in window pixels.
    from: Option<(i32, i32)>,
    done: Option<Rect>,
    hint: &'static str,
}

thread_local!(static PICKER: RefCell<Option<Picker>> = const { RefCell::new(None) });

/// A bitmap that can be drawn on.
struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}

impl Canvas {
    fn new(w: i32, h: i32, fill: Option<&[u8]>) -> Option<Self> {
        unsafe {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            if let Some(fill) = fill {
                assert_eq!(fill.len(), (w * h * 4) as usize);
                // SAFETY: the bitmap was created with exactly this many bytes.
                std::ptr::copy_nonoverlapping(fill.as_ptr(), bits.cast::<u8>(), fill.len());
            }
            let dc = CreateCompatibleDC(None);
            let old = SelectObject(dc, bitmap.into());
            Some(Self { dc, bitmap, old })
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Blocks until the user picked something; `None` if they cancelled. Runs its own window
/// and message loop, so call it on a thread of its own.
pub fn pick(mode: Mode) -> Option<Picked> {
    let frame = grab(None).ok()?;
    let (w, h) = (frame.w as i32, frame.h as i32);
    let dimmed: Vec<u8> = match mode {
        Mode::Region => frame
            .bgra
            .iter()
            .map(|&b| (u32::from(b) * 115 / 256) as u8)
            .collect(),
        Mode::Point => frame.bgra.clone(),
    };
    let picker = Picker {
        mode,
        bright: Canvas::new(w, h, Some(&frame.bgra))?,
        dim: Canvas::new(w, h, Some(&dimmed))?,
        back: Canvas::new(w, h, None)?,
        frame,
        mouse: (0, 0),
        from: None,
        done: None,
        hint: match mode {
            Mode::Region => "Drag around the part you want.   Esc cancels.",
            Mode::Point => "Click the point you want.   Esc cancels.",
        },
    };
    let (x, y) = (picker.frame.x, picker.frame.y);
    PICKER.with(|p| *p.borrow_mut() = Some(picker));
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: module.into(),
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            lpszClassName: w!("RustyClicker2.Picker"),
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("RustyClicker2.Picker"),
            w!("RustyClicker picker"),
            WS_POPUP,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(module.into()),
            None,
        )
        .ok()?;
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        with(|p| p.mouse = (at.x - x, at.y - y));
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
    let picker = PICKER.with(|p| p.borrow_mut().take())?;
    let r = picker.done?;
    let (x, y) = (picker.frame.x + r.x, picker.frame.y + r.y);
    Some(match mode {
        Mode::Point => Picked::Point {
            x,
            y,
            rgb: picker.frame.rgb(x, y)?,
        },
        Mode::Region => Picked::Region {
            rect: Rect::new(x, y, r.w, r.h),
            image: picker.frame.crop(x, y, r.w, r.h),
        },
    })
}

fn with<R>(f: impl FnOnce(&mut Picker) -> R) -> Option<R> {
    PICKER.with(|p| p.borrow_mut().as_mut().map(f))
}

fn between(a: (i32, i32), b: (i32, i32)) -> Rect {
    Rect::new(
        a.0.min(b.0),
        a.1.min(b.1),
        (a.0 - b.0).abs() + 1,
        (a.1 - b.1).abs() + 1,
    )
}

fn paint(p: &mut Picker) {
    let (w, h) = (p.frame.w as i32, p.frame.h as i32);
    let dc = p.back.dc;
    let (mx, my) = p.mouse;
    unsafe {
        let _ = BitBlt(dc, 0, 0, w, h, Some(p.dim.dc), 0, 0, SRCCOPY);
        let accent = CreateSolidBrush(COLORREF(0x003C_72EE));
        let white = CreateSolidBrush(COLORREF(0x00FF_FFFF));
        let mut size = String::new();
        if let Some(from) = p.from {
            let r = between(from, p.mouse);
            let _ = BitBlt(dc, r.x, r.y, r.w, r.h, Some(p.bright.dc), r.x, r.y, SRCCOPY);
            for i in 1..=scaled(2) {
                let edge = RECT {
                    left: r.x - i,
                    top: r.y - i,
                    right: r.x + r.w + i,
                    bottom: r.y + r.h + i,
                };
                FrameRect(dc, &edge, accent);
            }
            size = format!("{} × {}", r.w, r.h);
        }

        // Magnifier: 17 pixels around the mouse, 8 times as large.
        let (cells, zoom) = (17, scaled(8));
        let side = cells * zoom;
        let gap = scaled(24);
        let bar = scaled(26);
        let lx = if mx + gap + side + 4 > w {
            mx - gap - side
        } else {
            mx + gap
        };
        let ly = if my + gap + side + bar + 4 > h {
            my - gap - side - bar
        } else {
            my + gap
        };
        SetStretchBltMode(dc, COLORONCOLOR);
        let half = cells / 2;
        let black = CreateSolidBrush(COLORREF(0x0023_1F1E));
        let shade = RECT {
            left: lx - 2,
            top: ly - 2,
            right: lx + side + 2,
            bottom: ly + side + bar + 2,
        };
        FillRect(dc, &shade, black);
        let _ = StretchBlt(
            dc,
            lx,
            ly,
            side,
            side,
            Some(p.bright.dc),
            mx - half,
            my - half,
            cells,
            cells,
            SRCCOPY,
        );
        let cell = RECT {
            left: lx + half * zoom - 1,
            top: ly + half * zoom - 1,
            right: lx + (half + 1) * zoom + 1,
            bottom: ly + (half + 1) * zoom + 1,
        };
        FrameRect(dc, &cell, white);
        FrameRect(
            dc,
            &RECT {
                left: cell.left - 1,
                top: cell.top - 1,
                right: cell.right + 1,
                bottom: cell.bottom + 1,
            },
            black,
        );

        let font = ui_font(9, 600);
        let old = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        let (sx, sy) = (p.frame.x + mx, p.frame.y + my);
        let label = if size.is_empty() {
            let color = p.frame.rgb(sx, sy).map(color_text).unwrap_or_default();
            format!("{sx}, {sy}   {color}")
        } else {
            size
        };
        let text = |text: &str, mut area: RECT| {
            let mut units = wide(text);
            units.pop();
            DrawTextW(
                dc,
                &mut units,
                &mut area,
                DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX,
            );
        };
        text(
            &label,
            RECT {
                left: lx,
                top: ly + side,
                right: lx + side,
                bottom: ly + side + bar,
            },
        );

        // The hint sits on the main monitor (at 0, 0) and leaves while dragging.
        if p.from.is_none() {
            let (hw, hh) = (scaled(360), scaled(38));
            let hx = (GetSystemMetrics(SM_CXSCREEN) - hw) / 2 - p.frame.x;
            let hy = scaled(28) - p.frame.y;
            let area = RECT {
                left: hx,
                top: hy,
                right: hx + hw,
                bottom: hy + hh,
            };
            FillRect(dc, &area, black);
            text(p.hint, area);
        }
        SelectObject(dc, old);
        for object in [font.into(), accent.into(), white.into(), black.into()] {
            let object: HGDIOBJ = object;
            let _ = DeleteObject(object);
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let at = || (i32::from(lp.0 as i16), i32::from((lp.0 >> 16) as i16));
    unsafe {
        match message {
            WM_PAINT => {
                let mut info = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut info);
                with(|p| {
                    paint(p);
                    let (w, h) = (p.frame.w as i32, p.frame.h as i32);
                    let _ = BitBlt(dc, 0, 0, w, h, Some(p.back.dc), 0, 0, SRCCOPY);
                });
                let _ = EndPaint(hwnd, &info);
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEMOVE => {
                with(|p| {
                    let (w, h) = (p.frame.w as i32, p.frame.h as i32);
                    let (x, y) = at();
                    p.mouse = (x.clamp(0, w - 1), y.clamp(0, h - 1));
                });
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                let finished = with(|p| {
                    p.mouse = at();
                    if p.mode == Mode::Point {
                        p.done = Some(between(p.mouse, p.mouse));
                        return true;
                    }
                    p.from = Some(p.mouse);
                    false
                });
                if finished == Some(true) {
                    let _ = DestroyWindow(hwnd);
                }
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                let finished = with(|p| {
                    let Some(from) = p.from.take() else {
                        return false;
                    };
                    let r = between(from, p.mouse);
                    // A click without dragging is a slip, not a selection.
                    if r.w < 4 || r.h < 4 {
                        return false;
                    }
                    p.done = Some(r);
                    true
                });
                if finished == Some(true) {
                    let _ = DestroyWindow(hwnd);
                } else {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            WM_KEYDOWN if wp.0 == 0x1B => {
                let _ = DestroyWindow(hwnd);
            }
            WM_RBUTTONUP | WM_CLOSE => {
                let _ = DestroyWindow(hwnd);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(hwnd, message, wp, lp),
        }
    }
    LRESULT(0)
}
