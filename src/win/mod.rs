//! Everything that talks to Windows directly.

pub mod clipboard;
pub mod elevation;
pub mod files;
pub mod host;
pub mod http;
pub mod overlay;
pub mod picker;
pub mod recorder;
pub mod service;

use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute},
    },
    core::BOOL,
};

/// The app's main window.
static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Finds the app's window; call on the thread that created it.
pub fn find_main_window() {
    use windows::Win32::{
        Foundation::LPARAM,
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::{
            EnumThreadWindows, GWL_STYLE, GetWindowLongPtrW, GetWindowTextLengthW, WS_THICKFRAME,
        },
    };
    unsafe extern "system" fn check(hwnd: HWND, found: LPARAM) -> BOOL {
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            if GetWindowTextLengthW(hwnd) > 0 && style & WS_THICKFRAME.0 != 0 {
                *(found.0 as *mut isize) = hwnd.0 as isize;
                return BOOL(0);
            }
        }
        BOOL(1)
    }
    let mut found = 0isize;
    unsafe {
        let _ = EnumThreadWindows(
            GetCurrentThreadId(),
            Some(check),
            LPARAM((&raw mut found) as isize),
        );
    }
    set_main_window(found);
}

/// How long the last mouse or key event for our window waited in line, in milliseconds.
static INPUT_LAG: AtomicU32 = AtomicU32::new(0);

/// Automating our own window: gives it time to keep up. Otherwise the clicks pile up, and a
/// real click on "Stop" would have to wait behind all of them.
pub fn let_window_catch_up(target: HWND) {
    if target.is_invalid() || target != main_window().unwrap_or_default() {
        return;
    }
    let started = std::time::Instant::now();
    while INPUT_LAG.load(Ordering::Relaxed) > 40
        && started.elapsed() < std::time::Duration::from_millis(60)
    {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Keeps the window drawing while messages pour in.
///
/// Windows hands out `WM_PAINT` only when no other message is waiting. A clicker working on
/// our own window at 1 ms sends about 2000 a second, so the picture would stand still.
#[derive(Default)]
pub struct PaintOnTime {
    waiting_since: Option<std::time::Instant>,
}

impl PaintOnTime {
    const PATIENCE: std::time::Duration = std::time::Duration::from_millis(33);

    /// Call this on the window's thread before each message is handled.
    pub fn before_message(&mut self, message: &windows::Win32::UI::WindowsAndMessaging::MSG) {
        use windows::Win32::{
            Graphics::Gdi::{RDW_INTERNALPAINT, RDW_UPDATENOW, RedrawWindow},
            System::SystemInformation::GetTickCount,
            UI::WindowsAndMessaging::{
                GetQueueStatus, QS_PAINT, WM_KEYFIRST, WM_KEYLAST, WM_MOUSEFIRST, WM_MOUSELAST,
            },
        };
        if (WM_KEYFIRST..=WM_KEYLAST).contains(&message.message)
            || (WM_MOUSEFIRST..=WM_MOUSELAST).contains(&message.message)
        {
            let lag = unsafe { GetTickCount() }.wrapping_sub(message.time);
            // "In the future" can only be rounding.
            INPUT_LAG.store(
                if lag > i32::MAX as u32 { 0 } else { lag },
                Ordering::Relaxed,
            );
        }
        // The upper half says what is in the queue right now.
        if unsafe { GetQueueStatus(QS_PAINT) } >> 16 & QS_PAINT.0 == 0 {
            self.waiting_since = None;
            return;
        }
        let since = *self
            .waiting_since
            .get_or_insert_with(std::time::Instant::now);
        if since.elapsed() >= Self::PATIENCE {
            self.waiting_since = None;
            unsafe {
                let _ = RedrawWindow(main_window(), None, None, RDW_INTERNALPAINT | RDW_UPDATENOW);
            }
        }
    }
}

/// Real pixels everywhere, also for windows made before the main one.
pub fn be_dpi_aware() {
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// This size, or less if the main screen has no room for it. In scaled units.
pub fn good_window_size(width: f32, height: f32) -> [f32; 2] {
    use windows::Win32::{
        Foundation::RECT,
        UI::{
            HiDpi::GetDpiForSystem,
            WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW},
        },
    };
    let mut area = RECT::default();
    let scale = unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut area).cast()),
            Default::default(),
        );
        GetDpiForSystem() as f32 / 96.0
    };
    if area.right == 0 {
        return [width, height];
    }
    // The window is centered on the whole screen, so leave the taskbar's height twice.
    let room = |length: i32| length as f32 / scale;
    [
        width.min(room(area.right - area.left) - 40.0),
        height.min(room(area.bottom - area.top) - 140.0),
    ]
}

