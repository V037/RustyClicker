//! The native Win32 user interface.
//!
//! Almost everything is painted by the app itself (see `views`): the sidebar, cards,
//! buttons, switches and statistics. Only text fields and the Logic tree are real
//! Windows controls; the views place them inside the painted frames.

pub(crate) mod controls;
pub(crate) mod dialogs;
pub(crate) mod elevation;
pub(crate) mod gdi;
pub(crate) mod logic_gui;
pub(crate) mod paint;
pub(crate) mod preferences;
pub(crate) mod state;
pub(crate) mod theme;
pub(crate) mod ui;
pub(crate) mod views;
pub(crate) mod wndproc;

pub(crate) use state::AppState;

use windows::{
    Win32::{
        Foundation::HINSTANCE,
        Graphics::Gdi::UpdateWindow,
        System::LibraryLoader::GetModuleHandleW,
        UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem,
            SetProcessDpiAwarenessContext,
        },
        UI::WindowsAndMessaging::{
            CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW, DispatchMessageW, GetMessageW,
            IDC_ARROW, LoadCursorW, LoadIconW, MB_ICONERROR, MB_OK, MSG, MessageBoxW,
            RegisterClassW, SW_SHOW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WNDCLASSW,
            WS_CLIPCHILDREN, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
        },
    },
    core::{PCWSTR, w},
};

pub(crate) const WINDOW_CLASS: PCWSTR = w!("RustImageClickerWindow");
pub(crate) const WINDOW_TITLE: PCWSTR = w!("RustyClicker");
pub(crate) const DEFAULT_WINDOW_WIDTH: i32 = 720;
pub(crate) const DEFAULT_WINDOW_HEIGHT: i32 = 500;
pub(crate) const MIN_WINDOW_WIDTH: i32 = 640;
pub(crate) const MIN_WINDOW_HEIGHT: i32 = 480;
pub(crate) use crate::config::MAX_IMAGE_COUNT;

pub(crate) const TIMER_ID: usize = 1;
pub(crate) const PICK_LOCATION_TIMER_ID: usize = 2;
/// Posted by a run's thread when its job ends (see `engine::spawn`).
pub(crate) const WM_RUN_FINISHED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;

// Native child controls (text fields and the Logic tree).
pub(crate) const ID_HOURS: usize = 100;
pub(crate) const ID_MINS: usize = 101;
pub(crate) const ID_SECS: usize = 102;
pub(crate) const ID_MILLIS: usize = 103;
pub(crate) const ID_RANDOM_MS: usize = 104;
pub(crate) const ID_REPEAT_COUNT: usize = 105;
pub(crate) const ID_PICK_X: usize = 106;
pub(crate) const ID_PICK_Y: usize = 107;
pub(crate) const ID_IMAGE_DELAY: usize = 110;
pub(crate) const ID_HOTKEY_START_INPUT: usize = 120;
pub(crate) const ID_HOTKEY_STOP_INPUT: usize = 121;
pub(crate) const ID_HOTKEY_CLOSE_INPUT: usize = 122;
pub(crate) const ID_LOGIC_TREE: usize = 130;
pub(crate) const ID_LOGIC_PROP: [usize; 4] = [131, 132, 133, 134];

/// Logical pixels (96 DPI) to device pixels.
pub(crate) fn scale(value: i32, factor: f32) -> i32 {
    (value as f32 * factor).round().max(1.0) as i32
}

/// Registers the window class and runs the native UI message loop.
pub fn run() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let icc = windows::Win32::UI::Controls::INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<windows::Win32::UI::Controls::INITCOMMONCONTROLSEX>()
                as u32,
            dwICC: windows::Win32::UI::Controls::ICC_TREEVIEW_CLASSES
                | windows::Win32::UI::Controls::ICC_STANDARD_CLASSES,
        };
        let _ = windows::Win32::UI::Controls::InitCommonControlsEx(&icc);
        paint::init_gdiplus();
        let fail = |text: &str| {
            let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
            MessageBoxW(
                None,
                PCWSTR(text.as_ptr()),
                WINDOW_TITLE,
                MB_OK | MB_ICONERROR,
            );
        };
        let instance = match GetModuleHandleW(None) {
            Ok(module) => HINSTANCE(module.0),
            Err(error) => return fail(&error.to_string()),
        };
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        // MAKEINTRESOURCEW(1): resource id 1, not a real pointer.
        #[allow(clippy::manual_dangling_ptr)]
        let icon_id = PCWSTR(1usize as *const u16);
        let icon = match LoadIconW(Some(instance), icon_id) {
            Ok(icon) => icon,
            Err(error) => return fail(&error.to_string()),
        };
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc::window_proc),
            hInstance: instance,
            hCursor: cursor,
            hIcon: icon,
            lpszClassName: WINDOW_CLASS,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return fail("Could not register the application window.");
        }

        let mut state = Box::new(AppState::new());
        let initial_scale = GetDpiForSystem().max(96) as f32 / 96.0;
        let window = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WINDOW_CLASS,
            WINDOW_TITLE,
            WS_POPUP | WS_THICKFRAME | WS_MINIMIZEBOX | WS_SYSMENU | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            scale(DEFAULT_WINDOW_WIDTH, initial_scale),
            scale(DEFAULT_WINDOW_HEIGHT, initial_scale),
            None,
            None,
            Some(instance),
            Some((&mut *state as *mut AppState).cast()),
        ) {
            Ok(window) => window,
            Err(error) => return fail(&error.to_string()),
        };
        center_on_screen(window);
        let _ = ShowWindow(window, SW_SHOW);
        let _ = UpdateWindow(window);
        // Applying HWND_TOPMOST during WM_CREATE (before the window is shown) does not
        // stick, so it is applied once the window is on screen.
        state.apply_topmost(window, state.config.general.always_on_top);
        // Startup warnings (e.g. from loading preferences) were queued before the window
        // existed; show them now that it is on screen.
        wndproc::show_pending_messages(window);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// `CW_USEDEFAULT` is ignored for popup windows (they open at 0,0); center on the
/// monitor's work area instead.
fn center_on_screen(window: windows::Win32::Foundation::HWND) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos,
    };
    unsafe {
        let mut rect = RECT::default();
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY);
        if GetWindowRect(window, &mut rect).is_err()
            || !GetMonitorInfoW(monitor, &mut info).as_bool()
        {
            return;
        }
        let work = info.rcWork;
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let x = work.left + (work.right - work.left - w) / 2;
        let y = work.top + (work.bottom - work.top - h) / 2;
        let _ = SetWindowPos(
            window,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}
