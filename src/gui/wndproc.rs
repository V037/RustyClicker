use super::{
    ID_HOURS, ID_IMAGE_DELAY, ID_LOGIC_PROP, ID_LOGIC_TREE, ID_MILLIS, ID_MINS, ID_PICK_X,
    ID_PICK_Y, ID_RANDOM_MS, ID_REPEAT_COUNT, ID_SECS, MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH,
    PICK_LOCATION_TIMER_ID, TIMER_ID,
    controls::{apply_fonts, create_controls},
    dialogs,
    paint::Fonts,
    preferences::{ClassicalLocationMode, vk_to_string},
    scale,
    state::{AppState, get_text, set_text},
    ui::Action,
    views,
};
use crate::config::Theme;
use crate::engine::JobKind;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute},
        Gdi::{GetDC, HDC, ReleaseDC, ScreenToClient, SetBkColor, SetTextColor},
    },
    UI::{
        Controls::{EM_SETSEL, NMHDR, NMTREEVIEWW, TVN_SELCHANGEDW, WM_MOUSELEAVE},
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SetCapture, SetFocus,
            TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, UnregisterHotKey, VK_ESCAPE, VK_LBUTTON,
        },
        WindowsAndMessaging::{
            DefWindowProcW, DestroyIcon, DestroyWindow, GWLP_USERDATA, GetCursorPos,
            GetWindowLongPtrW, HICON, HTCAPTION, HTCLIENT, IDC_HAND, IMAGE_ICON, KillTimer,
            LR_DEFAULTCOLOR, LoadCursorW, LoadImageW, MB_ICONWARNING, MINMAXINFO, PostMessageW,
            PostQuitMessage, SW_MINIMIZE, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetCursor,
            SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_CAPTURECHANGED, WM_CLOSE,
            WM_COMMAND, WM_CREATE, WM_CTLCOLOREDIT, WM_CTLCOLORSTATIC, WM_DESTROY, WM_DPICHANGED,
            WM_ERASEBKGND, WM_GETMINMAXINFO, WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
            WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_NCHITTEST, WM_NOTIFY, WM_PAINT,
            WM_PRINTCLIENT, WM_SETCURSOR, WM_SIZE, WM_TIMER,
        },
    },
};

const EN_KILLFOCUS: usize = 0x0200;

/// Routes Win32 window messages to app actions, hotkeys, drawing, and worker status updates.
pub(crate) unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let result = handle_message(window, message, wparam, lparam);
        show_pending_messages(window);
        result
    }
}

/// Shows message boxes queued by `AppState::show_message`, with no `AppState` borrow alive.
///
/// Waits until the window is visible: messages queued at startup (e.g. preference
/// warnings) must not be shown in the middle of window creation, where they are lost.
/// While the window is hidden during a run, messages wait until it is restored.
pub(crate) unsafe fn show_pending_messages(window: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::IsWindowVisible;
        let state_ptr = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut AppState;
        if state_ptr.is_null() || !IsWindowVisible(window).as_bool() {
            return;
        }
        let pending = std::mem::take(&mut *(*state_ptr).pending_messages.borrow_mut());
        for (text, icon) in pending {
            let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
            use windows::Win32::UI::WindowsAndMessaging::{MB_OK, MessageBoxW};
            MessageBoxW(
                Some(window),
                windows::core::PCWSTR(text.as_ptr()),
                super::WINDOW_TITLE,
                MB_OK | icon,
            );
        }
    }
}

/// Dark title-bar hint, rounded corners and a border color that matches the theme
/// (Windows 11; ignored elsewhere).
pub(crate) fn apply_window_theme(window: HWND, theme: Theme) {
    let palette = theme.palette();
    let set = |attribute: i32, value: u32| unsafe {
        let _ = DwmSetWindowAttribute(
            window,
            DWMWINDOWATTRIBUTE(attribute),
            &value as *const u32 as *const _,
            std::mem::size_of::<u32>() as u32,
        );
    };
    set(20, u32::from(!palette.is_light)); // DWMWA_USE_IMMERSIVE_DARK_MODE
    set(33, 2); // DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND
    set(34, palette.border); // DWMWA_BORDER_COLOR
}

fn point_from(lparam: LPARAM) -> (i32, i32) {
    (
        lparam.0 as u16 as i16 as i32,
        (lparam.0 >> 16) as u16 as i16 as i32,
    )
}