pub fn message_box(text: &str) {
    use windows::{
        Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
        core::{PCWSTR, w},
    };
    let text = wide(text);
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            w!("RustyClicker"),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub fn set_main_window(hwnd: isize) {
    MAIN_WINDOW.store(hwnd, Ordering::Release);
}

pub fn main_window() -> Option<HWND> {
    let hwnd = MAIN_WINDOW.load(Ordering::Acquire);
    (hwnd != 0).then_some(HWND(hwnd as *mut _))
}

pub fn main_window_visible() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
    main_window().is_some_and(|w| unsafe { IsWindowVisible(w).as_bool() && !IsIconic(w).as_bool() })
}

pub fn minimize_main_window() {
    use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWMINNOACTIVE, ShowWindowAsync};
    if let Some(window) = main_window() {
        unsafe {
            let _ = ShowWindowAsync(window, SW_SHOWMINNOACTIVE);
        }
    }
}

pub fn hide_main_window() {
    use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
    if let Some(window) = main_window() {
        unsafe {
            let _ = ShowWindow(window, SW_HIDE);
        }
    }
}

/// Codes of all keys (and extra mouse buttons) that are down right now. Left and right
/// variants of a modifier are reported as the plain modifier.
pub fn keys_down() -> Vec<u16> {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    (4..255u16)
        .filter(|vk| !(0xA0..=0xA5).contains(vk) && *vk != 0x07)
        .filter(|vk| unsafe { GetAsyncKeyState(i32::from(*vk)) } < 0)
        .collect()
}

/// Colors the title bar like the rest of the window.
pub fn paint_title_bar(dark: bool, [r, g, b]: [u8; 3]) {
    use windows::Win32::Graphics::Dwm::{DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE};
    if let Some(window) = main_window() {
        let dark = BOOL::from(dark);
        let color = u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16;
        unsafe {
            let _ = DwmSetWindowAttribute(
                window,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                4,
            );
            let _ =
                DwmSetWindowAttribute(window, DWMWA_CAPTION_COLOR, (&raw const color).cast(), 4);
        }
    }
}

/// Brings the window back from the tray or the taskbar.
pub fn show_main_window(to_front: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsWindowVisible, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, SetForegroundWindow,
        ShowWindowAsync,
    };
    if let Some(window) = main_window() {
        unsafe {
            if !to_front {
                let _ = ShowWindowAsync(window, SW_SHOWNOACTIVATE);
                return;
            }
            if !IsWindowVisible(window).as_bool() {
                let _ = ShowWindowAsync(window, SW_SHOW);
            }
            if IsIconic(window).as_bool() {
                let _ = ShowWindowAsync(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
        }
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Makes the main window invisible without closing or hiding it.
pub fn cloak_main_window(on: bool) {
    if let Some(hwnd) = main_window() {
        set_cloak(hwnd, on);
    }
}

/// Makes the main window invisible (instantly, without animation) while it is in the way
/// of a screenshot or a test, and brings it back when dropped.
pub struct Cloak(Option<HWND>);

impl Cloak {
    pub fn new() -> Self {
        let hwnd = main_window();
        if let Some(hwnd) = hwnd {
            set_cloak(hwnd, true);
            // One or two screen refreshes until the desktop is redrawn without it.
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
        Self(hwnd)
    }
}

impl Default for Cloak {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Cloak {
    fn drop(&mut self) {
        if let Some(hwnd) = self.0 {
            set_cloak(hwnd, false);
        }
    }
}

fn set_cloak(hwnd: HWND, on: bool) {
    let on = BOOL::from(on);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            (&raw const on).cast(),
            size_of::<BOOL>() as u32,
        );
    }
}
