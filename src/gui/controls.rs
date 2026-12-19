//! The native child controls (text fields and the Logic tree). Everything else is
//! painted; see `views`.

use super::{
    ID_HOTKEY_CLOSE_INPUT, ID_HOTKEY_START_INPUT, ID_HOTKEY_STOP_INPUT, ID_HOURS, ID_IMAGE_DELAY,
    ID_LOGIC_PROP, ID_LOGIC_TREE, ID_MILLIS, ID_MINS, ID_PICK_X, ID_PICK_Y, ID_RANDOM_MS,
    ID_REPEAT_COUNT, ID_SECS,
    preferences::vk_to_string,
    state::{AppState, set_text},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::InvalidateRect,
        UI::{
            Controls::{
                TVM_SETEXTENDEDSTYLE, TVS_EX_DOUBLEBUFFER, TVS_FULLROWSELECT, TVS_HASBUTTONS,
                TVS_LINESATROOT, TVS_NOHSCROLL, TVS_SHOWSELALWAYS,
            },
            Input::KeyboardAndMouse::SetFocus,
            WindowsAndMessaging::{
                CallWindowProcW, CreateWindowExW, DefWindowProcW, ES_AUTOHSCROLL, ES_CENTER,
                ES_NUMBER, GWLP_USERDATA, GWLP_WNDPROC, GetDlgCtrlID, GetParent, GetWindowLongPtrW,
                HMENU, SendMessageW, SetWindowLongPtrW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CHAR,
                WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_SETFOCUS, WM_SYSKEYDOWN, WNDPROC,
                WS_CHILD, WS_TABSTOP,
            },
        },
    },
    core::{PCWSTR, w},
};

const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;

unsafe fn create_child(parent: HWND, class: PCWSTR, style: u32, id: usize) -> HWND {
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!(""),
            WS_CHILD | WINDOW_STYLE(style),
            0,
            0,
            10,
            10,
            Some(parent),
            Some(HMENU(id as *mut _)),
            None,
            None,
        )
        .unwrap_or_default()
    }
}

/// Remembers the control's original window procedure for the subclass procedures.
fn subclass(control: HWND, procedure: usize) {
    unsafe {
        let previous = SetWindowLongPtrW(control, GWLP_WNDPROC, procedure as isize);
        SetWindowLongPtrW(control, GWLP_USERDATA, previous);
    }
}

unsafe fn call_previous(control: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        let previous = GetWindowLongPtrW(control, GWLP_USERDATA);
        if previous == 0 {
            return DefWindowProcW(control, message, wparam, lparam);
        }
        let previous = std::mem::transmute::<isize, WNDPROC>(previous);
        CallWindowProcW(previous, control, message, wparam, lparam)
    }
}

/// Repaints the parent so the field frame shows (or stops showing) the focus color.
fn repaint_parent(control: HWND) {
    unsafe {
        if let Ok(parent) = GetParent(control) {
            let _ = InvalidateRect(Some(parent), None, false);
        }
    }
}

/// Text fields: Enter and Esc commit the value by moving focus back to the window.
unsafe extern "system" fn field_proc(
    control: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_KEYDOWN if matches!(wparam.0 as u32, VK_RETURN | VK_ESCAPE) => {
                if let Ok(parent) = GetParent(control) {
                    let _ = SetFocus(Some(parent));
                }
                return LRESULT(0);
            }
            // Swallow the Enter/Esc characters so the field does not beep.
            WM_CHAR if matches!(wparam.0 as u32, VK_RETURN | VK_ESCAPE) => return LRESULT(0),
            WM_SETFOCUS | WM_KILLFOCUS => repaint_parent(control),
            _ => {}
        }
        call_previous(control, message, wparam, lparam)
    }
}

/// Hotkey fields: show "Press a key…" while focused and take the next key press.
unsafe extern "system" fn hotkey_input_proc(
    control: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match message {
            WM_LBUTTONDOWN | WM_SETFOCUS => {
                set_text(control, "Press a key…");
                repaint_parent(control);
            }
            WM_KILLFOCUS => {
                repaint_parent(control);
                if let Ok(parent) = GetParent(control) {
                    let state = GetWindowLongPtrW(parent, GWLP_USERDATA) as *const AppState;
                    if !state.is_null() {
                        (*state).update_hotkey_labels();
                    }
                }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wparam.0 as u32;
                if let Ok(parent) = GetParent(control) {
                    let state = GetWindowLongPtrW(parent, GWLP_USERDATA) as *mut AppState;
                    let hotkey_id = match usize::try_from(GetDlgCtrlID(control)).unwrap_or(0) {
                        ID_HOTKEY_START_INPUT => 1,
                        ID_HOTKEY_STOP_INPUT => 2,
                        ID_HOTKEY_CLOSE_INPUT => 3,
                        _ => 0,
                    };
                    // Esc cancels; any other key becomes the hotkey.
                    if !state.is_null() && vk != VK_ESCAPE && hotkey_id != 0 {
                        (*state).set_hotkey(parent, hotkey_id, vk);
                    }
                    let _ = SetFocus(Some(parent));
                }
                return LRESULT(0);
            }
            WM_CHAR => return LRESULT(0),
            _ => {}
        }
        call_previous(control, message, wparam, lparam)
    }
}

