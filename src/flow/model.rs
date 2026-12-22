//! The data model, as saved. Number and duration fields are text because they may hold
//! calculations (`random(1, 3)`, `count * 2`); see [`crate::expr`].

use crate::keys::Combo;
use base64::Engine as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

pub const FORMAT: u32 = 2;

pub type StepId = u64;

/// A new process-unique step id.
pub fn next_id() -> StepId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}
fn is_false(b: &bool) -> bool {
    !*b
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Flow {
    #[serde(default)]
    pub format: u32,
    /// Stable identity; also the file name.
    #[serde(default = "new_flow_id")]
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<Trigger>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vars: Vec<VarDecl>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<String, ImageAsset>,
    #[serde(default)]
    pub steps: Vec<Step>,
}

pub fn new_flow_id() -> String {
    format!("{:012x}", crate::expr::random_u64() & 0xffff_ffff_ffff)
}

impl Flow {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            format: FORMAT,
            id: new_flow_id(),
            name: name.into(),
            note: String::new(),
            triggers: Vec::new(),
            vars: Vec::new(),
            images: BTreeMap::new(),
            steps: Vec::new(),
        }
    }

    /// Adds an image and returns its id.
    pub fn add_image(&mut self, name: impl Into<String>, png: Vec<u8>) -> String {
        let id = format!("img{:08x}", crate::expr::random_u64() as u32);
        self.images.insert(
            id.clone(),
            ImageAsset {
                name: name.into(),
                png: Arc::new(png),
            },
        );
        id
    }

    pub fn from_json(json: &[u8]) -> Result<Self, String> {
        let flow: Self =
            serde_json::from_slice(json).map_err(|e| format!("This is not a flow file: {e}"))?;
        if flow.format > FORMAT {
            return Err("This flow was made with a newer version of RustyClicker.".to_owned());
        }
        Ok(flow)
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).expect("flows always serialize")
    }
}

/// A picture to look for, stored as PNG. Cheap to clone (undo history keeps many flows).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImageAsset {
    pub name: String,
    #[serde(serialize_with = "to_base64", deserialize_with = "from_base64")]
    pub png: Arc<Vec<u8>>,
}

fn to_base64<S: Serializer>(png: &Arc<Vec<u8>>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(png.as_slice()))
}

fn from_base64<'de, D: Deserializer<'de>>(d: D) -> Result<Arc<Vec<u8>>, D::Error> {
    base64::engine::general_purpose::STANDARD
        .decode(String::deserialize(d)?)
        .map(Arc::new)
        .map_err(serde::de::Error::custom)
}

/// A variable that exists from the start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VarDecl {
    pub name: String,
    #[serde(default)]
    pub value: String,
    /// Ask for the value every time the flow starts by hand.
    #[serde(default, skip_serializing_if = "is_false")]
    pub ask: bool,
}

/// What starts a flow by itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trigger {
    #[serde(default = "yes")]
    pub on: bool,
    #[serde(flatten)]
    pub when: When,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "when", rename_all = "snake_case")]
pub enum When {
    /// Press to start, press again to stop.
    Hotkey { keys: Combo },
    /// Every so many minutes.
    Every { minutes: f64 },
    /// At a time of day; `days` bit 0 = Monday.
    Daily { hour: u8, minute: u8, days: u8 },
    /// A window whose title or program contains this text opens.
    WindowOpens { title: String },
    /// New text is copied.
    ClipboardChanges,
    /// RustyClicker starts.
    AppStarts,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Identity while the app runs; not saved.
    #[serde(skip, default = "next_id")]
    pub id: StepId,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "OnError::is_default")]
    pub on_error: OnError,
    #[serde(flatten)]
    pub action: Action,
}

impl Step {
    pub fn new(action: Action) -> Self {
        Self {
            id: next_id(),
            enabled: true,
            note: String::new(),
            on_error: OnError::default(),
            action,
        }
    }
}

impl From<Action> for Step {
    fn from(action: Action) -> Self {
        Self::new(action)
    }
}

/// What to do when a step cannot do its job.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnError {
    #[default]
    Stop,
    Continue,
    /// Try this many more times, a second apart, then stop.
    Retry(u32),
}

