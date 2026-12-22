//! Keyboard keys: names, and combinations like `Ctrl+Shift+S`.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

pub const VK_SHIFT: u16 = 0x10;
pub const VK_CTRL: u16 = 0x11;
pub const VK_ALT: u16 = 0x12;
pub const VK_WIN: u16 = 0x5B;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_ENTER: u16 = 0x0D;
pub const VK_TAB: u16 = 0x09;

/// Named keys. The first name of a code is the one shown.
const NAMES: &[(u16, &str)] = &[
    (0x0D, "Enter"),
    (0x0D, "Return"),
    (0x1B, "Esc"),
    (0x1B, "Escape"),
    (0x09, "Tab"),
    (0x20, "Space"),
    (0x08, "Backspace"),
    (0x2E, "Delete"),
    (0x2E, "Del"),
    (0x2D, "Insert"),
    (0x24, "Home"),
    (0x23, "End"),
    (0x21, "Page Up"),
    (0x21, "PgUp"),
    (0x22, "Page Down"),
    (0x22, "PgDn"),
    (0x26, "Up"),
    (0x28, "Down"),
    (0x25, "Left"),
    (0x27, "Right"),
    (0x14, "Caps Lock"),
    (0x90, "Num Lock"),
    (0x91, "Scroll Lock"),
    (0x2C, "Print Screen"),
    (0x13, "Pause"),
    (0x5D, "Menu"),
    (0x10, "Shift"),
    (0x11, "Ctrl"),
    (0x12, "Alt"),
    (0x5B, "Win"),
    (0x6A, "Num *"),
    (0x6B, "Num +"),
    (0x6D, "Num -"),
    (0x6E, "Num ."),
    (0x6F, "Num /"),
    (0xAD, "Mute"),
    (0xAE, "Volume Down"),
    (0xAF, "Volume Up"),
    (0xB0, "Next Track"),
    (0xB1, "Previous Track"),
    (0xB2, "Stop Media"),
    (0xB3, "Play/Pause"),
    (0x05, "Mouse 4"),
    (0x06, "Mouse 5"),
    (0x04, "Middle Mouse"),
    (0x01, "Left Mouse"),
    (0x02, "Right Mouse"),
    (0xBA, ";"),
    (0xBB, "="),
    (0xBB, "+"),
    (0xBC, ","),
    (0xBD, "-"),
    (0xBE, "."),
    (0xBF, "/"),
    (0xC0, "`"),
    (0xDB, "["),
    (0xDC, "\\"),
    (0xDD, "]"),
    (0xDE, "'"),
    (0xE2, "<"),
];

/// Keys with a name of their own, for menus.
pub fn named_keys() -> impl Iterator<Item = (u16, &'static str)> {
    let mut last = 0;
    NAMES
        .iter()
        .copied()
        .filter(move |(vk, _)| std::mem::replace(&mut last, *vk) != *vk)
}

pub fn key_name(vk: u16) -> String {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => NAMES
            .iter()
            .find(|(code, _)| *code == vk)
            .map_or_else(|| format!("Key {vk}"), |(_, name)| (*name).to_owned()),
    }
}

pub fn key_from_name(name: &str) -> Option<u16> {
    let name = name.trim();
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c.is_ascii_alphanumeric()
    {
        return Some(c.to_ascii_uppercase() as u16);
    }
    let lower = name.to_lowercase();
    if let Some(n) = lower.strip_prefix('f').and_then(|n| n.parse::<u16>().ok())
        && (1..=24).contains(&n)
    {
        return Some(0x6F + n);
    }
    if let Some(n) = lower
        .strip_prefix("num ")
        .and_then(|n| n.parse::<u16>().ok())
        && n <= 9
    {
        return Some(0x60 + n);
    }
    if let Some(n) = lower
        .strip_prefix("key ")
        .and_then(|n| n.parse::<u16>().ok())
        && (1..255).contains(&n)
    {
        return Some(n);
    }
    let squash = |s: &str| s.to_lowercase().replace(' ', "");
    NAMES
        .iter()
        .find(|(_, known)| squash(known) == squash(name))
        .map(|(code, _)| *code)
}

/// Codes of the left/right variants and the generic modifier.
pub fn modifier_of(vk: u16) -> Option<u16> {
    match vk {
        0x10 | 0xA0 | 0xA1 => Some(VK_SHIFT),
        0x11 | 0xA2 | 0xA3 => Some(VK_CTRL),
        0x12 | 0xA4 | 0xA5 => Some(VK_ALT),
        0x5B | 0x5C => Some(VK_WIN),
        _ => None,
    }
}

/// Keys that need the "extended" flag so Windows does not take them for numpad keys.
pub fn is_extended(vk: u16) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2C..=0x2E | 0x5B..=0x5D | 0x6F | 0x90 | 0xA3 | 0xA5 | 0xAD..=0xB3)
}

/// A key with modifiers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// The main key; a lone modifier ("Shift") is stored here. 0 = not set.
    pub vk: u16,
}

impl Combo {
    pub const fn key(vk: u16) -> Self {
        Self {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            vk,
        }
    }

    pub fn is_set(&self) -> bool {
        self.vk != 0
    }

    /// The modifier key codes, in the order they are pressed.
    pub fn modifiers(&self) -> Vec<u16> {
        [
            (self.ctrl, VK_CTRL),
            (self.alt, VK_ALT),
            (self.shift, VK_SHIFT),
            (self.win, VK_WIN),
        ]
        .into_iter()
        .filter_map(|(on, vk)| on.then_some(vk))
        .collect()
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut combo = Self::default();
        let text = text.trim();
        // A plus at the very end is a key ("Ctrl++", "Num +"), not a separator.
        let body = text.char_indices().last().map_or("", |(i, _)| &text[..i]);
        let (head, last) = body
            .rfind('+')
            .map_or(("", text), |i| (&text[..i], &text[i + 1..]));
        for part in head.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_lowercase().as_str() {
                "ctrl" | "control" | "strg" => combo.ctrl = true,
                "alt" => combo.alt = true,
                "shift" => combo.shift = true,
                "win" | "windows" | "cmd" => combo.win = true,
                _ => return None,
            }
        }
        combo.vk = key_from_name(last)?;
        Some(combo)
    }
}

impl fmt::Display for Combo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.vk == 0 {
            return Ok(());
        }
        for modifier in self.modifiers() {
            write!(f, "{}+", key_name(modifier))?;
        }
        f.write_str(&key_name(self.vk))
    }
}

impl Serialize for Combo {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Combo {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // An unreadable key becomes "not set" instead of losing the whole file.
        Ok(Self::parse(&String::deserialize(d)?).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combos_round_trip() {
        for text in [
            "Ctrl+Shift+S",
            "F6",
            "Alt+F4",
            "Win+D",
            "Ctrl+Num +",
            "Page Up",
            "Ctrl+-",
            "Shift",
            "Key 200",
            "Num 5",
        ] {
            let combo = Combo::parse(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(combo.to_string(), text);
        }
        assert_eq!(Combo::parse("control + a").unwrap().to_string(), "Ctrl+A");
        assert_eq!(Combo::parse("Ctrl++").unwrap().to_string(), "Ctrl+=");
        assert_eq!(Combo::parse("nope"), None);
        assert_eq!(Combo::parse("Foo+A"), None);
        assert_eq!(Combo::parse(""), None);
        assert!(!Combo::default().is_set());
    }

    #[test]
    fn every_key_name_parses_back() {
        for vk in 1..=254u16 {
            assert_eq!(key_from_name(&key_name(vk)), Some(vk), "{}", key_name(vk));
        }
    }
}