pub(crate) unsafe fn create_controls(window: HWND, state: &mut AppState) {
    unsafe {
        let field = |id: usize, numeric: bool| {
            let mut style = WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
            if numeric {
                style |= ES_NUMBER as u32;
            }
            let control = create_child(window, w!("EDIT"), style, id);
            subclass(control, field_proc as *const () as usize);
            control
        };
        let classic = &state.config.classic;
        state.hours_input = field(ID_HOURS, true);
        state.mins_input = field(ID_MINS, true);
        state.secs_input = field(ID_SECS, true);
        state.millis_input = field(ID_MILLIS, true);
        state.random_input = field(ID_RANDOM_MS, true);
        state.repeat_count_input = field(ID_REPEAT_COUNT, true);
        // Coordinates can be negative on multi-monitor setups.
        state.pick_x_input = field(ID_PICK_X, false);
        state.pick_y_input = field(ID_PICK_Y, false);
        state.image_delay_input = field(ID_IMAGE_DELAY, true);
        for (control, value) in [
            (state.hours_input, classic.hours.to_string()),
            (state.mins_input, classic.mins.to_string()),
            (state.secs_input, classic.secs.to_string()),
            (state.millis_input, classic.millis.to_string()),
            (state.random_input, classic.random_offset_ms.to_string()),
            (state.repeat_count_input, classic.repeat_count.to_string()),
            (state.pick_x_input, classic.pick_x.to_string()),
            (state.pick_y_input, classic.pick_y.to_string()),
            (
                state.image_delay_input,
                state.config.image.click_delay_ms.to_string(),
            ),
        ] {
            set_text(control, &value);
        }

        let hotkey = |id: usize, vk: u32| {
            let control = create_child(window, w!("EDIT"), ES_CENTER as u32, id);
            subclass(control, hotkey_input_proc as *const () as usize);
            set_text(control, &vk_to_string(vk));
            control
        };
        let general = &state.config.general;
        state.start_hotkey_input = hotkey(ID_HOTKEY_START_INPUT, general.start_hotkey);
        state.stop_hotkey_input = hotkey(ID_HOTKEY_STOP_INPUT, general.stop_hotkey);
        state.close_hotkey_input = hotkey(ID_HOTKEY_CLOSE_INPUT, general.close_hotkey);

        state.logic_tree = create_child(
            window,
            w!("SysTreeView32"),
            WS_TABSTOP.0
                | TVS_HASBUTTONS
                | TVS_LINESATROOT
                | TVS_SHOWSELALWAYS
                | TVS_FULLROWSELECT
                | TVS_NOHSCROLL,
            ID_LOGIC_TREE,
        );
        SendMessageW(
            state.logic_tree,
            TVM_SETEXTENDEDSTYLE,
            Some(WPARAM(TVS_EX_DOUBLEBUFFER as usize)),
            Some(LPARAM(TVS_EX_DOUBLEBUFFER as isize)),
        );
        for (index, id) in ID_LOGIC_PROP.into_iter().enumerate() {
            state.logic_props[index] = field(id, false);
        }

        state.native_controls = vec![
            state.hours_input,
            state.mins_input,
            state.secs_input,
            state.millis_input,
            state.random_input,
            state.repeat_count_input,
            state.pick_x_input,
            state.pick_y_input,
            state.image_delay_input,
            state.start_hotkey_input,
            state.stop_hotkey_input,
            state.close_hotkey_input,
            state.logic_tree,
        ];
        state.native_controls.extend(state.logic_props);

        state.apply_logic_theme();
        super::logic_gui::populate_treeview(state, None);
        state.show_logic_props(None);
    }
}

/// Gives every native control the body font.
pub(crate) fn apply_fonts(state: &AppState) {
    use windows::Win32::UI::WindowsAndMessaging::WM_SETFONT;
    let font = state.fonts.get(super::paint::Font::Body);
    for control in &state.native_controls {
        unsafe {
            SendMessageW(
                *control,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
    }
    super::logic_gui::apply_tree_metrics(state);
}
