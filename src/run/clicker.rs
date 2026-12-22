//! The quick clicker: one button or key, over and over, as fast and as precisely as asked.

use super::{Host, Outcome, Res, RunState};
use crate::{expr::random_between, flow::Button, keys::Combo};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickWhat {
    Mouse { button: Button, double: bool },
    Key(Combo),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickMode {
    /// The hotkey starts and stops it.
    #[default]
    Toggle,
    /// It clicks only while the hotkey is held.
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClickerConfig {
    pub what: ClickWhat,
    /// Milliseconds between clicks; 0 = as fast as possible.
    pub interval_ms: f64,
    /// Up to this many milliseconds more or less, at random.
    pub jitter_ms: f64,
    pub mode: ClickMode,
    pub hotkey: Combo,
    /// Stop after this many clicks; 0 = no limit.
    pub limit: u64,
    /// Click here instead of at the mouse.
    pub at: Option<(i32, i32)>,
    /// Click up to this many pixels around the point.
    pub scatter: i32,
}

impl Default for ClickerConfig {
    fn default() -> Self {
        Self {
            what: ClickWhat::Mouse {
                button: Button::Left,
                double: false,
            },
            interval_ms: 100.0,
            jitter_ms: 0.0,
            mode: ClickMode::Toggle,
            hotkey: Combo::key(0x75), // F6
            limit: 0,
            at: None,
            scatter: 0,
        }
    }
}

impl ClickerConfig {
    /// Forces hand-edited values into range.
    pub fn normalize(&mut self) {
        let fix = |v: f64, max: f64| {
            if v.is_finite() {
                v.clamp(0.0, max)
            } else {
                0.0
            }
        };
        self.interval_ms = fix(self.interval_ms, 86_400_000.0);
        self.jitter_ms = fix(self.jitter_ms, 3_600_000.0);
        self.scatter = self.scatter.clamp(0, 500);
    }
}

fn press(host: &mut dyn Host, what: ClickWhat) -> Res {
    match what {
        ClickWhat::Mouse { button, double } => {
            for i in 0..=u8::from(double) {
                if i > 0 {
                    std::thread::sleep(Duration::from_millis(15));
                }
                host.button(button, true)?;
                host.button(button, false)?;
            }
        }
        ClickWhat::Key(combo) => {
            let modifiers = combo.modifiers();
            let mut result = Ok(());
            for &vk in &modifiers {
                result = result.and_then(|()| host.key(vk, true));
            }
            result = result
                .and_then(|()| host.key(combo.vk, true))
                .and_then(|()| host.key(combo.vk, false));
            // Never leave Ctrl or Alt stuck down.
            for &vk in modifiers.iter().rev() {
                result = result.and(host.key(vk, false));
            }
            result?;
        }
    }
    Ok(())
}

/// Clicks until told to stop. Records the outcome in `state`.
pub fn run_clicker(
    config: &ClickerConfig,
    state: &RunState,
    host: &mut dyn Host,
    corner_stop: bool,
) {
    let outcome =
        clicker_loop(config, state, host, corner_stop).unwrap_or_else(|message| Outcome::Failed {
            step: None,
            message,
        });
    state.set_clicks(state.clicks(), Some(0.0));
    state.finish(outcome);
}

fn clicker_loop(
    config: &ClickerConfig,
    state: &RunState,
    host: &mut dyn Host,
    corner_stop: bool,
) -> Res<Outcome> {
    let mut guard = CornerGuard::new(host)?;
    let held = |host: &mut dyn Host| {
        config.mode == ClickMode::Toggle
            || !config.hotkey.is_set()
            || host.key_held(config.hotkey.vk)
    };
    let mut clicks = 0u64;
    let (mut window_start, mut window_clicks) = (Instant::now(), 0u64);
    let mut next = Instant::now();
    let mut checked = Instant::now() - Duration::from_secs(1);
    loop {
        // Asking Windows about the mouse on every click would slow down fast clicking.
        if checked.elapsed() >= Duration::from_millis(8) {
            checked = Instant::now();
            if !held(host) {
                return Ok(Outcome::Stopped);
            }
            if corner_stop && guard.tripped(host)? {
                return Ok(Outcome::Corner);
            }
        }
        if state.stopping() {
            return Ok(Outcome::Stopped);
        }

        if config.at.is_some() || config.scatter > 0 {
            let (x, y) = match config.at {
                Some(at) => at,
                None => guard.home(host)?,
            };
            let r = f64::from(config.scatter);
            let (dx, dy) = (random_between(-r, r) as i32, random_between(-r, r) as i32);
            host.move_to(x + dx, y + dy)?;
            guard.placed(x + dx, y + dy);
        }
        press(host, config.what)?;
        clicks += 1;
        window_clicks += 1;
        let elapsed = window_start.elapsed();
        let rate = (elapsed >= Duration::from_millis(500)).then(|| {
            let rate = window_clicks as f64 / elapsed.as_secs_f64();
            (window_start, window_clicks) = (Instant::now(), 0);
            rate
        });
        state.set_clicks(clicks, rate);
        if config.limit > 0 && clicks >= config.limit {
            return Ok(Outcome::Finished(format!("{clicks} clicks")));
        }

        let mut pause = config.interval_ms;
        if config.jitter_ms > 0.0 {
            pause += random_between(-config.jitter_ms, config.jitter_ms + 0.001);
        }
        // Schedule from the previous target time so the average rate is exact, without
        // trying to catch up after a hiccup.
        let now = Instant::now();
        next = (next + Duration::from_secs_f64(pause.max(0.0) / 1000.0)).max(now);
        while !state.stopping() {
            let left = next.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            if left > Duration::from_millis(12) {
                std::thread::sleep(Duration::from_millis(10));
                if !held(host) {
                    return Ok(Outcome::Stopped);
                }
                if corner_stop && guard.tripped(host)? {
                    return Ok(Outcome::Corner);
                }
            } else if left > Duration::from_millis(2) {
                std::thread::sleep(Duration::from_millis(1));
            } else {
                std::thread::yield_now();
            }
        }
        if pause <= 0.0 && clicks.is_multiple_of(32) {
            std::thread::yield_now();
        }
    }
}

/// The emergency stop: the user slams the mouse into a screen corner. Positions the run
/// itself chose do not count, nor does a mouse that was already parked there.
pub(super) struct CornerGuard {
    armed: bool,
    ours: Option<(i32, i32)>,
    start: (i32, i32),
}

impl CornerGuard {
    pub fn new(host: &mut dyn Host) -> Res<Self> {
        let start = host.cursor()?;
        Ok(Self {
            armed: !host.is_corner(start.0, start.1),
            ours: None,
            start,
        })
    }

    pub fn placed(&mut self, x: i32, y: i32) {
        self.ours = Some((x, y));
    }

    /// The mouse position before the run moved it (or where the user moved it since).
    fn home(&mut self, host: &mut dyn Host) -> Res<(i32, i32)> {
        let at = host.cursor()?;
        if self.ours != Some(at) {
            self.start = at;
        }
        Ok(self.start)
    }

    pub fn tripped(&mut self, host: &mut dyn Host) -> Res<bool> {
        let (x, y) = host.cursor()?;
        let corner = host.is_corner(x, y);
        if !corner {
            self.armed = true;
        }
        Ok(corner && self.armed && self.ours != Some((x, y)))
    }
}
