//! Logic Builder programs, independent of the GUI.
//!
//! - [`model`]: what a program is (nodes, conditions, JSON format, validation).
//! - [`editor`]: an editable, tree-control-shaped view of a program.
//! - [`executor`]: runs a program as an engine job.

pub mod editor;
pub mod executor;
pub mod model;

pub use editor::{Branch, Editor, EditorItem, Item};
pub use executor::LogicJob;
pub use model::{Condition, Node, Program};

#[cfg(test)]
mod tests;
