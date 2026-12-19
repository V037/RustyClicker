//! One way to run any automation: a [`Job`] on a background thread, controlled and
//! observed through a shared [`RunHandle`].
//!
//! Everything every job needs lives here exactly once: stopping, interruptible sleep,
//! click counting and clicks-per-second, scan timing, the corner fail-safe, error
//! capture, and notifying the UI when the run ends. A new kind of automation (a
//! behavior-tree program, a recorded macro) is just another `Job`.

use super::io::{FrameInfo, Mouse, Screen, SystemMouse, SystemScreen};
use crate::core::CoreError;
use crate::input::{ClickButton, ClickType};
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Which job a run is executing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobKind {
    Classic,
    Image,
    /// A Logic Builder program.
    Logic,
}

/// Why a run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopReason {
    /// Stop was requested (button, hotkey, window closing).
    Requested,
    /// The job finished on its own, e.g. its click limit was reached.
    Completed,
    /// The mouse was moved into a screen corner.
    FailSafe,
    /// Something failed; the run could not continue.
    Error(CoreError),
}

impl StopReason {
    /// Short, user-facing description.
    pub fn describe(&self) -> String {
        match self {
            Self::Requested => "Stopped".to_owned(),
            Self::Completed => "Finished".to_owned(),
            Self::FailSafe => "Stopped by fail-safe (mouse moved to a screen corner)".to_owned(),
            Self::Error(error) => format!("Stopped by error: {error}"),
        }
    }
}

impl From<CoreError> for StopReason {
    fn from(error: CoreError) -> Self {
        match error {
            CoreError::FailSafeTriggered => Self::FailSafe,
            other => Self::Error(other),
        }
    }
}

/// Result type for job steps: `Err` ends the run with that reason.
pub type Step<T = ()> = Result<T, StopReason>;

/// Shared, thread-safe view of a run. The UI keeps one to stop the run and to show
/// live statistics; the job's thread updates it.
#[derive(Debug)]
pub struct RunHandle {
    kind: JobKind,
    stop: AtomicBool,
    running: AtomicBool,
    clicks: AtomicU64,
    cps: AtomicU64,
    scan_us: AtomicU64,
    /// What the job is doing right now, for display ("Click Image [Slot 2]").
    activity: Mutex<String>,
    outcome: Mutex<Option<StopReason>>,
}

impl RunHandle {
    pub fn new(kind: JobKind) -> Self {
        Self {
            kind,
            stop: AtomicBool::new(false),
            running: AtomicBool::new(true),
            clicks: AtomicU64::new(0),
            cps: AtomicU64::new(0),
            scan_us: AtomicU64::new(0),
            activity: Mutex::new(String::new()),
            outcome: Mutex::new(None),
        }
    }

    pub fn kind(&self) -> JobKind {
        self.kind
    }

    /// Asks the job to stop at its next check (within ~10 ms).
    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub fn clicks(&self) -> u64 {
        self.clicks.load(Ordering::Relaxed)
    }

    pub fn cps(&self) -> u64 {
        self.cps.load(Ordering::Relaxed)
    }

    /// Duration of the last screen scan (capture + match), in milliseconds.
    pub fn scan_ms(&self) -> f64 {
        self.scan_us.load(Ordering::Relaxed) as f64 / 1_000.0
    }

    /// What the job reported it is doing (empty if it does not report).
    pub fn activity(&self) -> String {
        self.activity
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Why the run ended, once it has.
    pub fn outcome(&self) -> Option<StopReason> {
        self.outcome
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn finish(&self, reason: StopReason) {
        *self.outcome.lock().unwrap_or_else(PoisonError::into_inner) = Some(reason);
        self.cps.store(0, Ordering::Relaxed);
        self.running.store(false, Ordering::Release);
    }
}

/// A piece of automation that runs until it finishes, fails, or is stopped.
pub trait Job: Send + 'static {
    fn kind(&self) -> JobKind;
    /// Runs the job. Return `Ok(())` when it completed on its own; return `Err` (usually
    /// through `?` on a [`JobContext`] helper) to end with that reason.
    fn run(&mut self, ctx: &mut JobContext<'_>) -> Step;
}

/// What a job uses to act and to report progress.
pub struct JobContext<'a> {
    handle: &'a RunHandle,
    mouse: &'a mut dyn Mouse,
    screen: &'a mut dyn Screen,
    /// Where we last put the cursor ourselves: a target that happens to sit in a
    /// corner must not trip the fail-safe.
    last_cursor_set: Option<(i32, i32)>,
    clicks: u64,
    cps_window_start: Instant,
    cps_window_clicks: u64,
}

impl<'a> JobContext<'a> {
    pub fn new(
        handle: &'a RunHandle,
        mouse: &'a mut dyn Mouse,
        screen: &'a mut dyn Screen,
    ) -> Self {
        Self {
            handle,
            mouse,
            screen,
            last_cursor_set: None,
            clicks: 0,
            cps_window_start: Instant::now(),
            cps_window_clicks: 0,
        }
    }

