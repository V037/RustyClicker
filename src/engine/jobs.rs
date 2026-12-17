//! The built-in jobs: the classic clicker and the image clicker.

use super::runner::{Job, JobContext, JobKind, Step};
use crate::input::{ClickButton, ClickType};
use crate::matching::{PreparedTemplate, SCAN_INTERVAL};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};

/// Small, fast pseudo-random generator (SplitMix64) for delay jitter.
#[derive(Debug)]
pub struct FastRng(pub u64);

impl FastRng {
    pub fn new() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x853c49e6748fea9b);
        Self(seed ^ 0xda942042e4dd58b5)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    /// Uniform integer in `min..=max`.
    pub fn gen_range(&mut self, min: i64, max: i64) -> i64 {
        if min >= max {
            return min;
        }
        let span = (max - min + 1) as u64;
        min + (self.next_u64() % span) as i64
    }
}

impl Default for FastRng {
    fn default() -> Self {
        Self::new()
    }
}

/// Settings for the classic clicker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassicSettings {
    /// Delay between clicks. `0` = as fast as possible.
    pub delay_ms: u64,
    /// Random ± jitter added to every delay.
    pub random_offset_ms: u64,
    pub button: ClickButton,
    pub click_type: ClickType,
    /// Stop after this many clicks. `0` = until stopped.
    pub repeat_limit: u64,
    /// Click here instead of at the current cursor position.
    pub target_pos: Option<(i32, i32)>,
}

/// Clicks repeatedly at the cursor (or a fixed point) with a fixed, optionally jittered delay.
pub struct ClassicJob {
    pub settings: ClassicSettings,
    rng: FastRng,
}

impl ClassicJob {
    pub fn new(settings: ClassicSettings) -> Self {
        Self {
            settings,
            rng: FastRng::new(),
        }
    }

    fn next_delay(&mut self) -> Duration {
        let base = self.settings.delay_ms as i64;
        let jitter = self.settings.random_offset_ms as i64;
        let delay = if jitter > 0 {
            base + self.rng.gen_range(-jitter, jitter)
        } else {
            base
        };
        Duration::from_millis(delay.max(0) as u64)
    }
}

/// Raises the Windows timer resolution to 1 ms while alive, so short sleeps are accurate.
struct TimerResolution;

impl TimerResolution {
    fn new() -> Self {
        unsafe {
            let _ = timeBeginPeriod(1);
        }
        Self
    }
}

impl Drop for TimerResolution {
    fn drop(&mut self) {
        unsafe {
            let _ = timeEndPeriod(1);
        }
    }
}

impl Job for ClassicJob {
    fn kind(&self) -> JobKind {
        JobKind::Classic
    }

    fn run(&mut self, ctx: &mut JobContext<'_>) -> Step {
        let _resolution = TimerResolution::new();
        let s = self.settings;
        loop {
            ctx.click(s.target_pos, s.button, s.click_type)?;
            if s.repeat_limit > 0 && ctx.clicks() >= s.repeat_limit {
                return Ok(());
            }
            let delay = self.next_delay();
            if delay.is_zero() {
                // Uncapped: stay responsive and don't starve the scheduler.
                if ctx.clicks().is_multiple_of(32) {
                    thread::yield_now();
                }
            } else {
                ctx.sleep_precise(delay)?;
            }
        }
    }
}

/// Image-clicker settings the UI may change while a run is in progress.
#[derive(Debug)]
pub struct ImageLiveSettings {
    pub click_delay_ms: AtomicU64,
    pub match_threads: AtomicUsize,
}

impl ImageLiveSettings {
    pub fn new(click_delay_ms: u64, match_threads: usize) -> Self {
        Self {
            click_delay_ms: AtomicU64::new(click_delay_ms),
            match_threads: AtomicUsize::new(match_threads),
        }
    }
}

/// Watches the screen for the templates, in order, and clicks the center of each one
/// when it appears; then moves on to the next template.
pub struct ImageJob {
    pub templates: Vec<PreparedTemplate>,
    pub confidence: f32,
    pub button: ClickButton,
    pub live: Arc<ImageLiveSettings>,
}

impl Job for ImageJob {
    fn kind(&self) -> JobKind {
        JobKind::Image
    }

    fn run(&mut self, ctx: &mut JobContext<'_>) -> Step {
        if self.templates.is_empty() {
            return Ok(());
        }
        let mut next = 0;
        let mut frame = Vec::new();
        loop {
            ctx.checkpoint()?;
            let scan_started = Instant::now();
            let info = ctx.capture_gray(&mut frame)?;
            let found = self.templates[next].find_match_detailed(
                &frame,
                info.width,
                info.height,
                self.confidence,
                Some(ctx.stop_flag()),
                self.live.match_threads.load(Ordering::Acquire),
            )?;
            ctx.record_scan(scan_started.elapsed());

            let delay = match found {
                Some(hit) => {
                    let x = info.origin_x + hit.center_x() as i32;
                    let y = info.origin_y + hit.center_y() as i32;
                    ctx.click(Some((x, y)), self.button, ClickType::Single)?;
                    next = (next + 1) % self.templates.len();
                    Duration::from_millis(self.live.click_delay_ms.load(Ordering::Acquire))
                }
                // Idle rescans: aim for SCAN_INTERVAL between scan starts.
                None => SCAN_INTERVAL
                    .saturating_sub(scan_started.elapsed())
                    .max(Duration::from_millis(5)),
            };
            ctx.sleep(delay)?;
        }
    }
}
