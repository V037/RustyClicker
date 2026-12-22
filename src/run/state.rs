//! The shared view of one run: the interface reads it, the run's thread writes it.

use crate::{expr::Value, flow::StepId};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// Why a run ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// It reached the end (or a "stop the flow" step, with its message).
    Finished(String),
    Stopped,
    /// The mouse was pushed into a screen corner.
    Corner,
    Failed {
        step: Option<StepId>,
        message: String,
    },
}

impl Outcome {
    pub fn describe(&self) -> String {
        match self {
            Self::Finished(message) if message.is_empty() => "Finished".to_owned(),
            Self::Finished(message) => format!("Finished: {message}"),
            Self::Stopped => "Stopped".to_owned(),
            Self::Corner => "Stopped: you moved the mouse into a screen corner".to_owned(),
            Self::Failed { message, .. } => message.clone(),
        }
    }
}

/// What happened to a step so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mark {
    pub runs: u32,
    pub failed: bool,
}

#[derive(Debug, Default)]
struct Inner {
    current: Option<StepId>,
    marks: HashMap<StepId, Mark>,
    vars: BTreeMap<String, Value>,
    outcome: Option<Outcome>,
    ended: Option<Duration>,
}

#[derive(Debug)]
pub struct RunState {
    /// The flow's id; empty for the quick clicker.
    pub flow: String,
    pub name: String,
    pub started: Instant,
    stop: AtomicBool,
    paused: AtomicBool,
    /// While paused: let one step through.
    single: AtomicBool,
    clicks: AtomicU64,
    /// Clicks per second, times ten.
    rate: AtomicU64,
    inner: Mutex<Inner>,
}

impl RunState {
    pub fn new(flow: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            flow: flow.into(),
            name: name.into(),
            started: Instant::now(),
            stop: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            single: AtomicBool::new(false),
            clicks: AtomicU64::new(0),
            rate: AtomicU64::new(0),
            inner: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::Release);
    }
    pub fn stop_flag(&self) -> &AtomicBool {
        &self.stop
    }
    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }
    pub fn paused(&self) -> bool {
        self.paused.load(Ordering::Acquire)
    }
    /// Runs one step of a paused flow.
    pub fn step_once(&self) {
        self.paused.store(true, Ordering::Release);
        self.single.store(true, Ordering::Release);
    }
    pub(super) fn take_single(&self) -> bool {
        self.single.swap(false, Ordering::AcqRel)
    }

    pub fn clicks(&self) -> u64 {
        self.clicks.load(Ordering::Relaxed)
    }
    pub fn rate(&self) -> f64 {
        self.rate.load(Ordering::Relaxed) as f64 / 10.0
    }
    pub(super) fn set_clicks(&self, clicks: u64, rate: Option<f64>) {
        self.clicks.store(clicks, Ordering::Relaxed);
        if let Some(rate) = rate {
            self.rate
                .store((rate * 10.0).round() as u64, Ordering::Relaxed);
        }
    }

    pub fn current(&self) -> Option<StepId> {
        self.lock().current
    }
    pub(super) fn set_current(&self, step: StepId) {
        self.lock().current = Some(step);
    }
    pub fn mark(&self, step: StepId) -> Option<Mark> {
        self.lock().marks.get(&step).copied()
    }
    pub(super) fn add_mark(&self, step: StepId, failed: bool) {
        let mut inner = self.lock();
        let mark = inner.marks.entry(step).or_default();
        mark.runs = mark.runs.saturating_add(1);
        mark.failed = failed;
    }

    pub fn vars(&self) -> Vec<(String, Value)> {
        self.lock()
            .vars
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
    pub(super) fn set_var(&self, name: &str, value: Value) {
        self.lock().vars.insert(name.to_owned(), value);
    }

    pub fn elapsed(&self) -> Duration {
        self.lock().ended.unwrap_or_else(|| self.started.elapsed())
    }
    pub fn outcome(&self) -> Option<Outcome> {
        self.lock().outcome.clone()
    }
    pub fn running(&self) -> bool {
        self.lock().outcome.is_none()
    }
    /// For a flow with mistakes: it never ran, but shows what is wrong.
    pub fn fail_before_start(&self, step: StepId, message: String) {
        self.add_mark(step, true);
        self.finish(Outcome::Failed {
            step: Some(step),
            message,
        });
    }
    pub(super) fn finish(&self, outcome: Outcome) {
        let mut inner = self.lock();
        inner.ended = Some(self.started.elapsed());
        inner.current = None;
        inner.outcome = Some(outcome);
    }
}
