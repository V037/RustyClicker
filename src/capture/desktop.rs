//! Captures any part of the whole desktop, across all monitors.

use super::{dxgi::DxgiCapture, screen::GdiCapture, screen::attach_input_desktop};
use crate::core::CoreError;
use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

/// BGRA pixels of a desktop rectangle.
#[derive(Clone, Default)]
pub struct Frame {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub bgra: Vec<u8>,
}

impl Frame {
    pub fn rgb(&self, x: i32, y: i32) -> Option<[u8; 3]> {
        let (x, y) = (x - self.x, y - self.y);
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return None;
        }
        let at = (y as usize * self.w as usize + x as usize) * 4;
        Some([self.bgra[at + 2], self.bgra[at + 1], self.bgra[at]])
    }

    /// Part of the frame as an image; clipped to the frame.
    pub fn crop(&self, x: i32, y: i32, w: i32, h: i32) -> image::RgbaImage {
        let (x0, y0) = ((x - self.x).max(0), (y - self.y).max(0));
        let w = (x - self.x + w).min(self.w as i32) - x0;
        let h = (y - self.y + h).min(self.h as i32) - y0;
        image::RgbaImage::from_fn(w.max(0) as u32, h.max(0) as u32, |cx, cy| {
            let [r, g, b] = self
                .rgb(self.x + x0 + cx as i32, self.y + y0 + cy as i32)
                .unwrap_or_default();
            image::Rgba([r, g, b, 255])
        })
    }
}

struct Desktop {
    monitors: Vec<DxgiCapture>,
    /// After a failure GDI is used for a moment before trying the graphics card again.
    retry_at: Option<Instant>,
    gdi: Option<(i32, i32, GdiCapture)>,
}

/// Shared by all flows: Windows allows one duplication per monitor and process.
static DESKTOP: Mutex<Desktop> = Mutex::new(Desktop {
    monitors: Vec::new(),
    retry_at: None,
    gdi: None,
});

/// The rectangle around all monitors: x, y, width, height.
pub fn desktop_bounds() -> (i32, i32, i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

/// Captures a desktop rectangle, clipped to the desktop. `None` captures everything.
pub fn grab(area: Option<(i32, i32, i32, i32)>) -> Result<Frame, CoreError> {
    attach_input_desktop();
    let all = desktop_bounds();
    let (x, y, w, h) = area.map_or(all, |(x, y, w, h)| {
        let (left, top) = (x.max(all.0), y.max(all.1));
        let (right, bottom) = ((x + w).min(all.0 + all.2), (y + h).min(all.1 + all.3));
        (left, top, right - left, bottom - top)
    });
    if w <= 0 || h <= 0 {
        return Err(CoreError::CaptureScreenSize);
    }
    let mut frame = Frame {
        x,
        y,
        w: w as u32,
        h: h as u32,
        bgra: vec![0; w as usize * h as usize * 4],
    };
    let mut desktop = DESKTOP.lock().unwrap_or_else(PoisonError::into_inner);
    if desktop.duplicate(&mut frame, all) {
        return Ok(frame);
    }
    if !matches!(&desktop.gdi, Some((gw, gh, _)) if (*gw, *gh) == (w, h)) {
        desktop.gdi = Some((w, h, GdiCapture::new(w, h)?));
    }
    let (_, _, gdi) = desktop.gdi.as_mut().expect("just created");
    gdi.capture_bgra(&mut frame.bgra, x, y, w, h)?;
    Ok(frame)
}

impl Desktop {
    /// Captures through the graphics card; `false` if that is not possible right now.
    fn duplicate(&mut self, frame: &mut Frame, all: (i32, i32, i32, i32)) -> bool {
        if self.retry_at.is_some_and(|at| Instant::now() < at) {
            return false;
        }
        let area = (frame.x, frame.y, frame.w, frame.h);
        // Twice: a resolution change or a locked screen makes the old duplication invalid.
        for _ in 0..2 {
            if self.monitors.is_empty() {
                match DxgiCapture::all() {
                    Ok(monitors) => self.monitors = monitors,
                    Err(_) => break,
                }
            }
            // Monitors plugged in or rearranged since.
            let around = self.monitors.iter().map(DxgiCapture::bounds).fold(
                (i32::MAX, i32::MAX, i32::MIN, i32::MIN),
                |(l, t, r, b), (x, y, w, h)| {
                    (l.min(x), t.min(y), r.max(x + w as i32), b.max(y + h as i32))
                },
            );
            if around == (all.0, all.1, all.0 + all.2, all.1 + all.3)
                && self
                    .monitors
                    .iter_mut()
                    .try_for_each(|monitor| monitor.copy_overlap(&mut frame.bgra, area))
                    .is_ok()
            {
                self.retry_at = None;
                return true;
            }
            self.monitors.clear();
        }
        self.retry_at = Some(Instant::now() + Duration::from_secs(3));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grabs_the_desktop_and_parts_of_it() {
        let all = grab(None).unwrap();
        let (x, y, w, h) = desktop_bounds();
        assert_eq!((all.x, all.y, all.w as i32, all.h as i32), (x, y, w, h));
        assert_eq!(all.bgra.len(), (w * h * 4) as usize);

        // Sticking out of the desktop is clipped, not an error.
        let part = grab(Some((x - 50, y + 10, 150, 40))).unwrap();
        assert_eq!((part.x, part.y, part.w, part.h), (x, y + 10, 100, 40));
        assert!(grab(Some((x - 100, y, 50, 50))).is_err());
        let crop = all.crop(x, y + 10, 100, 40);
        assert_eq!(crop.dimensions(), (100, 40));
        assert_eq!(all.crop(x - 5, y, 10, 10).dimensions(), (5, 10));
    }
}
