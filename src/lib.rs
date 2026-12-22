//! RustyClicker: visual desktop automation for Windows.
//!
//! - [`matching`], [`capture`], [`ocr`], [`input`]: the vision and input core, also used by
//!   the Python extension (built without the `app` feature).
//! - `expr`: the small expression language behind every variable-aware field.
//! - `flow`: what a flow is (steps, triggers, images), and editing, describing and storing it.
//! - `run`: running flows and the quick clicker against an abstract [`run::Host`].
//! - `win`: the real Windows host, hotkeys, tray, recorder and screen picker.
//! - `app`: the egui interface.

#[cfg(feature = "app")]
pub mod app;
#[cfg(feature = "app")]
pub mod expr;
#[cfg(feature = "app")]
pub mod flow;
#[cfg(feature = "app")]
pub mod keys;
#[cfg(feature = "app")]
pub mod run;
#[cfg(feature = "app")]
pub mod runtime;
#[cfg(feature = "app")]
pub mod store;
#[cfg(feature = "app")]
pub mod win;

pub mod capture;
pub mod core;
pub mod input;
pub mod matching;
pub mod ocr;

#[cfg(test)]
mod tests;
