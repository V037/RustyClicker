//! Native file dialogs.
//!
//! These functions never touch `AppState`. Common dialogs run their own message loop,
//! which re-enters the window procedure; calling them while a `&mut AppState` is alive
//! would create a second, aliasing mutable reference. Callers ask for the path first,
//! then apply the result to the state with a fresh borrow.

use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    Win32::{
        Foundation::HWND,
        UI::Controls::Dialogs::{
            GetOpenFileNameW, GetSaveFileNameW, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT,
            OFN_PATHMUSTEXIST, OPENFILENAMEW,
        },
    },
    core::{PCWSTR, PWSTR, w},
};

/// Filter for image files: description and pattern pairs, double-NUL terminated.
pub(crate) const IMAGE_FILTER: PCWSTR =
    w!("Image files\0*.png;*.jpg;*.jpeg;*.bmp\0All files\0*.*\0\0");
/// Filter for behavior-tree JSON documents.
pub(crate) const JSON_FILTER: PCWSTR = w!("JSON Files\0*.json\0All Files\0*.*\0\0");

/// Shows an "Open" dialog. Returns `None` if the user cancels.
pub(crate) fn open_file(owner: HWND, filter: PCWSTR) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32_768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter,
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    unsafe { GetOpenFileNameW(&mut dialog) }
        .as_bool()
        .then(|| path_from_buffer(&buffer))
}

/// Shows a "Save as" dialog. Adds `default_extension` when the user typed none.
pub(crate) fn save_file(owner: HWND, filter: PCWSTR, default_extension: &str) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32_768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter,
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if !unsafe { GetSaveFileNameW(&mut dialog) }.as_bool() {
        return None;
    }
    let mut path = path_from_buffer(&buffer);
    if path.extension().is_none() {
        path.set_extension(default_extension);
    }
    Some(path)
}

fn path_from_buffer(buffer: &[u16]) -> PathBuf {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    PathBuf::from(OsString::from_wide(&buffer[..end]))
}