impl OnError {
    fn is_default(&self) -> bool {
        *self == Self::Stop
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickKind {
    #[default]
    Single,
    Double,
    /// Press and keep holding.
    Down,
    /// Let go.
    Up,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyKind {
    #[default]
    Press,
    Down,
    Up,
}

/// Where on the screen to look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    #[default]
    Everywhere,
    /// The active window.
    Window,
    Rect {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    },
}

/// How to look for an image.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub image: String,
    /// 0.5 (loose) to 0.99 (exact).
    pub strict: f32,
    /// Also compare colors; the matcher itself only sees brightness.
    #[serde(default)]
    pub color: bool,
    #[serde(default)]
    pub area: Area,
}

pub const DEFAULT_STRICT: f32 = 0.85;

impl Default for Look {
    fn default() -> Self {
        Self {
            image: String::new(),
            strict: DEFAULT_STRICT,
            color: false,
            area: Area::Everywhere,
        }
    }
}

/// A place on the screen.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum Target {
    /// Where the mouse is.
    #[default]
    Cursor,
    Point {
        x: String,
        y: String,
        /// Measured from the active window's top-left corner instead of the screen's.
        #[serde(default)]
        window: bool,
    },
    Image {
        #[serde(flatten)]
        look: Look,
        /// Offset from the image's center.
        #[serde(default)]
        dx: i32,
        #[serde(default)]
        dy: i32,
    },
    /// Words on the screen, read with Windows OCR.
    Text {
        text: String,
        #[serde(default)]
        area: Area,
    },
    /// The first pixel of (about) this color.
    Color {
        color: String,
        tolerance: u8,
        #[serde(default)]
        area: Area,
    },
    /// Where the last search found something.
    Last,
}

