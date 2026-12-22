//! Administrator rights: Windows silently drops input sent to programs that have more
//! rights than the sender.

use std::os::windows::ffi::OsStrExt;
use windows::{
    Win32::{
        Foundation::{CloseHandle, E_ACCESSDENIED, HANDLE, HWND},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{GetWindowThreadProcessId, SW_SHOWNORMAL},
        },
    },
    core::{PCWSTR, w},
};

/// `None` when Windows does not say.
fn process_elevated(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut token = HANDLE::default();
        if let Err(e) = OpenProcessToken(process, TOKEN_QUERY, &mut token) {
            // Being refused means the program has more rights than we do.
            return (e.code() == E_ACCESSDENIED).then_some(true);
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok.then_some(elevation.TokenIsElevated != 0)
    }
}

pub fn is_elevated() -> bool {
    use std::sync::OnceLock;
    static ELEVATED: OnceLock<bool> = OnceLock::new();
    *ELEVATED.get_or_init(|| process_elevated(unsafe { GetCurrentProcess() }) == Some(true))
}

/// Would Windows ignore our clicks and keys in this window?
pub fn blocks_us(window: HWND) -> bool {
    if is_elevated() {
        return false;
    }
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return false;
        };
        let elevated = process_elevated(process) == Some(true);
        let _ = CloseHandle(process);
        elevated
    }
}

/// Starts this program again as administrator; `true` if the user agreed.
pub fn relaunch_as_admin() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let args = super::wide("--takeover");
    let result = unsafe {
        ShellExecuteW(
            super::main_window(),
            w!("runas"),
            PCWSTR(exe.as_ptr()),
            PCWSTR(args.as_ptr()),
            None,
            SW_SHOWNORMAL,
        )
    };
    result.0 as isize > 32
}
