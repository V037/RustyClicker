//! Fake mouse and screen for tests: no desktop, no real clicks.

use super::{FrameInfo, Mouse, Rect, Screen};
use crate::core::CoreError;
use crate::input::{ClickButton, ClickType};
use crate::matching::PreparedTemplate;
use image::{Rgba, RgbaImage};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(crate) struct MouseLog {
    pub(crate) position: (i32, i32),
    pub(crate) clicks: Vec<((i32, i32), ClickButton, ClickType)>,
    /// After this many clicks, the "user" moves the mouse to (0, 0).
    pub(crate) flee_to_corner_after: Option<usize>,
    pub(crate) fail_click: bool,
}

#[derive(Clone, Default)]
pub(crate) struct FakeMouse(pub(crate) Arc<Mutex<MouseLog>>);

impl FakeMouse {
    pub(crate) fn at(x: i32, y: i32) -> Self {
        let mouse = Self::default();
        mouse.0.lock().unwrap().position = (x, y);
        mouse
    }
    pub(crate) fn log(&self) -> std::sync::MutexGuard<'_, MouseLog> {
        self.0.lock().unwrap()
    }
}

impl Mouse for FakeMouse {
    fn position(&mut self) -> Result<(i32, i32), CoreError> {
        Ok(self.log().position)
    }
    fn move_to(&mut self, x: i32, y: i32) -> Result<(), CoreError> {
        self.log().position = (x, y);
        Ok(())
    }
    fn click(&mut self, button: ClickButton, click_type: ClickType) -> Result<(), CoreError> {
        let mut log = self.log();
        if log.fail_click {
            return Err(CoreError::InputDelivery {
                inserted: 1,
                expected: 2,
                release_failed: false,
                os_error: None,
            });
        }
        let at = log.position;
        log.clicks.push((at, button, click_type));
        if log.flee_to_corner_after == Some(log.clicks.len()) {
            log.position = (0, 0);
        }
        Ok(())
    }
    fn monitor_at(&mut self, x: i32, _y: i32) -> Rect {
        // Two monitors side by side: 400x300 at (0,0) and 300x200 at (400,0).
        if x < 400 {
            Rect::new(0, 0, 400, 300)
        } else {
            Rect::new(400, 0, 300, 200)
        }
    }
}

/// A fixed grayscale frame, placed at a desktop offset.
pub(crate) struct FakeScreen {
    pub(crate) frame: Vec<u8>,
    pub(crate) info: FrameInfo,
    pub(crate) captures: usize,
}

impl Screen for FakeScreen {
    fn capture_gray(&mut self, buffer: &mut Vec<u8>) -> Result<FrameInfo, CoreError> {
        self.captures += 1;
        buffer.clear();
        buffer.extend_from_slice(&self.frame);
        Ok(self.info)
    }
}

pub(crate) fn blank_screen() -> FakeScreen {
    FakeScreen {
        frame: vec![0; 400 * 300],
        info: FrameInfo {
            width: 400,
            height: 300,
            origin_x: 0,
            origin_y: 0,
        },
        captures: 0,
    }
}

pub(crate) fn textured_screen(w: u32, h: u32, origin: (i32, i32)) -> FakeScreen {
    let mut state = 7u64;
    let frame = (0..w * h)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 56) as u8
        })
        .collect();
    FakeScreen {
        frame,
        info: FrameInfo {
            width: w,
            height: h,
            origin_x: origin.0,
            origin_y: origin.1,
        },
        captures: 0,
    }
}

pub(crate) fn template_from(screen: &FakeScreen, x: u32, y: u32, size: u32) -> PreparedTemplate {
    let w = screen.info.width;
    PreparedTemplate::new(RgbaImage::from_fn(size, size, |tx, ty| {
        let g = screen.frame[((y + ty) * w + x + tx) as usize];
        Rgba([g, g, g, 255])
    }))
    .unwrap()
}
