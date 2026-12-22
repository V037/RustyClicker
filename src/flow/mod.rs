//! Flows: the automations a user builds. A [`Flow`] is one self-contained file: its steps,
//! triggers, starting variables and the images it looks for.

mod check;
mod describe;
pub mod edit;
mod import_v1;
mod model;
mod templates;

pub use check::{BUILT_IN_VARS, color_text, known_vars, parse_color, problems, problems_with};
pub use describe::{Kind, Part, describe, kind, plain, pretty_seconds, trigger_text};
pub use edit::{Branch, Place, contains, find, find_mut, insert, remove, renew_ids, take_all};
pub use import_v1::import_v1;
pub use model::*;
pub use templates::{TEMPLATES, Template};
