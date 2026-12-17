//! Engine tests with a fake mouse and screen: no desktop, no real clicks.

use super::*;
use crate::core::CoreError;
use crate::input::{ClickButton, ClickType};
use crate::matching::PreparedTemplate;
use image::{Rgba, RgbaImage};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct MouseLog {
    position: (i32, i32),
    clicks: Vec<((i32, i32), ClickButton, ClickType)>,
    /// After this many clicks, the "user" moves the mouse to (0, 0).
    flee_to_corner_after: Option<usize>,
    fail_click: bool,
}

#[derive(Clone, Default)]
struct FakeMouse(Arc<Mutex<MouseLog>>);

impl FakeMouse {
    fn at(x: i32, y: i32) -> Self {
        let mouse = Self::default();
        mouse.0.lock().unwrap().position = (x, y);
        mouse
    }
    fn log(&self) -> std::sync::MutexGuard<'_, MouseLog> {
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
struct FakeScreen {
    frame: Vec<u8>,
    info: FrameInfo,
    captures: usize,
}

impl Screen for FakeScreen {
    fn capture_gray(&mut self, buffer: &mut Vec<u8>) -> Result<FrameInfo, CoreError> {
        self.captures += 1;
        buffer.clear();
        buffer.extend_from_slice(&self.frame);
        Ok(self.info)
    }
}

fn blank_screen() -> FakeScreen {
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

fn classic(repeat_limit: u64, target_pos: Option<(i32, i32)>) -> Box<dyn Job> {
    Box::new(ClassicJob::new(ClassicSettings {
        delay_ms: 0,
        random_offset_ms: 0,
        button: ClickButton::Right,
        click_type: ClickType::Single,
        repeat_limit,
        target_pos,
    }))
}

fn run(
    job: Box<dyn Job>,
    mouse: &mut FakeMouse,
    screen: &mut FakeScreen,
) -> (StopReason, RunHandle) {
    let handle = RunHandle::new(job.kind());
    let reason = run_blocking(job, &handle, mouse, screen);
    (reason, handle)
}

#[test]
fn classic_stops_exactly_at_repeat_limit() {
    let mut mouse = FakeMouse::at(100, 100);
    let (reason, handle) = run(classic(25, None), &mut mouse, &mut blank_screen());
    assert_eq!(reason, StopReason::Completed);
    assert_eq!(handle.clicks(), 25);
    assert_eq!(mouse.log().clicks.len(), 25);
    assert!(
        mouse
            .log()
            .clicks
            .iter()
            .all(|c| c.0 == (100, 100) && c.1 == ClickButton::Right)
    );
    assert!(!handle.is_running());
    assert_eq!(handle.outcome(), Some(StopReason::Completed));
}

#[test]
fn classic_clicks_at_picked_position() {
    let mut mouse = FakeMouse::at(5, 5);
    let (_, _) = run(
        classic(3, Some((222, 111))),
        &mut mouse,
        &mut blank_screen(),
    );
    assert!(mouse.log().clicks.iter().all(|c| c.0 == (222, 111)));
}

#[test]
fn fail_safe_stops_the_classic_clicker() {
    // Regression: the classic clicker had no fail-safe at all.
    let mut mouse = FakeMouse::at(100, 100);
    mouse.log().flee_to_corner_after = Some(5);
    let (reason, handle) = run(classic(0, None), &mut mouse, &mut blank_screen());
    assert_eq!(reason, StopReason::FailSafe);
    assert_eq!(handle.clicks(), 5);
}

#[test]
fn a_picked_target_in_a_corner_does_not_trip_the_fail_safe() {
    let mut mouse = FakeMouse::at(100, 100);
    let (reason, handle) = run(classic(10, Some((0, 0))), &mut mouse, &mut blank_screen());
    assert_eq!(reason, StopReason::Completed);
    assert_eq!(handle.clicks(), 10);
}

#[test]
fn input_errors_are_reported_not_swallowed() {
    // Regression: the classic clicker stopped silently when SendInput failed.
    let mut mouse = FakeMouse::at(100, 100);
    mouse.log().fail_click = true;
    let (reason, _) = run(classic(0, None), &mut mouse, &mut blank_screen());
    assert!(
        matches!(reason, StopReason::Error(CoreError::InputDelivery { .. })),
        "{reason:?}"
    );
    assert!(reason.describe().contains("error"));
}

#[test]
fn stop_request_ends_a_long_sleep_quickly() {
    let handle = Arc::new(RunHandle::new(JobKind::Classic));
    let job = Box::new(ClassicJob::new(ClassicSettings {
        delay_ms: 60_000,
        random_offset_ms: 0,
        button: ClickButton::Left,
        click_type: ClickType::Single,
        repeat_limit: 0,
        target_pos: None,
    }));
    let thread_handle = Arc::clone(&handle);
    let worker = std::thread::spawn(move || {
        let mut mouse = FakeMouse::at(50, 50);
        run_blocking(job, &thread_handle, &mut mouse, &mut blank_screen())
    });
    std::thread::sleep(Duration::from_millis(50));
    let asked = Instant::now();
    handle.request_stop();
    let reason = worker.join().unwrap();
    assert_eq!(reason, StopReason::Requested);
    assert!(asked.elapsed() < Duration::from_millis(500));
    assert_eq!(handle.clicks(), 1);
}

fn textured_screen(w: u32, h: u32, origin: (i32, i32)) -> FakeScreen {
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

fn template_from(screen: &FakeScreen, x: u32, y: u32, size: u32) -> PreparedTemplate {
    let w = screen.info.width;
    PreparedTemplate::new(RgbaImage::from_fn(size, size, |tx, ty| {
        let g = screen.frame[((y + ty) * w + x + tx) as usize];
        Rgba([g, g, g, 255])
    }))
    .unwrap()
}

#[test]
fn image_job_clicks_template_centers_in_order_in_desktop_coordinates() {
    // Frame sits at desktop (1000, 50), like a secondary monitor.
    let mut screen = textured_screen(300, 200, (1000, 50));
    let first = template_from(&screen, 40, 30, 32);
    let second = template_from(&screen, 200, 120, 32);
    let mut mouse = FakeMouse::at(1100, 100);
    let handle = Arc::new(RunHandle::new(JobKind::Image));
    let job = Box::new(ImageJob {
        templates: vec![first, second],
        confidence: 0.9,
        button: ClickButton::Left,
        live: Arc::new(ImageLiveSettings::new(1, 1)),
    });
    let thread_handle = Arc::clone(&handle);
    let mut thread_mouse = mouse.clone();
    let worker = std::thread::spawn(move || {
        run_blocking(job, &thread_handle, &mut thread_mouse, &mut screen)
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    while handle.clicks() < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    handle.request_stop();
    assert_eq!(worker.join().unwrap(), StopReason::Requested);
    let clicks: Vec<(i32, i32)> = mouse.log().clicks.iter().take(3).map(|c| c.0).collect();
    assert_eq!(clicks, vec![(1056, 96), (1216, 186), (1056, 96)]);
    assert!(handle.scan_ms() > 0.0);
    let _ = &mut mouse;
}

#[test]
fn image_job_checks_fail_safe_while_searching() {
    // Regression: the fail-safe was only checked after a target was found.
    let mut screen = textured_screen(300, 200, (0, 0));
    let absent = PreparedTemplate::new(RgbaImage::from_fn(32, 32, |x, y| {
        Rgba([
            ((x * 37 + y * 11) % 256) as u8,
            (x * 3) as u8,
            (y * 5) as u8,
            255,
        ])
    }))
    .unwrap();
    let mut mouse = FakeMouse::at(0, 0); // user parks the mouse in a corner
    let job = Box::new(ImageJob {
        templates: vec![absent],
        confidence: 0.99,
        button: ClickButton::Left,
        live: Arc::new(ImageLiveSettings::new(1, 1)),
    });
    let handle = RunHandle::new(JobKind::Image);
    let reason = run_blocking(job, &handle, &mut mouse, &mut screen);
    assert_eq!(reason, StopReason::FailSafe);
    assert!(mouse.log().clicks.is_empty());
}

#[test]
fn rng_stays_in_range() {
    let mut rng = FastRng(42);
    for _ in 0..1000 {
        let v = rng.gen_range(-5, 5);
        assert!((-5..=5).contains(&v));
    }
    assert_eq!(rng.gen_range(3, 3), 3);
}

#[test]
fn fail_safe_works_in_corners_of_a_smaller_second_monitor() {
    // (699, 199) is the bottom-right corner of the second monitor, but not a corner of
    // the combined 700x300 desktop rectangle.
    let mouse = FakeMouse::at(500, 100);
    let job = classic(0, None);
    let handle = Arc::new(RunHandle::new(job.kind()));
    let thread_handle = Arc::clone(&handle);
    let mut thread_mouse = mouse.clone();
    let worker = std::thread::spawn(move || {
        run_blocking(job, &thread_handle, &mut thread_mouse, &mut blank_screen())
    });
    while handle.clicks() < 3 {
        std::thread::yield_now();
    }
    mouse.log().position = (699, 199);
    assert_eq!(worker.join().unwrap(), StopReason::FailSafe);
}
