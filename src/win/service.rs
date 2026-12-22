//! A background thread with a hidden window that receives what the main window cannot
//! while it is hidden or busy: global hotkeys, the tray icon, clipboard changes, a clock
//! tick, and messages from a second start of the program.

use super::wide;
use crate::keys::{Combo, modifier_of};
use std::{
    cell::RefCell,
    collections::HashSet,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc,
    },
};
use windows::{
    Win32::{
        Foundation::{
            ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
        },
        System::{
            DataExchange::{AddClipboardFormatListener, COPYDATASTRUCT},
            LibraryLoader::GetModuleHandleW,
            Threading::CreateMutexW,
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
                MOD_WIN, RegisterHotKey, UnregisterHotKey,
            },
            Shell::{
                NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_NOSOUND, NIIF_USER, NIM_ADD,
                NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Index into the list given to [`set_hotkeys`].
    Hotkey(usize),
    ClipboardChanged,
    /// Twice a second.
    Tick,
    OpenApp,
    StopAll,
    Exit,
    /// The program was started again with these arguments.
    Args(Vec<String>),
}

const WM_APPLY_HOTKEYS: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const WM_NOTIFY_USER: u32 = WM_APP + 3;
const WM_SET_TIP: u32 = WM_APP + 4;
const TIMER_TICK: usize = 1;
const TIMER_POLL: usize = 2;
const MENU_OPEN: usize = 1;
const MENU_STOP: usize = 2;
const MENU_EXIT: usize = 3;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static HOTKEYS_OFF: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Shared {
    wanted: Vec<Combo>,
    /// Hotkeys Windows refused, usually because another program has them.
    refused: HashSet<Combo>,
    messages: Vec<(String, String)>,
    tip: String,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

fn shared<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut guard: MutexGuard<'_, Option<Shared>> =
        SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_default())
}

struct Local {
    on_event: Box<dyn Fn(Event)>,
    registered: Vec<i32>,
    /// Hotkeys Windows cannot register (mouse buttons, a lone Shift): index, key, was down.
    polled: Vec<(usize, Combo, bool)>,
    taskbar_created: u32,
    icon: HICON,
}

thread_local!(static LOCAL: RefCell<Option<Local>> = const { RefCell::new(None) });

fn post(message: u32) {
    let hwnd = WINDOW.load(Ordering::Acquire);
    if hwnd != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as *mut _)), message, WPARAM(0), LPARAM(0));
        }
    }
}

/// Replaces all global hotkeys.
pub fn set_hotkeys(keys: Vec<Combo>) {
    let changed = shared(|s| std::mem::replace(&mut s.wanted, keys.clone()) != keys);
    if changed {
        post(WM_APPLY_HOTKEYS);
    }
}

/// Lets keys through to the app while the user is choosing a hotkey.
pub fn suspend_hotkeys(off: bool) {
    if HOTKEYS_OFF.swap(off, Ordering::AcqRel) != off {
        post(WM_APPLY_HOTKEYS);
    }
}

pub fn is_refused(key: Combo) -> bool {
    shared(|s| s.refused.contains(&key))
}

/// Shows a Windows notification.
pub fn notify(title: &str, text: &str) {
    shared(|s| s.messages.push((title.to_owned(), text.to_owned())));
    post(WM_NOTIFY_USER);
}

pub fn set_tip(tip: &str) {
    let changed = shared(|s| {
        let changed = s.tip != tip;
        tip.clone_into(&mut s.tip);
        changed
    });
    if changed {
        post(WM_SET_TIP);
    }
}

/// Each data folder has its own instance, so a portable copy runs beside an installed one.
fn class_name(instance: &str) -> Vec<u16> {
    wide(&format!("RustyClicker2.Service.{instance}"))
}

/// Makes this the only running copy. If there is one already, hands it our arguments and
/// returns `false`.
pub fn claim_instance(instance: &str, args: &[String], take_over: bool) -> bool {
    let name = wide(&format!("Local\\RustyClicker2.{instance}"));
    // When restarting as administrator the old copy needs a moment to close.
    let attempts = if take_over { 50 } else { 1 };
    for attempt in 0..attempts {
        unsafe {
            let mutex = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
            // The handle stays open for the life of the process on purpose.
            if let Ok(mutex) = mutex {
                if GetLastError() != ERROR_ALREADY_EXISTS {
                    return true;
                }
                let _ = windows::Win32::Foundation::CloseHandle(mutex);
            }
        }
        if attempt + 1 < attempts {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    let class = class_name(instance);
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR(class.as_ptr()), None) {
            let text: Vec<u16> = args.join("\u{1f}").encode_utf16().collect();
            let data = COPYDATASTRUCT {
                dwData: 0x5243,
                cbData: (text.len() * 2) as u32,
                lpData: text.as_ptr() as *mut _,
            };
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            SendMessageTimeoutW(
                hwnd,
                WM_COPYDATA,
                WPARAM(0),
                LPARAM((&raw const data) as isize),
                SMTO_ABORTIFHUNG,
                3000,
                None,
            );
        }
    }
    false
}

