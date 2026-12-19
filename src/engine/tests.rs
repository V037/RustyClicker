//! Engine tests with a fake mouse and screen: no desktop, no real clicks.

use super::fakes::*;
use super::*;
use crate::core::CoreError;
use crate::input::{ClickButton, ClickType};
use crate::matching::PreparedTemplate;
use image::{Rgba, RgbaImage};
use std::sync::Arc;
use std::time::{Duration, Instant};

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
