//! GUI-side helpers around the user configuration. The configuration itself (types,
//! defaults, file format, migration) lives in `crate::config`.

use super::state::AppState;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_ICONWARNING};

pub(crate) use crate::config::{ClassicalLocationMode, ClassicalRepeatMode, Theme};

pub(crate) fn vk_to_string(vk: u32) -> String {
    match vk {
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        0x30..=0x39 => format!("{}", (vk as u8) as char),
        0x41..=0x5A => format!("{}", (vk as u8) as char),
        0x20 => "Space".to_owned(),
        0x0D => "Enter".to_owned(),
        0x09 => "Tab".to_owned(),
        0x1B => "Esc".to_owned(),
        0x2E => "Del".to_owned(),
        0x2D => "Ins".to_owned(),
        0x24 => "Home".to_owned(),
        0x23 => "End".to_owned(),
        0x21 => "PgUp".to_owned(),
        0x22 => "PgDn".to_owned(),
        0x25 => "Left".to_owned(),
        0x26 => "Up".to_owned(),
        0x27 => "Right".to_owned(),
        0x28 => "Down".to_owned(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        _ => {
            unsafe {
                let scan_code = windows::Win32::UI::Input::KeyboardAndMouse::MapVirtualKeyW(
                    vk,
                    windows::Win32::UI::Input::KeyboardAndMouse::MAPVK_VK_TO_VSC,
                );
                if scan_code != 0 {
                    let mut buf = [0u16; 64];
                    let len = windows::Win32::UI::Input::KeyboardAndMouse::GetKeyNameTextW(
                        (scan_code << 16) as i32,
                        &mut buf,
                    );
                    if len > 0 {
                        return String::from_utf16_lossy(&buf[..len as usize]);
                    }
                }
            }
            format!("0x{:X}", vk)
        }
    }
}

pub(crate) const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    red as u32 | (green as u32) << 8 | (blue as u32) << 16
}

pub(crate) const fn darken(color: u32) -> u32 {
    let red = (color & 0xff) * 3 / 4;
    let green = ((color >> 8) & 0xff) * 3 / 4;
    let blue = ((color >> 16) & 0xff) * 3 / 4;
    red | green << 8 | blue << 16
}

impl AppState {
    /// Loads the configuration from disk (migrating old files) into `self.config`.
    pub(super) fn load_preferences(&mut self) {
        let outcome = crate::config::load(self.config_path.as_deref());
        self.config = outcome.config;
        for warning in &outcome.warnings {
            self.show_message(warning, MB_ICONWARNING);
        }
        if outcome.needs_save {
            self.save_preferences();
        }
    }

    /// Saves `self.config`. Called after every settings change.
    pub(super) fn save_preferences(&self) {
        let Some(path) = &self.config_path else {
            return; // already reported once at load time
        };
        if let Err(error) = crate::config::save(&self.config, path) {
            self.show_message(&error, MB_ICONERROR);
        }
    }
}