impl Target {
    /// Does it have to be searched for (and so may need waiting)?
    pub fn searches(&self) -> bool {
        matches!(
            self,
            Self::Image { .. } | Self::Text { .. } | Self::Color { .. }
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Test {
    #[serde(default, skip_serializing_if = "is_false")]
    pub not: bool,
    #[serde(flatten)]
    pub check: Check,
}

impl From<Check> for Test {
    fn from(check: Check) -> Self {
        Self { not: false, check }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "check", rename_all = "snake_case")]
pub enum Check {
    Image {
        #[serde(flatten)]
        look: Look,
    },
    Text {
        text: String,
        #[serde(default)]
        area: Area,
    },
    /// The pixel at x, y has this color.
    Pixel {
        x: String,
        y: String,
        color: String,
        tolerance: u8,
    },
    /// A window whose title or program contains this text is open (or active).
    Window {
        title: String,
        active: bool,
    },
    KeyHeld {
        key: Combo,
    },
    FileExists {
        path: String,
    },
    Calc {
        expr: String,
    },
}

/// One or more tests.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cond {
    /// All tests must hold, or just one.
    #[serde(default = "yes")]
    pub all: bool,
    pub tests: Vec<Test>,
}

impl Cond {
    pub fn one(check: Check) -> Self {
        Self {
            all: true,
            tests: vec![check.into()],
        }
    }

    pub fn not(check: Check) -> Self {
        Self {
            all: true,
            tests: vec![Test { not: true, check }],
        }
    }
}

/// What a "for each" goes through.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum Items {
    /// One item per line.
    Lines { text: String },
    /// The lines of a text file.
    File { path: String },
    /// The rows of a CSV file; columns become `row.column`.
    Csv { path: String },
    /// A calculation that gives a list.
    Calc { expr: String },
    /// Every place an image shows up.
    Matches {
        #[serde(flatten)]
        look: Look,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowOp {
    #[default]
    Focus,
    Minimize,
    Maximize,
    Restore,
    Close,
    /// Move and resize to an [`Area::Rect`]-like box.
    Place {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sound {
    #[default]
    Done,
    Alert,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tell {
    #[default]
    Notification,
    Log,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum Action {
    // Mouse
    Click {
        target: Target,
        #[serde(default)]
        button: Button,
        #[serde(default)]
        kind: ClickKind,
        times: String,
        /// Seconds to keep looking for the target. Empty = forever.
        wait: String,
    },
    Move {
        target: Target,
        /// Seconds the movement takes.
        seconds: String,
        wait: String,
    },
    Drag {
        from: Target,
        to: Target,
        seconds: String,
        wait: String,
    },
    Scroll {
        /// Wheel notches; positive = down (or right).
        amount: String,
        #[serde(default)]
        sideways: bool,
    },
    // Keyboard
    Type {
        text: String,
        /// Paste through the clipboard instead of typing.
        #[serde(default)]
        paste: bool,
        /// Milliseconds between letters.
        #[serde(default)]
        delay: String,
    },
    Keys {
        keys: Combo,
        #[serde(default)]
        kind: KeyKind,
        times: String,
    },
    // Waiting
    Wait {
        seconds: String,
        /// If set, a random time between the two.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        up_to: String,
    },
    WaitUntil {
        cond: Cond,
        /// Seconds before giving up. Empty = never.
        timeout: String,
    },
    // Logic
    If {
        cond: Cond,
        #[serde(rename = "then", default)]
        yes: Vec<Step>,
        #[serde(rename = "else", default, skip_serializing_if = "Vec::is_empty")]
        no: Vec<Step>,
    },
    Repeat {
        /// Empty = until stopped.
        times: String,
        #[serde(default)]
        body: Vec<Step>,
    },
    While {
        cond: Cond,
        #[serde(default)]
        body: Vec<Step>,
    },
    ForEach {
        var: String,
        items: Items,
        #[serde(default)]
        body: Vec<Step>,
    },
    Group {
        name: String,
        #[serde(default)]
        body: Vec<Step>,
    },
    Break,
    Continue,
    /// Ends the flow.
    Stop {
        #[serde(default)]
        message: String,
    },
    /// Runs another flow with the same variables, then carries on.
    Call {
        flow: String,
    },
    Comment {
        text: String,
    },
    // Data
    Set {
        var: String,
        value: String,
        /// `value` is a calculation, not text.
        #[serde(default)]
        calc: bool,
    },
    ReadText {
        var: String,
        area: Area,
    },
    ReadColor {
        var: String,
        target: Target,
    },
    Ask {
        question: String,
        var: String,
        #[serde(default)]
        default: String,
    },
    GetClipboard {
        var: String,
    },
    SetClipboard {
        text: String,
    },
    ReadFile {
        path: String,
        var: String,
    },
    WriteFile {
        path: String,
        text: String,
        #[serde(default)]
        append: bool,
    },
    // System
    Open {
        what: String,
        #[serde(default)]
        args: String,
    },
    Window {
        title: String,
        op: WindowOp,
        /// Seconds to wait for it to appear.
        wait: String,
    },
    Command {
        command: String,
        /// Where to keep the output; empty = nowhere.
        #[serde(default)]
        var: String,
    },
    Http {
        method: String,
        url: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        var: String,
    },
    Screenshot {
        path: String,
        area: Area,
    },
    Tell {
        text: String,
        how: Tell,
    },
    PlaySound {
        sound: Sound,
    },
}

impl Action {
    /// The nested step lists (two for "if").
    pub fn bodies(&self) -> Vec<&Vec<Step>> {
        match self {
            Self::If { yes, no, .. } => vec![yes, no],
            Self::Repeat { body, .. }
            | Self::While { body, .. }
            | Self::ForEach { body, .. }
            | Self::Group { body, .. } => vec![body],
            _ => Vec::new(),
        }
    }

    pub fn bodies_mut(&mut self) -> Vec<&mut Vec<Step>> {
        match self {
            Self::If { yes, no, .. } => vec![yes, no],
            Self::Repeat { body, .. }
            | Self::While { body, .. }
            | Self::ForEach { body, .. }
            | Self::Group { body, .. } => vec![body],
            _ => Vec::new(),
        }
    }

    pub fn is_loop(&self) -> bool {
        matches!(
            self,
            Self::Repeat { .. } | Self::While { .. } | Self::ForEach { .. }
        )
    }
}
