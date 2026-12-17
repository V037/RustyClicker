//! The only two things a job touches in the outside world: the mouse and the screen.
//!
//! Jobs talk to these traits instead of calling Windows directly, so they can be unit
//! tested with fakes (see `engine::tests`) and new back ends (a recorded screen, a
//! sandboxed input driver) can be dropped in without changing any job.

use crate::capture::{ScreenCapture, capture_screen};
use crate::core::CoreError;
use crate::input::{ClickButton, ClickType, send_mouse_click_type};
use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    UI::WindowsAndMessaging::{
        GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN, SetCursorPos,
    },
};

/// A rectangle in desktop coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// True when `(px, py)` is one of the four corner pixels.
    pub fn is_corner(&self, px: i32, py: i32) -> bool {
        let right = self.x + self.width - 1;
        let bottom = self.y + self.height - 1;
        (px == self.x || px == right) && (py == self.y || py == bottom)
    }
}

/// Mouse input.
pub trait Mouse: Send {
    fn position(&mut self) -> Result<(i32, i32), CoreError>;
    fn move_to(&mut self, x: i32, y: i32) -> Result<(), CoreError>;
    /// Clicks at the current position.
    fn click(&mut self, button: ClickButton, click_type: ClickType) -> Result<(), CoreError>;
    /// The monitor containing (or nearest to) `(x, y)`, used for the corner fail-safe.
    /// Per monitor, because with mixed sizes or offsets some corners of the combined
    /// desktop rectangle are off-screen and could never be reached.
    fn monitor_at(&mut self, x: i32, y: i32) -> Rect;
}

/// One captured grayscale frame's geometry. Pixels are in the caller's buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameInfo {
    pub width: u32,
    pub height: u32,
    /// Desktop position of the frame's top-left pixel.
    pub origin_x: i32,
    pub origin_y: i32,
}

/// Screen capture.
pub trait Screen: Send {
    /// Captures the screen as 8-bit grayscale into `buffer` (width × height bytes).
    fn capture_gray(&mut self, buffer: &mut Vec<u8>) -> Result<FrameInfo, CoreError>;
}

/// The real mouse, through `SendInput`.
#[derive(Default)]
pub struct SystemMouse;

impl Mouse for SystemMouse {
    fn position(&mut self) -> Result<(i32, i32), CoreError> {
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point) }.map_err(|_| CoreError::CursorPosition)?;
        Ok((point.x, point.y))
    }

    fn move_to(&mut self, x: i32, y: i32) -> Result<(), CoreError> {
        unsafe { SetCursorPos(x, y) }.map_err(|_| CoreError::CursorMove)
    }

    fn click(&mut self, button: ClickButton, click_type: ClickType) -> Result<(), CoreError> {
        send_mouse_click_type(button, click_type, None)
    }

    fn monitor_at(&mut self, x: i32, y: i32) -> Rect {
        unsafe {
            let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let r = info.rcMonitor;
                Rect::new(r.left, r.top, r.right - r.left, r.bottom - r.top)
            } else {
                Rect::new(
                    GetSystemMetrics(SM_XVIRTUALSCREEN),
                    GetSystemMetrics(SM_YVIRTUALSCREEN),
                    GetSystemMetrics(SM_CXVIRTUALSCREEN),
                    GetSystemMetrics(SM_CYVIRTUALSCREEN),
                )
            }
        }
    }
}

/// The real screen: DXGI desktop duplication with GDI fallback. Keeps GPU resources
/// alive between captures.
#[derive(Default)]
pub struct SystemScreen {
    capture: Option<ScreenCapture>,
}

impl Screen for SystemScreen {
    fn capture_gray(&mut self, buffer: &mut Vec<u8>) -> Result<FrameInfo, CoreError> {
        let (width, height, origin_x, origin_y) = capture_screen(&mut self.capture, buffer)
            .map_err(|error| match error {
                CoreError::ScreenCapture(_) => error,
                other => CoreError::ScreenCapture(Box::new(other)),
            })?;
        Ok(FrameInfo {
            width,
            height,
            origin_x,
            origin_y,
        })
    }
}