    /// Ends the run if a stop was requested or the user moved the mouse to a corner.
    /// Call it at least once per loop iteration.
    pub fn checkpoint(&mut self) -> Step {
        if self.handle.stop_requested() {
            return Err(StopReason::Requested);
        }
        let (x, y) = self.mouse.position()?;
        if self.last_cursor_set != Some((x, y)) && self.mouse.monitor_at(x, y).is_corner(x, y) {
            return Err(StopReason::FailSafe);
        }
        Ok(())
    }

    /// Clicks, optionally moving the cursor to `at` first. Checks stop and fail-safe
    /// before acting, and updates the click count and clicks-per-second.
    pub fn click(
        &mut self,
        at: Option<(i32, i32)>,
        button: ClickButton,
        click_type: ClickType,
    ) -> Step {
        self.checkpoint()?;
        if let Some((x, y)) = at {
            self.mouse.move_to(x, y)?;
            self.last_cursor_set = Some((x, y));
        }
        self.mouse.click(button, click_type)?;
        self.clicks += 1;
        self.cps_window_clicks += 1;
        self.handle.clicks.store(self.clicks, Ordering::Relaxed);
        let elapsed = self.cps_window_start.elapsed();
        if elapsed >= Duration::from_millis(500) {
            let cps = (self.cps_window_clicks as f64 / elapsed.as_secs_f64()).round() as u64;
            self.handle.cps.store(cps, Ordering::Relaxed);
            self.cps_window_start = Instant::now();
            self.cps_window_clicks = 0;
        }
        Ok(())
    }

    /// Clicks performed so far in this run.
    pub fn clicks(&self) -> u64 {
        self.clicks
    }

    /// Captures the screen as grayscale and records how long the scan took so far.
    pub fn capture_gray(&mut self, buffer: &mut Vec<u8>) -> Step<FrameInfo> {
        Ok(self.screen.capture_gray(buffer)?)
    }

    /// Publishes the duration of the last scan (capture + matching).
    pub fn record_scan(&self, duration: Duration) {
        self.handle.scan_us.store(
            u64::try_from(duration.as_micros()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
    }

    /// Publishes what the job is doing, for the UI.
    pub fn set_activity(&self, activity: &str) {
        let mut current = self
            .handle
            .activity
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if *current != activity {
            activity.clone_into(&mut current);
        }
    }

    /// The stop flag, for long operations that poll it themselves (matching).
    pub fn stop_flag(&self) -> &AtomicBool {
        &self.handle.stop
    }

    /// Sleeps in short slices so a stop request is honored within ~10 ms.
    pub fn sleep(&mut self, duration: Duration) -> Step {
        let deadline = Instant::now() + duration;
        loop {
            self.checkpoint()?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            thread::sleep(remaining.min(Duration::from_millis(10)));
        }
    }

    /// Like [`Self::sleep`] but accurate to well under a millisecond (spins for the last
    /// 2 ms). For high-speed clicking; costs some CPU.
    pub fn sleep_precise(&mut self, duration: Duration) -> Step {
        let deadline = Instant::now() + duration;
        let mut since_check = Instant::now();
        self.checkpoint()?;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            if since_check.elapsed() >= Duration::from_millis(10) {
                self.checkpoint()?;
                since_check = Instant::now();
            }
            if remaining >= Duration::from_millis(2) {
                thread::sleep(Duration::from_millis(1));
            } else {
                thread::yield_now();
            }
        }
    }
}

/// Runs `job` on the current thread until it ends, then records the outcome in `handle`.
pub fn run_blocking(
    mut job: Box<dyn Job>,
    handle: &RunHandle,
    mouse: &mut dyn Mouse,
    screen: &mut dyn Screen,
) -> StopReason {
    let reason = {
        let mut ctx = JobContext::new(handle, mouse, screen);
        match job.run(&mut ctx) {
            Ok(()) => StopReason::Completed,
            Err(reason) => reason,
        }
    };
    handle.finish(reason.clone());
    reason
}

/// Starts `job` on a background thread with the real mouse and screen.
///
/// `on_finish` runs on that thread after the outcome is recorded; the GUI uses it to
/// post a message to its window so it reacts immediately instead of polling.
pub fn spawn(
    job: Box<dyn Job>,
    on_finish: impl FnOnce() + Send + 'static,
) -> std::io::Result<Arc<RunHandle>> {
    let handle = Arc::new(RunHandle::new(job.kind()));
    let thread_handle = Arc::clone(&handle);
    let name = match job.kind() {
        JobKind::Classic => "classic-clicker",
        JobKind::Image => "image-clicker",
        JobKind::Logic => "logic-program",
    };
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            let mut mouse = SystemMouse;
            let mut screen = SystemScreen::default();
            run_blocking(job, &thread_handle, &mut mouse, &mut screen);
            on_finish();
        })?;
    Ok(handle)
}
