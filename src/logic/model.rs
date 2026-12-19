//! What a Logic Builder program is, independent of how it is edited or run.
//!
//! A program is a tree of [`Node`]s. Every node either **succeeds** or **fails**:
//!
//! - `ClickImage` waits until its image is on screen, clicks its center and then pauses
//!   `delay_ms`. With a `timeout_ms` it gives up (fails) when the image does not appear
//!   in time; `0` waits as long as it takes.
//! - `Wait` pauses and succeeds.
//! - `Sequence` runs its children in order and stops at the first one that fails.
//! - `Repeat` runs its children (as a sequence) `times` times, `0` = until stopped. A
//!   failed pass does not end the loop; the next pass starts.
//! - `IfElse` looks at the screen once and runs `then_branch` if the condition holds,
//!   else `else_branch`.
//!
//! The JSON format stays readable by older versions where it can, and files written by
//! older versions (free-text conditions, no `timeout_ms`) load unchanged.

use crate::config::MAX_IMAGE_COUNT;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeSet;

pub const DEFAULT_CONFIDENCE: f32 = 0.90;
pub const MIN_CONFIDENCE: f32 = 0.10;
/// Longest allowed pause or timeout (1 hour).
pub const MAX_DURATION_MS: u64 = 3_600_000;

fn default_confidence() -> f32 {
    DEFAULT_CONFIDENCE
}

