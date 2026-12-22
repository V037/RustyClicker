//! Text on the clipboard.

use crate::run::Res;
use std::time::Duration;
use windows::Win32::{
    Foundation::{GlobalFree, HANDLE, HGLOBAL},
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable,
            OpenClipboard, SetClipboardData,
        },
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
        Ole::CF_UNICODETEXT,
    },
};

struct Open;

impl Open {
    /// Another program may be using the clipboard for a moment.
    fn new() -> Res<Self> {
        for _ in 0..25 {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Self);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err("Another program is blocking the clipboard".to_owned())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

/// The copied text; empty if something else is on the clipboard.
pub fn get() -> Res<String> {
    let format = u32::from(CF_UNICODETEXT.0);
    if unsafe { IsClipboardFormatAvailable(format) }.is_err() {
        return Ok(String::new());
    }
    let _open = Open::new()?;
    unsafe {
        let handle =
            GetClipboardData(format).map_err(|e| format!("Could not read the clipboard: {e}"))?;
        let memory = HGLOBAL(handle.0);
        let data = GlobalLock(memory).cast::<u16>();
        if data.is_null() {
            return Ok(String::new());
        }
        // SAFETY: the block holds GlobalSize bytes; the text ends at the first zero.
        let units = std::slice::from_raw_parts(data, GlobalSize(memory) / 2);
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        let text = String::from_utf16_lossy(&units[..end]);
        let _ = GlobalUnlock(memory);
        Ok(text)
    }
}

pub fn set(text: &str) -> Res {
    let units = super::wide(text);
    let _open = Open::new()?;
    let failed = |e| format!("Could not write to the clipboard: {e}");
    unsafe {
        EmptyClipboard().map_err(failed)?;
        let memory = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2).map_err(failed)?;
        let data = GlobalLock(memory).cast::<u16>();
        if data.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err("Not enough memory for the clipboard".to_owned());
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), data, units.len());
        let _ = GlobalUnlock(memory);
        // On success the clipboard owns the memory.
        if let Err(e) = SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(failed(e));
        }
    }
    Ok(())
}
