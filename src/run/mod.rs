//! Running automations. Everything that touches the outside world goes through [`Host`],
//! so flows can be tested against a fake computer (see `tests`).

mod clicker;
mod engine;
mod host;
#[cfg(test)]
mod tests;

pub use clicker::{ClickMode, ClickWhat, ClickerConfig, run_clicker};
pub use engine::{Ask, Launch, Level, LogLine, find_phrase, run_flow};
pub use host::{Hit, Host, Picture, Rect, Res, WindowInfo, Word};
pub use state::{Mark, Outcome, RunState};

mod state;
