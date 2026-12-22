//! Click-through drawings above everything else: frames around search results, and a small
//! pill showing what is running. Both are invisible to screen capture, so they never end
//! up in what a flow is looking at.

use super::wide;
use crate::run::Rect;
use std::{
    sync::{
        Mutex, Once, PoisonError,
        atomic::{AtomicIsize, Ordering},
    },
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForSystem, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

const KEY: COLORREF = COLORREF(0x00FF_00FF);
const BACK: COLORREF = COLORREF(0x0023_1F1E);
const WM_HUD: u32 = WM_APP + 1;

#[derive(Default)]
struct State {
    frames: Vec<Rect>,
    color: u32,
    hud: Option<(String, u32)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    frames: Vec::new(),
    color: 0,
    hud: None,
});
static HUD: AtomicIsize = AtomicIsize::new(0);

fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    f(&mut STATE.lock().unwrap_or_else(PoisonError::into_inner))
}

pub fn scaled(px: i32) -> i32 {
    px * unsafe { GetDpiForSystem() }.max(96) as i32 / 96
}

/// `0xRRGGBB` to GDI's order.
fn color_ref(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xFF) << 16 | rgb & 0xFF00 | rgb >> 16 & 0xFF)
}

unsafe fn create(class: PCWSTR, proc: WNDPROC, rect: Rect) -> Option<HWND> {
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: proc,
            hInstance: module.into(),
            lpszClassName: class,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            w!(""),
            WS_POPUP,
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            None,
            None,
            Some(module.into()),
            None,
        )
        .ok()?;
        let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        Some(hwnd)
    }
}

/// Draws frames around these places for a moment. Returns immediately.
pub fn highlight(rects: Vec<Rect>, rgb: u32) {
    if rects.is_empty() {
        return;
    }
    std::thread::spawn(move || unsafe {
        let pad = scaled(5);
        let left = rects.iter().map(|r| r.x).min().unwrap_or(0) - pad;
        let top = rects.iter().map(|r| r.y).min().unwrap_or(0) - pad;
        let right = rects.iter().map(|r| r.x + r.w).max().unwrap_or(0) + pad;
        let bottom = rects.iter().map(|r| r.y + r.h).max().unwrap_or(0) + pad;
        state(|s| {
            s.color = rgb;
            s.frames = rects
                .iter()
                .map(|r| Rect::new(r.x - left, r.y - top, r.w, r.h))
                .collect();
        });
        let area = Rect::new(left, top, right - left, bottom - top);
        let Some(hwnd) = create(w!("RustyClicker2.Frames"), Some(frames_proc), area) else {
            return;
        };
        let _ = SetLayeredWindowAttributes(hwnd, KEY, 0, LWA_COLORKEY);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), 1, 1600, None);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    });
}

unsafe extern "system" fn frames_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut paint);
                let mut all = RECT::default();
                let _ = GetClientRect(hwnd, &mut all);
                let clear = CreateSolidBrush(KEY);
                FillRect(dc, &all, clear);
                let _ = DeleteObject(clear.into());
                let (frames, color) = state(|s| (s.frames.clone(), s.color));
                let brush = CreateSolidBrush(color_ref(color));
                let thick = scaled(3);
                for r in frames {
                    for i in 0..thick {
                        let edge = RECT {
                            left: r.x - 1 - i,
                            top: r.y - 1 - i,
                            right: r.x + r.w + 1 + i,
                            bottom: r.y + r.h + 1 + i,
                        };
                        FrameRect(dc, &edge, brush);
                    }
                }
                let _ = DeleteObject(brush.into());
                let _ = EndPaint(hwnd, &paint);
                LRESULT(0)
            }
            WM_TIMER => {
                let _ = DestroyWindow(hwnd);
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wp, lp),
        }
    }
}

/// Shows (or hides) the pill at the top of the main monitor. `rgb` colors its dot.
pub fn set_hud(text: Option<(String, u32)>) {
    static START: Once = Once::new();
    let changed = state(|s| {
        let changed = s.hud != text;
        s.hud = text.clone();
        changed
    });
    if !changed {
        return;
    }
    if text.is_some() {
        START.call_once(|| {
            std::thread::spawn(|| unsafe {
                let Some(hwnd) = create(w!("RustyClicker2.Hud"), Some(hud_proc), Rect::default())
                else {
                    return;
                };
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 238, LWA_ALPHA);
                let round = DWMWCP_ROUND;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    (&raw const round).cast(),
                    4,
                );
                HUD.store(hwnd.0 as isize, Ordering::Release);
                let _ = PostMessageW(Some(hwnd), WM_HUD, WPARAM(0), LPARAM(0));
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() {
                    DispatchMessageW(&message);
                }
            });
        });
    }
    let hwnd = HUD.load(Ordering::Acquire);
    if hwnd != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), WM_HUD, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn ui_font(points: i32, weight: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -scaled(points * 96 / 72),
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
            0,
            w!("Segoe UI"),
        )
    }
}

unsafe extern "system" fn hud_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match message {
            WM_HUD => {
                let Some((text, _)) = state(|s| s.hud.clone()) else {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    return LRESULT(0);
                };
                let dc = GetDC(Some(hwnd));
                let font = ui_font(10, 600);
                let old = SelectObject(dc, font.into());
                let units = wide(&text);
                let mut size = windows::Win32::Foundation::SIZE::default();
                let _ = GetTextExtentPoint32W(dc, &units[..units.len() - 1], &mut size);
                SelectObject(dc, old);
                let _ = DeleteObject(font.into());
                ReleaseDC(Some(hwnd), dc);
                let (w, h) = (size.cx + scaled(46), scaled(32));
                let x = (GetSystemMetrics(SM_CXSCREEN) - w) / 2;
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    x,
                    scaled(10),
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
                let _ = InvalidateRect(Some(hwnd), None, false);
                LRESULT(0)
            }
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut paint);
                let mut all = RECT::default();
                let _ = GetClientRect(hwnd, &mut all);
                let back = CreateSolidBrush(BACK);
                FillRect(dc, &all, back);
                let _ = DeleteObject(back.into());
                if let Some((text, rgb)) = state(|s| s.hud.clone()) {
                    let dot = CreateSolidBrush(color_ref(rgb));
                    let old_brush = SelectObject(dc, dot.into());
                    let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
                    let (r, mid) = (scaled(5), all.bottom / 2);
                    let left = scaled(14);
                    let _ = Ellipse(dc, left, mid - r, left + 2 * r + 1, mid + r + 1);
                    SelectObject(dc, old_pen);
                    SelectObject(dc, old_brush);
                    let _ = DeleteObject(dot.into());
                    let font = ui_font(10, 600);
                    let old = SelectObject(dc, font.into());
                    SetBkMode(dc, TRANSPARENT);
                    SetTextColor(dc, COLORREF(0x00F2_F0EF));
                    let mut units = wide(&text);
                    units.pop();
                    let mut area = RECT {
                        left: scaled(32),
                        ..all
                    };
                    DrawTextW(
                        dc,
                        &mut units,
                        &mut area,
                        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
                    );
                    SelectObject(dc, old);
                    let _ = DeleteObject(font.into());
                }
                let _ = EndPaint(hwnd, &paint);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wp, lp),
        }
    }
}

/// Lets the overlay thread finish drawing (tests).
pub fn settle() {
    std::thread::sleep(Duration::from_millis(120));
}
