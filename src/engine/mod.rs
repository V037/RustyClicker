//! Automation engine, independent of the GUI.
//!
//! - [`io`]: the `Mouse` and `Screen` traits and their real Windows implementations.
//! - [`runner`]: runs any `Job` on a background thread with shared stop/fail-safe/stats.
//! - [`jobs`]: the classic clicker and the image clicker.

pub mod io;
pub mod jobs;
pub mod runner;

pub use io::{FrameInfo, Mouse, Rect, Screen, SystemMouse, SystemScreen};
pub use jobs::{ClassicJob, ClassicSettings, FastRng, ImageJob, ImageLiveSettings};
pub use runner::{Job, JobContext, JobKind, RunHandle, Step, StopReason, run_blocking, spawn};

#[cfg(test)]
pub(crate) mod fakes;
#[cfg(test)]
mod tests;