/// The action under a client point. Later hits sit on top of earlier ones.
fn hit_at(state: &AppState, x: i32, y: i32) -> Option<Action> {
    state
        .hits
        .iter()
        .rev()
        .find(|hit| hit.rect.contains(x, y))
        .map(|hit| hit.action)
}

/// Fonts and the sidebar icon for the window's DPI.
unsafe fn apply_dpi(window: HWND, state: &mut AppState, dpi: u32) {
    unsafe {
        state.dpi_scale = dpi.max(96) as f32 / 96.0;
        let dc = GetDC(Some(window));
        state.fonts = Fonts::new(dc, state.dpi_scale);
        ReleaseDC(Some(window), dc);
        let size = scale(30, state.dpi_scale);
        let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)
            .map(|m| windows::Win32::Foundation::HINSTANCE(m.0))
            .ok();
        #[allow(clippy::manual_dangling_ptr)]
        let icon = LoadImageW(
            instance,
            windows::core::PCWSTR(1usize as *const u16),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
        .map(|handle| HICON(handle.0))
        .unwrap_or_default();
        if !state.brand_icon.0.is_null() {
            let _ = DestroyIcon(state.brand_icon);
        }
        state.brand_icon = icon;
        state.thumbnails.clear();
        apply_fonts(state);
    }
}

unsafe fn on_create(window: HWND, state: &mut AppState) {
    unsafe {
        apply_dpi(window, state, GetDpiForWindow(window));
        state.create_brushes();
        create_controls(window, state);
        apply_fonts(state);
        apply_window_theme(window, state.config.general.theme);
        let _ = SetTimer(Some(window), TIMER_ID, 250, None);
        let mut unavailable = Vec::new();
        for (id, key) in [
            (1, state.config.general.start_hotkey),
            (2, state.config.general.stop_hotkey),
            (3, state.config.general.close_hotkey),
        ] {
            if RegisterHotKey(Some(window), id, MOD_NOREPEAT, key).is_err() {
                unavailable.push(vk_to_string(key));
            }
        }
        if !unavailable.is_empty() {
            state.show_message(
                &format!(
                    "Could not register global {} hotkey(s); another app may use them. They work only while RustyClicker is focused. You can change hotkeys in Settings.",
                    unavailable.join(", ")
                ),
                MB_ICONWARNING,
            );
        }
        views::layout(window, state);
    }
}

/// Reads a field when it loses focus and stores the value.
fn commit_field(window: HWND, state: &mut AppState, id: usize) {
    let control =
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(window), id as i32) }
            .unwrap_or_default();
    let text = get_text(control);
    let c = &mut state.config.classic;
    let parse_u32 = |old: u32| text.parse::<u32>().unwrap_or(old);
    match id {
        ID_HOURS => c.hours = parse_u32(c.hours),
        ID_MINS => c.mins = parse_u32(c.mins),
        ID_SECS => c.secs = parse_u32(c.secs),
        ID_MILLIS => c.millis = parse_u32(c.millis),
        ID_RANDOM_MS => c.random_offset_ms = parse_u32(c.random_offset_ms),
        ID_REPEAT_COUNT => c.repeat_count = text.parse::<u64>().unwrap_or(c.repeat_count).max(1),
        ID_PICK_X => c.pick_x = text.parse().unwrap_or(c.pick_x),
        ID_PICK_Y => c.pick_y = text.parse().unwrap_or(c.pick_y),
        ID_IMAGE_DELAY => {
            match text.parse::<u64>() {
                Ok(delay) => state.set_click_delay(delay),
                Err(_) => set_text(control, &state.config.image.click_delay_ms.to_string()),
            }
            return;
        }
        id if ID_LOGIC_PROP.contains(&id) => {
            state.commit_logic_props(window);
            return;
        }
        _ => return,
    }
    state.config.normalize();
    // Show what was stored (an invalid entry reverts, a too-large one is clamped).
    let c = &state.config.classic;
    let shown = match id {
        ID_HOURS => c.hours.to_string(),
        ID_MINS => c.mins.to_string(),
        ID_SECS => c.secs.to_string(),
        ID_MILLIS => c.millis.to_string(),
        ID_RANDOM_MS => c.random_offset_ms.to_string(),
        ID_REPEAT_COUNT => c.repeat_count.to_string(),
        ID_PICK_X => c.pick_x.to_string(),
        _ => c.pick_y.to_string(),
    };
    set_text(control, &shown);
    state.save_preferences();
}