/// Starts the service thread. `on_event` is called on it.
pub fn start(instance: &str, on_event: impl Fn(Event) + Send + 'static) {
    let class = class_name(instance);
    let (ready, wait) = mpsc::channel();
    std::thread::Builder::new()
        .name("service".to_owned())
        .spawn(move || unsafe {
            let module: HINSTANCE = GetModuleHandleW(None).map(Into::into).unwrap_or_default();
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: module,
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            });
            let icon = LoadImageW(
                Some(module),
                PCWSTR(std::ptr::without_provenance(1)),
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_DEFAULTCOLOR,
            )
            .map_or_else(
                |_| LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
                |h| HICON(h.0),
            );
            LOCAL.with(|local| {
                *local.borrow_mut() = Some(Local {
                    on_event: Box::new(on_event),
                    registered: Vec::new(),
                    polled: Vec::new(),
                    taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
                    icon,
                });
            });
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                PCWSTR(class.as_ptr()),
                w!("RustyClicker"),
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module),
                None,
            );
            let Ok(hwnd) = hwnd else {
                let _ = ready.send(());
                return;
            };
            WINDOW.store(hwnd.0 as isize, Ordering::Release);
            let _ = AddClipboardFormatListener(hwnd);
            // A normal program may talk to us even when we run as administrator.
            let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None);
            SetTimer(Some(hwnd), TIMER_TICK, 500, None);
            tray(hwnd, NIM_ADD, None);
            // Anything asked for before this window existed.
            apply_hotkeys(hwnd);
            post(WM_NOTIFY_USER);
            let _ = ready.send(());
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
        })
        .expect("the service thread starts");
    let _ = wait.recv();
}

/// Removes the tray icon right away instead of leaving a ghost until it is hovered.
pub fn shut_down() {
    let hwnd = WINDOW.swap(0, Ordering::AcqRel);
    if hwnd != 0 {
        unsafe {
            let data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: HWND(hwnd as *mut _),
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }
}

fn copy_into(target: &mut [u16], text: &str) {
    let max = target.len() - 1;
    let units: Vec<u16> = text.encode_utf16().take(max).collect();
    target[..units.len()].copy_from_slice(&units);
    target[units.len()] = 0;
}

fn tray(
    hwnd: HWND,
    action: windows::Win32::UI::Shell::NOTIFY_ICON_MESSAGE,
    note: Option<(&str, &str)>,
) {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: LOCAL.with(|l| l.borrow().as_ref().map(|l| l.icon).unwrap_or_default()),
        ..Default::default()
    };
    let tip = shared(|s| s.tip.clone());
    copy_into(
        &mut data.szTip,
        if tip.is_empty() { "RustyClicker" } else { &tip },
    );
    if let Some((title, text)) = note {
        data.uFlags |= NIF_INFO;
        copy_into(&mut data.szInfoTitle, title);
        copy_into(&mut data.szInfo, if text.is_empty() { " " } else { text });
        data.dwInfoFlags = NIIF_USER | NIIF_NOSOUND;
    }
    unsafe {
        let _ = Shell_NotifyIconW(action, &data);
    }
}

/// Runs the callback without holding any borrow: it may come back to this thread.
fn emit(event: Event) {
    LOCAL.with(|local| {
        let callback = local
            .borrow()
            .as_ref()
            .map(|local| &raw const *local.on_event);
        if let Some(callback) = callback {
            // SAFETY: the box is created once before the message loop and never replaced.
            unsafe { (*callback)(event) };
        }
    });
}

fn apply_hotkeys(hwnd: HWND) {
    let wanted = if HOTKEYS_OFF.load(Ordering::Acquire) {
        Vec::new()
    } else {
        shared(|s| s.wanted.clone())
    };
    let suspended = HOTKEYS_OFF.load(Ordering::Acquire);
    LOCAL.with(|local| {
        let mut local = local.borrow_mut();
        let Some(local) = local.as_mut() else { return };
        unsafe {
            for id in local.registered.drain(..) {
                let _ = UnregisterHotKey(Some(hwnd), id);
            }
            local.polled.clear();
            let mut refused = HashSet::new();
            for (index, combo) in wanted.iter().enumerate().filter(|(_, c)| c.is_set()) {
                if combo.vk <= 6 || modifier_of(combo.vk).is_some() {
                    local.polled.push((index, *combo, true));
                    continue;
                }
                let mut modifiers = HOT_KEY_MODIFIERS(MOD_NOREPEAT.0);
                for (on, flag) in [
                    (combo.ctrl, MOD_CONTROL),
                    (combo.alt, MOD_ALT),
                    (combo.shift, MOD_SHIFT),
                    (combo.win, MOD_WIN),
                ] {
                    if on {
                        modifiers |= flag;
                    }
                }
                let id = index as i32 + 1;
                if RegisterHotKey(Some(hwnd), id, modifiers, u32::from(combo.vk)).is_ok() {
                    local.registered.push(id);
                } else {
                    refused.insert(*combo);
                }
            }
            if local.polled.is_empty() {
                let _ = KillTimer(Some(hwnd), TIMER_POLL);
            } else {
                SetTimer(Some(hwnd), TIMER_POLL, 15, None);
            }
            if !suspended {
                shared(|s| s.refused = refused);
            }
        }
    });
}

