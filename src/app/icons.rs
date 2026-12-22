//! Code points of the icon font that ships with Windows (Segoe Fluent Icons).

use crate::flow::{Action, Target, When};

pub const ADD: &str = "\u{E710}";
pub const CANCEL: &str = "\u{E711}";
pub const MORE: &str = "\u{E712}";
pub const SETTINGS: &str = "\u{E713}";
pub const STOP: &str = "\u{E71A}";
pub const SEARCH: &str = "\u{E721}";
pub const CAMERA: &str = "\u{E722}";
pub const EDIT: &str = "\u{E70F}";
pub const DOWN: &str = "\u{E70D}";
pub const RIGHT: &str = "\u{E76C}";
pub const CHECK: &str = "\u{E73E}";
pub const DELETE: &str = "\u{E74D}";
pub const PLAY: &str = "\u{E768}";
pub const PAUSE: &str = "\u{E769}";
pub const NEXT: &str = "\u{E893}";
pub const RECORD: &str = "\u{E7C8}";
pub const UNDO: &str = "\u{E7A7}";
pub const REDO: &str = "\u{E7A6}";
pub const COPY: &str = "\u{E8C8}";
pub const CUT: &str = "\u{E8C6}";
pub const PASTE: &str = "\u{E77F}";
pub const WARNING: &str = "\u{E7BA}";
pub const ERROR: &str = "\u{E783}";
pub const FOLDER: &str = "\u{E8B7}";
pub const IMPORT: &str = "\u{E8B5}";
pub const EXPORT: &str = "\u{EDE1}";
pub const TARGET: &str = "\u{E81D}";
pub const CROP: &str = "\u{E7A8}";
pub const MOUSE: &str = "\u{E962}";
pub const KEYBOARD: &str = "\u{E765}";
pub const SHIELD: &str = "\u{EA18}";
pub const PICTURE: &str = "\u{E91B}";
pub const VARIABLE: &str = "\u{E943}";
pub const FLOW: &str = "\u{E9D5}";
pub const LINK: &str = "\u{E71B}";
pub const IF: &str = "\u{F003}";
pub const CLOCK: &str = "\u{E916}";

pub fn of_action(action: &Action) -> &'static str {
    match action {
        Action::Click {
            target: Target::Image { .. },
            ..
        } => PICTURE,
        Action::Click {
            target: Target::Text { .. },
            ..
        } => "\u{E8D3}",
        Action::Click { .. } => MOUSE,
        Action::Move { .. } => "\u{E7C9}",
        Action::Drag { .. } => "\u{E7C2}",
        Action::Scroll { .. } => "\u{EC8F}",
        Action::Type { .. } => "\u{E8D2}",
        Action::Keys { .. } => KEYBOARD,
        Action::Wait { .. } => CLOCK,
        Action::WaitUntil { .. } => "\u{E890}",
        Action::If { .. } => IF,
        Action::Repeat { .. } => "\u{E8EE}",
        Action::While { .. } => "\u{E895}",
        Action::ForEach { .. } => "\u{E8FD}",
        Action::Group { .. } => FOLDER,
        Action::Break => "\u{E7E8}",
        Action::Continue => NEXT,
        Action::Stop { .. } => STOP,
        Action::Call { .. } => LINK,
        Action::Comment { .. } => "\u{E90A}",
        Action::Set { .. } => VARIABLE,
        Action::ReadText { .. } => "\u{E8C1}",
        Action::ReadColor { .. } => "\u{EF3C}",
        Action::Ask { .. } => "\u{E897}",
        Action::GetClipboard { .. } => PASTE,
        Action::SetClipboard { .. } => COPY,
        Action::ReadFile { .. } => "\u{E8E5}",
        Action::WriteFile { .. } => "\u{E74E}",
        Action::Open { .. } => "\u{E8A7}",
        Action::Window { .. } => "\u{E737}",
        Action::Command { .. } => "\u{E756}",
        Action::Http { .. } => "\u{E774}",
        Action::Screenshot { .. } => CAMERA,
        Action::Tell { .. } => "\u{EA8F}",
        Action::PlaySound { .. } => "\u{E767}",
    }
}

pub fn of_trigger(when: &When) -> &'static str {
    match when {
        When::Hotkey { .. } => KEYBOARD,
        When::Every { .. } => "\u{E823}",
        When::Daily { .. } => "\u{E787}",
        When::WindowOpens { .. } => "\u{E737}",
        When::ClipboardChanges => PASTE,
        When::AppStarts => PLAY,
    }
}