fn default_program_name() -> String {
    "Untitled".to_owned()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Program {
    #[serde(default = "default_program_name")]
    pub name: String,
    pub root: Node,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Node {
    Sequence {
        #[serde(default)]
        name: String,
        #[serde(default)]
        children: Vec<Node>,
    },
    Repeat {
        /// `0` = until stopped.
        times: u32,
        #[serde(default)]
        children: Vec<Node>,
    },
    IfElse {
        #[serde(deserialize_with = "condition_compat")]
        condition: Condition,
        #[serde(default)]
        then_branch: Vec<Node>,
        #[serde(default)]
        else_branch: Vec<Node>,
    },
    ClickImage {
        /// Image slot, 1-based as shown in the UI.
        slot: usize,
        #[serde(default = "default_confidence")]
        confidence: f32,
        /// Pause after the click.
        #[serde(default)]
        delay_ms: u64,
        /// Give up after this long without finding the image. `0` = wait forever.
        #[serde(default)]
        timeout_ms: u64,
    },
    Wait {
        ms: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Condition {
    /// The image in `slot` is on screen.
    ImageVisible {
        slot: usize,
        #[serde(default = "default_confidence")]
        confidence: f32,
    },
}

impl Default for Condition {
    fn default() -> Self {
        Self::ImageVisible {
            slot: 1,
            confidence: DEFAULT_CONFIDENCE,
        }
    }
}

/// Accepts the typed condition, or the free-text condition of older files
/// ("image_found", "Slot 3 Detected"): the first number in it is taken as the slot.
fn condition_compat<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Condition, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Repr {
        Typed(Condition),
        Legacy(String),
    }
    Ok(match Repr::deserialize(deserializer)? {
        Repr::Typed(condition) => condition,
        Repr::Legacy(text) => {
            let digits: String = text
                .chars()
                .skip_while(|c| !c.is_ascii_digit())
                .take_while(char::is_ascii_digit)
                .collect();
            Condition::ImageVisible {
                slot: digits.parse().unwrap_or(1),
                confidence: DEFAULT_CONFIDENCE,
            }
        }
    })
}

impl Default for Program {
    fn default() -> Self {
        Self {
            name: "My Program".to_owned(),
            root: Node::Sequence {
                name: "Main".to_owned(),
                children: vec![
                    Node::click(1),
                    Node::Repeat {
                        times: 3,
                        children: vec![Node::click(2)],
                    },
                    Node::IfElse {
                        condition: Condition::ImageVisible {
                            slot: 3,
                            confidence: DEFAULT_CONFIDENCE,
                        },
                        then_branch: vec![Node::click(3)],
                        else_branch: Vec::new(),
                    },
                ],
            },
        }
    }
}

impl Node {
    /// A `ClickImage` with default settings.
    pub fn click(slot: usize) -> Self {
        Self::ClickImage {
            slot,
            confidence: DEFAULT_CONFIDENCE,
            delay_ms: 100,
            timeout_ms: 0,
        }
    }

    pub fn children(&self) -> impl Iterator<Item = &Node> {
        let (first, second): (&[Node], &[Node]) = match self {
            Self::Sequence { children, .. } | Self::Repeat { children, .. } => (children, &[]),
            Self::IfElse {
                then_branch,
                else_branch,
                ..
            } => (then_branch, else_branch),
            Self::ClickImage { .. } | Self::Wait { .. } => (&[], &[]),
        };
        first.iter().chain(second)
    }

    /// One-line description, as shown in the tree.
    pub fn label(&self) -> String {
        match self {
            Self::Sequence { name, .. } if name.is_empty() => "Sequence".to_owned(),
            Self::Sequence { name, .. } => format!("Sequence: {name}"),
            Self::Repeat { times: 0, .. } => "Loop [until stopped]".to_owned(),
            Self::Repeat { times: 1, .. } => "Loop [once]".to_owned(),
            Self::Repeat { times, .. } => format!("Loop [{times} times]"),
            Self::IfElse { condition, .. } => format!("If {}", condition.label()),
            Self::ClickImage {
                slot,
                delay_ms,
                timeout_ms,
                ..
            } => {
                let mut label = format!("Click Image [Slot {slot}");
                if *timeout_ms > 0 {
                    label += &format!(", give up after {timeout_ms} ms");
                }
                if *delay_ms > 0 {
                    label += &format!(", then {delay_ms} ms");
                }
                label + "]"
            }
            Self::Wait { ms } => format!("Wait [{ms} ms]"),
        }
    }

    /// Clamps every value into its valid range, recursively.
    pub fn normalize(&mut self) {
        match self {
            Self::ClickImage {
                slot,
                confidence,
                delay_ms,
                timeout_ms,
            } => {
                *slot = (*slot).clamp(1, MAX_IMAGE_COUNT);
                *confidence = normalize_confidence(*confidence);
                *delay_ms = (*delay_ms).min(MAX_DURATION_MS);
                *timeout_ms = (*timeout_ms).min(MAX_DURATION_MS);
            }
            Self::Wait { ms } => *ms = (*ms).min(MAX_DURATION_MS),
            Self::IfElse {
                condition: Condition::ImageVisible { slot, confidence },
                then_branch,
                else_branch,
            } => {
                *slot = (*slot).clamp(1, MAX_IMAGE_COUNT);
                *confidence = normalize_confidence(*confidence);
                then_branch.iter_mut().for_each(Node::normalize);
                else_branch.iter_mut().for_each(Node::normalize);
            }
            Self::Sequence { children, .. } | Self::Repeat { children, .. } => {
                children.iter_mut().for_each(Node::normalize);
            }
        }
    }

    /// True if running this node always takes some time (it waits, or scans the screen
    /// until something appears), so looping over it forever cannot spin the CPU.
    ///
    /// Only a timed-out `ClickImage` can fail, and that took time, so a sequence or loop
    /// paces as soon as any child does.
    fn always_paces(&self) -> bool {
        match self {
            Self::ClickImage { .. } => true,
            Self::Wait { ms } => *ms > 0,
            Self::IfElse {
                then_branch,
                else_branch,
                ..
            } => {
                then_branch.iter().any(Node::always_paces)
                    && else_branch.iter().any(Node::always_paces)
            }
            Self::Sequence { children, .. } | Self::Repeat { children, .. } => {
                children.iter().any(Node::always_paces)
            }
        }
    }
}

impl Condition {
    pub fn label(&self) -> String {
        match self {
            Self::ImageVisible { slot, .. } => format!("Slot {slot} is visible"),
        }
    }
}

fn normalize_confidence(confidence: f32) -> f32 {
    if confidence.is_finite() {
        confidence.clamp(MIN_CONFIDENCE, 1.0)
    } else {
        DEFAULT_CONFIDENCE
    }
}

impl Program {
    pub fn normalize(&mut self) {
        self.root.normalize();
    }

    /// Image slots the program uses, ascending.
    pub fn slots_used(&self) -> BTreeSet<usize> {
        fn visit(node: &Node, slots: &mut BTreeSet<usize>) {
            match node {
                Node::ClickImage { slot, .. }
                | Node::IfElse {
                    condition: Condition::ImageVisible { slot, .. },
                    ..
                } => {
                    slots.insert(*slot);
                }
                _ => {}
            }
            node.children().for_each(|child| visit(child, slots));
        }
        let mut slots = BTreeSet::new();
        visit(&self.root, &mut slots);
        slots
    }

    /// Checks the program can run: every image slot it uses has an image
    /// (`has_image(slot)`), and no endless loop would spin without pausing.
    pub fn validate(&self, has_image: impl Fn(usize) -> bool) -> Result<(), String> {
        let missing: Vec<String> = self
            .slots_used()
            .into_iter()
            .filter(|&slot| !has_image(slot))
            .map(|slot| slot.to_string())
            .collect();
        if !missing.is_empty() {
            return Err(format!(
                "Image slot {} has no image. Choose one in the Images panel, or change the node.",
                missing.join(", ")
            ));
        }
        fn check_loops(node: &Node) -> Result<(), String> {
            if let Node::Repeat { times: 0, .. } = node
                && !node.always_paces()
            {
                return Err(
                    "A \"Loop until stopped\" needs a Click Image or a Wait inside, \
                     otherwise it would loop at full speed."
                        .to_owned(),
                );
            }
            node.children().try_for_each(check_loops)
        }
        check_loops(&self.root)
    }

    pub fn from_json(json: &str) -> Result<Self, String> {
        let mut program: Self =
            serde_json::from_str(json).map_err(|e| format!("Invalid logic program: {e}"))?;
        program.normalize();
        Ok(program)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("programs always serialize")
    }
}