fn poll_keys() {
    let held = |vk: u16| unsafe { GetAsyncKeyState(i32::from(vk)) < 0 };
    let pressed: Vec<usize> = LOCAL.with(|local| {
        let mut local = local.borrow_mut();
        let Some(local) = local.as_mut() else {
            return Vec::new();
        };
        let mut pressed = Vec::new();
        for (index, combo, was_down) in &mut local.polled {
            let down = held(combo.vk) && combo.modifiers().into_iter().all(held);
            if down && !*was_down {
                pressed.push(*index);
            }
            *was_down = down;
        }
        pressed
    });
    for index in pressed {
        emit(Event::Hotkey(index));
    }
}

fn tray_menu(hwnd: HWND) {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("Open RustyClicker"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_STOP, w!("Stop everything"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("Quit"));
        let _ = SetMenuDefaultItem(menu, MENU_OPEN as u32, 0);
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without this the menu would not close when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY,
            at.x,
            at.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        match choice.0 as usize {
            MENU_OPEN => emit(Event::OpenApp),
            MENU_STOP => emit(Event::StopAll),
            MENU_EXIT => emit(Event::Exit),
            _ => {}
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match message {
        WM_HOTKEY => emit(Event::Hotkey(wp.0.wrapping_sub(1))),
        WM_TIMER if wp.0 == TIMER_TICK => emit(Event::Tick),
        WM_TIMER if wp.0 == TIMER_POLL => poll_keys(),
        WM_CLIPBOARDUPDATE => emit(Event::ClipboardChanged),
        WM_APPLY_HOTKEYS => apply_hotkeys(hwnd),
        WM_NOTIFY_USER => {
            for (title, text) in shared(|s| std::mem::take(&mut s.messages)) {
                tray(hwnd, NIM_MODIFY, Some((&title, &text)));
            }
        }
        WM_SET_TIP => tray(hwnd, NIM_MODIFY, None),
        WM_TRAY => match lp.0 as u32 & 0xFFFF {
            WM_LBUTTONUP => emit(Event::OpenApp),
            WM_RBUTTONUP => tray_menu(hwnd),
            _ => {}
        },
        WM_COPYDATA => {
            // SAFETY: Windows copied the block into our address space for this call.
            let data = unsafe { &*(lp.0 as *const COPYDATASTRUCT) };
            if data.dwData == 0x5243 && data.cbData <= 65_536 {
                let units = if data.cbData == 0 || data.lpData.is_null() {
                    &[][..]
                } else {
                    unsafe {
                        std::slice::from_raw_parts(
                            data.lpData as *const u16,
                            data.cbData as usize / 2,
                        )
                    }
                };
                let text = String::from_utf16_lossy(units);
                let args = text
                    .split('\u{1f}')
                    .filter(|a| !a.is_empty())
                    .map(str::to_owned);
                emit(Event::Args(args.collect()));
            }
            return LRESULT(1);
        }
        _ => {
            let restarted = LOCAL.with(|l| {
                l.try_borrow()
                    .is_ok_and(|l| l.as_ref().is_some_and(|l| l.taskbar_created == message))
            });
            if restarted && message != 0 {
                // Explorer restarted and forgot our icon.
                tray(hwnd, NIM_ADD, None);
            }
            return unsafe { DefWindowProcW(hwnd, message, wp, lp) };
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app sets its hotkeys first and starts the service second.
    #[test]
    fn hotkeys_chosen_before_the_start_work() {
        let combo = Combo {
            ctrl: true,
            alt: true,
            shift: true,
            vk: 0x86, // F23: nobody has that key
            ..Default::default()
        };
        set_hotkeys(vec![combo]);
        start("test", |_| {});
        let taken = unsafe {
            RegisterHotKey(
                None,
                1,
                MOD_CONTROL | MOD_ALT | MOD_SHIFT,
                u32::from(combo.vk),
            )
            .is_err()
        };
        shut_down();
        assert!(taken && !is_refused(combo));
    }
}
