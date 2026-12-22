//! Administrator privilege check and UAC relaunch helper.

use std::os::windows::ffi::OsStrExt;
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_SUCCESS, GetLastError, HANDLE, HWND, SetLastError},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{PCWSTR, w},
};

/// Outcome of requesting an elevated relaunch through UAC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RelaunchOutcome {
    Started,
    Cancelled,
    Failed(String),
}

/// Returns `true` when the current process is already running elevated (Administrator).
pub(crate) fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut return_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut return_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

/// Starts a new elevated copy of this executable via the UAC prompt (`runas`).
pub(crate) fn relaunch_as_admin(owner: HWND) -> RelaunchOutcome {
    let exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            return RelaunchOutcome::Failed(format!(
                "Could not locate RustyClicker executable: {error}"
            ));
        }
    };
    let exe_wide: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        SetLastError(ERROR_SUCCESS);
        let result = ShellExecuteW(
            Some(owner),
            w!("runas"),
            PCWSTR(exe_wide.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
        if result.0 as isize > 32 {
            return RelaunchOutcome::Started;
        }
        let err = GetLastError();
        if err == ERROR_CANCELLED || result.0 as isize == 5 {
            return RelaunchOutcome::Cancelled;
        }
        let code = result.0 as isize;
        let os_code = err.0;
        if os_code != 0 {
            RelaunchOutcome::Failed(format!(
                "Could not restart as administrator (ShellExecute code {code}, Windows error {os_code})."
            ))
        } else {
            RelaunchOutcome::Failed(format!(
                "Could not restart as administrator (ShellExecute code {code})."
            ))
        }
    }
}
