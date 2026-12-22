//! What an automation can do to the computer.

use crate::{
    flow::{Area, Button, Sound, WindowOp},
    matching::PreparedTemplate,
};
use std::sync::atomic::AtomicBool;

/// Errors are sentences for the user.
pub type Res<T = ()> = Result<T, String>;

/// A rectangle in desktop pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let w = (self.x + self.w).min(other.x + other.w) - x;
        let h = (self.y + self.h).min(other.y + other.h) - y;
        (w > 0 && h > 0).then_some(Self { x, y, w, h })
    }

    pub fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
}

/// A picture ready to be searched for.
pub struct Picture {
    pub name: String,
    pub template: PreparedTemplate,
    /// RGB, for the optional color check.
    pub rgb: Vec<u8>,
}

impl Picture {
    pub fn new(name: &str, png: &[u8]) -> Res<Self> {
        let image = image::load_from_memory(png)
            .map_err(|_| format!("The image \"{name}\" is damaged. Capture it again."))?
            .to_rgba8();
        let rgb = image.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
        let template = PreparedTemplate::new(image).map_err(|e| e.to_string())?;
        if !template.is_valid() {
            return Err(format!(
                "The image \"{name}\" is one flat color, so it cannot be recognized. \
                 Capture a part with some detail."
            ));
        }
        Ok(Self {
            name: name.to_owned(),
            template,
            rgb,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub rect: Rect,
    pub score: f32,
}

/// A word on the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowInfo {
    /// Native handle.
    pub id: isize,
    pub title: String,
    /// Program file name, like `chrome.exe`.
    pub program: String,
    pub active: bool,
}

impl WindowInfo {
    /// Does the title or program name contain this text? Ignores upper/lower case.
    pub fn matches(&self, needle: &str) -> bool {
        let needle = needle.trim().to_lowercase();
        !needle.is_empty()
            && (self.title.to_lowercase().contains(&needle)
                || self.program.to_lowercase().contains(&needle))
    }
}

pub trait Host: Send {
    // Mouse and keyboard
    fn cursor(&mut self) -> Res<(i32, i32)>;
    fn move_to(&mut self, x: i32, y: i32) -> Res;
    fn button(&mut self, button: Button, down: bool) -> Res;
    fn scroll(&mut self, notches: i32, sideways: bool) -> Res;
    fn key(&mut self, vk: u16, down: bool) -> Res;
    fn type_char(&mut self, c: char) -> Res;
    fn key_held(&mut self, vk: u16) -> bool;
    /// Is this one of the corner pixels of a monitor?
    fn is_corner(&mut self, x: i32, y: i32) -> bool;

    // Screen
    /// The best places that score above `strict`, best first. With `all` unset at most one.
    fn find_image(
        &mut self,
        picture: &Picture,
        strict: f32,
        color: bool,
        area: Area,
        all: bool,
        stop: &AtomicBool,
    ) -> Res<Vec<Hit>>;
    fn read_text(&mut self, area: Area) -> Res<(String, Vec<Word>)>;
    fn pixel(&mut self, x: i32, y: i32) -> Res<[u8; 3]>;
    fn find_color(&mut self, rgb: [u8; 3], tolerance: u8, area: Area) -> Res<Option<(i32, i32)>>;
    fn screenshot(&mut self, area: Area, path: &str) -> Res;

    // Windows
    fn windows(&mut self) -> Vec<WindowInfo>;
    fn active_window(&mut self) -> Option<(WindowInfo, Rect)>;
    fn window_op(&mut self, id: isize, op: WindowOp) -> Res;

    // The rest of the computer
    fn clipboard(&mut self) -> Res<String>;
    fn set_clipboard(&mut self, text: &str) -> Res;
    fn open(&mut self, what: &str, args: &str) -> Res;
    /// Runs a command line and returns what it printed.
    fn command(&mut self, command: &str, stop: &AtomicBool) -> Res<String>;
    /// Status code and reply.
    fn http(&mut self, method: &str, url: &str, body: &str) -> Res<(u16, String)>;
    fn notify(&mut self, title: &str, text: &str);
    fn sound(&mut self, sound: Sound);
}