/// Runs a clicked action. File dialogs run a nested message loop that re-enters the
/// window procedure, so no `&mut AppState` may be alive while one is open.
unsafe fn perform(window: HWND, state_ptr: *mut AppState, action: Action) {
    unsafe {
        match action {
            Action::ChooseImage(slot) => {
                if let Some(path) = dialogs::open_file(window, dialogs::IMAGE_FILTER) {
                    (*state_ptr).set_image_path(window, slot, path);
                }
                return;
            }
            Action::AddSlot => {
                let slot = (*state_ptr).config.image.slot_count;
                if let Some(path) = dialogs::open_file(window, dialogs::IMAGE_FILTER) {
                    (*state_ptr).set_image_path(window, slot, path);
                }
                return;
            }
            Action::LogicExport => {
                let json = (*state_ptr).logic_json();
                if let Some(path) = dialogs::save_file(window, dialogs::JSON_FILTER, "json") {
                    (*state_ptr).export_logic_to(window, &path, &json);
                }
                return;
            }
            Action::LogicImport => {
                if let Some(path) = dialogs::open_file(window, dialogs::JSON_FILTER) {
                    (*state_ptr).import_logic_from(window, &path);
                }
                return;
            }
            Action::RelaunchAdmin => {
                // Save current preferences before replacing the process, and run
                // ShellExecuteW outside any &mut AppState borrow (UAC is modal).
                (*state_ptr).save_preferences();
                match super::elevation::relaunch_as_admin(window) {
                    super::elevation::RelaunchOutcome::Started => {
                        let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    super::elevation::RelaunchOutcome::Cancelled => {
                        let state = &mut *state_ptr;
                        state.show_message(
                            "Administrator permission was cancelled. Windows may keep blocking clicks sent to elevated windows until RustyClicker runs as administrator.",
                            MB_ICONWARNING,
                        );
                    }
                    super::elevation::RelaunchOutcome::Failed(message) => {
                        (*state_ptr).show_message(
                            &message,
                            windows::Win32::UI::WindowsAndMessaging::MB_ICONERROR,
                        );
                    }
                }
                return;
            }
            _ => {}
        }
        let state = &mut *state_ptr;
        match action {
            Action::Nav(panel) => state.set_panel(window, panel),
            Action::Focus(control) => {
                let _ = SetFocus(Some(control));
            }
            Action::Minimize => {
                let _ = ShowWindow(window, SW_MINIMIZE);
            }
            Action::Close => {
                let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            Action::TogglePin => {
                let on = !state.config.general.always_on_top;
                state.set_always_on_top(window, on);
            }
            Action::ToggleHide => {
                let on = !state.config.general.hide_when_active;
                state.set_hide_when_active(on);
            }
            Action::Start => state.start_active(window),
            Action::Stop => state.stop(window),
            Action::ClassicButton(button) => {
                state.config.classic.button = button;
                state.save_preferences();
            }
            Action::ClassicType(click_type) => {
                state.config.classic.click_type = click_type;
                state.save_preferences();
            }
            Action::RepeatMode(mode) => {
                state.config.classic.repeat_mode = mode;
                state.save_preferences();
            }
            Action::LocationMode(mode) => {
                state.config.classic.location_mode = mode;
                state.save_preferences();
            }
            Action::ToggleRandom => {
                state.config.classic.random_offset_enabled ^= true;
                state.save_preferences();
            }
            Action::PickLocation => {
                state.is_picking_location = true;
                state.pick_released = false;
                state.set_status(
                    JobKind::Classic,
                    "Click anywhere on screen to pick the point (Esc cancels).",
                );
                let _ = SetTimer(Some(window), PICK_LOCATION_TIMER_ID, 30, None);
            }
            Action::ClearImage(slot) => state.clear_image(window, slot),
            Action::Threads(threads) => state.set_match_threads(threads),
            Action::Theme(theme) => state.set_theme(window, theme),
            Action::LogicAdd(step) => state.logic_add(window, step),
            Action::LogicDelete => state.logic_delete(window),
            Action::LogicMove(up) => state.logic_move(window, up),
            Action::DismissInputError => state.dismiss_input_error(window),
            Action::ChooseImage(_)
            | Action::AddSlot
            | Action::LogicExport
            | Action::LogicImport
            | Action::RelaunchAdmin => {}
        }
        state.relayout(window);
    }
}

unsafe fn handle_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if message == WM_NCCREATE {
            let create_info =
                &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
            SetWindowLongPtrW(window, GWLP_USERDATA, create_info.lpCreateParams as isize);
        }
        let state_ptr = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut AppState;
        if state_ptr.is_null() {
            return DefWindowProcW(window, message, wparam, lparam);
        }
        if message == WM_CREATE {
            on_create(window, &mut *state_ptr);
            return LRESULT(0);
        }
        // Clicks run actions that may open dialogs; handle them before borrowing.
        if message == WM_LBUTTONUP {
            let pressed = (*state_ptr).pressed.take();
            let _ = ReleaseCapture();
            let (x, y) = point_from(lparam);
            if let Some(action) = pressed
                && hit_at(&*state_ptr, x, y) == Some(action)
            {
                perform(window, state_ptr, action);
            }
            AppState::invalidate(window);
            return LRESULT(0);
        }
        let state = &mut *state_ptr;
        match message {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                views::paint(window, state);
                LRESULT(0)
            }
            // Window capture (PrintWindow, thumbnails): draw into the given DC.
            WM_PRINTCLIENT => {
                views::paint_into(window, state, HDC(wparam.0 as *mut _));
                LRESULT(0)
            }
            WM_SIZE => {
                views::layout(window, state);
                AppState::invalidate(window);
                LRESULT(0)
            }
            WM_GETMINMAXINFO => {
                let sizing = &mut *(lparam.0 as *mut MINMAXINFO);
                sizing.ptMinTrackSize.x = scale(MIN_WINDOW_WIDTH, state.dpi_scale);
                sizing.ptMinTrackSize.y = scale(MIN_WINDOW_HEIGHT, state.dpi_scale);
                LRESULT(0)
            }
            WM_NCHITTEST => {
                let result = DefWindowProcW(window, message, wparam, lparam);
                if result.0 != HTCLIENT as isize {
                    return result;
                }
                let (sx, sy) = point_from(lparam);
                let mut point = POINT { x: sx, y: sy };
                let _ = ScreenToClient(window, &mut point);
                // Empty space drags the window; anything clickable stays clickable.
                if hit_at(state, point.x, point.y).is_some() {
                    result
                } else {
                    LRESULT(HTCAPTION as isize)
                }
            }
            WM_SETCURSOR => {
                let hit_test = (lparam.0 & 0xffff) as u32;
                if hit_test == HTCLIENT
                    && let Some(mouse) = state.mouse
                    && matches!(hit_at(state, mouse.0, mouse.1), Some(a) if !matches!(a, Action::Focus(_)))
                {
                    SetCursor(LoadCursorW(None, IDC_HAND).ok());
                    return LRESULT(1);
                }
                DefWindowProcW(window, message, wparam, lparam)
            }
            WM_MOUSEMOVE => {
                let (x, y) = point_from(lparam);
                let before = state.mouse.and_then(|(mx, my)| hit_at(state, mx, my));
                state.mouse = Some((x, y));
                if !state.tracking_mouse {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: window,
                        dwHoverTime: 0,
                    };
                    state.tracking_mouse = TrackMouseEvent(&mut track).is_ok();
                }
                if hit_at(state, x, y) != before {
                    AppState::invalidate(window);
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                state.mouse = None;
                state.tracking_mouse = false;
                AppState::invalidate(window);
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let (x, y) = point_from(lparam);
                match hit_at(state, x, y) {
                    Some(Action::Focus(control)) => {
                        let _ = SetFocus(Some(control));
                        let _ = SendMessageW(control, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                    }
                    Some(action) => {
                        // Commit the field being edited first.
                        let _ = SetFocus(Some(window));
                        state.pressed = Some(action);
                        let _ = SetCapture(window);
                    }
                    None => {
                        let _ = SetFocus(Some(window));
                    }
                }
                AppState::invalidate(window);
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                if state.pressed.take().is_some() {
                    AppState::invalidate(window);
                }
                LRESULT(0)
            }
            WM_MOUSEWHEEL => {
                let delta = (wparam.0 >> 16) as u16 as i16 as i32;
                if state.active_panel == super::state::ActivePanel::Clicker {
                    let steps = -delta.signum();
                    let scrolled = (state.slot_scroll + steps).clamp(0, state.slot_rows_hidden);
                    if scrolled != state.slot_scroll {
                        state.slot_scroll = scrolled;
                        AppState::invalidate(window);
                    }
                }
                LRESULT(0)
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORSTATIC => {
                let palette = state.palette();
                let dc = HDC(wparam.0 as *mut _);
                SetBkColor(dc, windows::Win32::Foundation::COLORREF(palette.field));
                SetTextColor(dc, windows::Win32::Foundation::COLORREF(palette.text));
                LRESULT(state.field_brush.get().0 as isize)
            }
            WM_DPICHANGED => {
                apply_dpi(window, state, (wparam.0 & 0xffff) as u32);
                let suggested = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(
                    window,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                state.relayout(window);
                LRESULT(0)
            }
            WM_COMMAND => {
                let id = wparam.0 & 0xffff;
                let notification = (wparam.0 >> 16) & 0xffff;
                if notification == EN_KILLFOCUS {
                    commit_field(window, state, id);
                    AppState::invalidate(window);
                }
                LRESULT(0)
            }
            WM_NOTIFY => {
                let nmhdr = &*(lparam.0 as *const NMHDR);
                if nmhdr.idFrom == ID_LOGIC_TREE && nmhdr.code == TVN_SELCHANGEDW {
                    let tv = &*(lparam.0 as *const NMTREEVIEWW);
                    let node_id = tv.itemNew.lParam.0 as usize;
                    if node_id != 0 {
                        state.handle_logic_tree_selchanged(window, node_id);
                    }
                }
                LRESULT(0)
            }
            WM_HOTKEY => {
                match wparam.0 {
                    1 => state.start_active(window),
                    2 => state.stop(window),
                    3 => {
                        let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let key = wparam.0 as u32;
                if key == state.config.general.start_hotkey {
                    state.start_active(window);
                } else if key == state.config.general.stop_hotkey {
                    state.stop(window);
                } else if key == state.config.general.close_hotkey {
                    let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
                } else {
                    return DefWindowProcW(window, message, wparam, lparam);
                }
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == TIMER_ID => {
                // Live statistics only; the end of a run arrives as WM_RUN_FINISHED.
                // `finish_run` here is a fallback in case that message was lost.
                state.finish_run(window);
                if state.running_kind().is_some() {
                    AppState::invalidate(window);
                }
                LRESULT(0)
            }
            super::WM_RUN_FINISHED => {
                state.finish_run(window);
                LRESULT(0)
            }
            WM_TIMER if wparam.0 == PICK_LOCATION_TIMER_ID => {
                let down = |key: i32| (GetAsyncKeyState(key) as u16 & 0x8000) != 0;
                if !state.is_picking_location {
                    let _ = KillTimer(Some(window), PICK_LOCATION_TIMER_ID);
                } else if down(VK_ESCAPE.0 as i32) {
                    state.is_picking_location = false;
                    let _ = KillTimer(Some(window), PICK_LOCATION_TIMER_ID);
                    state.set_status(JobKind::Classic, "Picking cancelled.");
                    state.relayout(window);
                } else if !state.pick_released {
                    // Wait for the click on the Pick button to be released first.
                    if !down(VK_LBUTTON.0 as i32) {
                        state.pick_released = true;
                    }
                } else if down(VK_LBUTTON.0 as i32) {
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let c = &mut state.config.classic;
                    c.pick_x = pt.x;
                    c.pick_y = pt.y;
                    c.location_mode = ClassicalLocationMode::Pick;
                    set_text(state.pick_x_input, &pt.x.to_string());
                    set_text(state.pick_y_input, &pt.y.to_string());
                    state.is_picking_location = false;
                    let _ = KillTimer(Some(window), PICK_LOCATION_TIMER_ID);
                    state.set_status(JobKind::Classic, format!("Picked ({}, {}).", pt.x, pt.y));
                    state.save_preferences();
                    state.relayout(window);
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = KillTimer(Some(window), PICK_LOCATION_TIMER_ID);
                state.is_picking_location = false;
                // Commit the field being edited.
                let _ = SetFocus(Some(window));
                state.restore_window(window);
                state.save_preferences();
                if let Some(run) = &state.run {
                    run.handle.request_stop();
                }
                for id in 1..=3 {
                    let _ = UnregisterHotKey(Some(window), id);
                }
                let _ = DestroyWindow(window);
                LRESULT(0)
            }
            WM_DESTROY => {
                let _ = KillTimer(Some(window), TIMER_ID);
                let _ = KillTimer(Some(window), PICK_LOCATION_TIMER_ID);
                for id in 1..=3 {
                    let _ = UnregisterHotKey(Some(window), id);
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(window, message, wparam, lparam),
        }
    }
}
