//! The flow interpreter.
//!
//! Every step either works or fails with a sentence. A failed step follows its `on_error`
//! rule: stop the flow, carry on, or retry. Stop requests, pausing and the corner
//! emergency stop are checked before every step and during every wait.

use super::{Hit, Host, Outcome, Picture, Rect, Res, RunState, Word, clicker::CornerGuard};
use crate::{
    expr::{self, Value},
    flow::*,
    keys::{VK_CTRL, VK_ENTER, VK_TAB},
    ocr::normalize_text,
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Info,
    /// Written by a "log" step.
    Note,
    Problem,
    Good,
}

#[derive(Clone, Debug)]
pub struct LogLine {
    pub time: String,
    pub flow: String,
    pub flow_name: String,
    pub step: Option<StepId>,
    pub level: Level,
    pub text: String,
}

/// A question for the user. Dropping `reply`, or sending `None`, cancels the flow.
pub struct Ask {
    pub flow_name: String,
    pub question: String,
    pub default: String,
    pub reply: mpsc::Sender<Option<String>>,
}

/// What a run needs besides the flow itself.
pub struct Launch<'a> {
    pub flow: Arc<Flow>,
    /// Start at this top-level step.
    pub from: Option<StepId>,
    /// Values to use instead of the declared starting values.
    pub vars: Vec<(String, Value)>,
    pub corner_stop: bool,
    /// Finds another flow by id.
    pub flows: &'a dyn Fn(&str) -> Option<Arc<Flow>>,
    pub log: &'a dyn Fn(LogLine),
    pub ask: &'a dyn Fn(Ask),
}

/// Runs a flow to its end on this thread. The outcome is recorded in `state`.
pub fn run_flow(launch: Launch<'_>, state: &RunState, host: &mut dyn Host) {
    let mut run = Run {
        flow: launch.flow.clone(),
        state,
        host,
        launch: &launch,
        vars: BTreeMap::new(),
        pictures: HashMap::new(),
        guard: None,
        step: None,
        depth: 0,
        held_keys: Vec::new(),
        held_buttons: Vec::new(),
        stepping: false,
    };
    let outcome = match run.start() {
        Ok(_) => Outcome::Finished(String::new()),
        Err(End::Done(outcome)) => outcome,
        Err(End::Step(message)) => Outcome::Failed {
            step: run.step,
            message,
        },
    };
    run.release_all();
    let level = match &outcome {
        Outcome::Finished(_) => Level::Good,
        Outcome::Failed { .. } | Outcome::Corner => Level::Problem,
        Outcome::Stopped => Level::Info,
    };
    let step = match &outcome {
        Outcome::Failed { step, .. } => *step,
        _ => None,
    };
    run.log(level, step, outcome.describe());
    state.finish(outcome);
}

/// Where to go after a step.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Next {
    On,
    Break,
    Continue,
}

enum End {
    /// The step failed; its `on_error` rule decides.
    Step(String),
    /// The whole run is over.
    Done(Outcome),
}

impl From<String> for End {
    fn from(message: String) -> Self {
        Self::Step(message)
    }
}

type Go<T = ()> = Result<T, End>;

/// Rest between two looks at the screen while waiting for something.
const LOOK_AGAIN: Duration = Duration::from_millis(60);
/// How deep flows may call flows.
const MAX_DEPTH: usize = 20;
/// One mouse and one keyboard: actions of flows running side by side take turns.
static HANDS: Mutex<()> = Mutex::new(());

struct Run<'a> {
    flow: Arc<Flow>,
    state: &'a RunState,
    host: &'a mut dyn Host,
    launch: &'a Launch<'a>,
    /// By lower-case name.
    vars: BTreeMap<String, (String, Value)>,
    /// By flow id and image id.
    pictures: HashMap<(String, String), Arc<Picture>>,
    guard: Option<CornerGuard>,
    step: Option<StepId>,
    depth: usize,
    held_keys: Vec<u16>,
    held_buttons: Vec<Button>,
    /// Paused, but this one step was let through.
    stepping: bool,
}

impl Run<'_> {
    fn start(&mut self) -> Go<Next> {
        self.guard = Some(CornerGuard::new(self.host)?);
        for (name, value) in [
            ("round", Value::Num(1.0)),
            ("ok", Value::Bool(true)),
            ("error", Value::Text(String::new())),
            ("found.x", Value::Num(0.0)),
            ("found.y", Value::Num(0.0)),
        ] {
            self.vars.insert(name.to_owned(), (name.to_owned(), value));
        }
        let flow = self.flow.clone();
        for decl in flow.vars.iter().filter(|decl| !decl.name.is_empty()) {
            self.set(&decl.name, Value::parse(&decl.value));
        }
        for (name, value) in &self.launch.vars {
            self.set(name, value.clone());
        }
        self.prepare_vars(&flow);
        let from = self
            .launch
            .from
            .and_then(|id| flow.steps.iter().position(|step| step.id == id))
            .unwrap_or(0);
        self.block(&flow.steps[from..])
    }

    /// Variables that some step fills in later are empty until then, so that
    /// "count + 1" works the first time around.
    fn prepare_vars(&mut self, flow: &Flow) {
        for name in known_vars(flow) {
            if !name.contains('*') && !self.vars.contains_key(&name.to_lowercase()) {
                self.set(&name, Value::Text(String::new()));
            }
        }
    }

    fn log(&self, level: Level, step: Option<StepId>, text: impl Into<String>) {
        (self.launch.log)(LogLine {
            time: expr::format_now("HH:mm:ss"),
            flow: self.state.flow.clone(),
            flow_name: self.state.name.clone(),
            step,
            level,
            text: text.into(),
        });
    }

    fn release_all(&mut self) {
        for vk in std::mem::take(&mut self.held_keys) {
            let _ = self.host.key(vk, false);
        }
        for button in std::mem::take(&mut self.held_buttons) {
            let _ = self.host.button(button, false);
        }
    }

    // ------------------------------------------------------------ variables

    fn set(&mut self, name: &str, value: Value) {
        self.state.set_var(name, value.clone());
        self.vars
            .insert(name.to_lowercase(), (name.to_owned(), value));
    }

    /// Runs `f` with a lookup for all variables, including the live built-in ones.
    fn with_env<T>(&mut self, f: impl FnOnce(expr::Env<'_>) -> T) -> T {
        let vars = &self.vars;
        let host = std::cell::RefCell::new(&mut *self.host);
        f(&|name| {
            let name = name.to_lowercase();
            if let Some((_, value)) = vars.get(&name) {
                return Some(value.clone());
            }
            let mut host = host.borrow_mut();
            match name.as_str() {
                "mouse.x" => host.cursor().ok().map(|p| Value::Num(f64::from(p.0))),
                "mouse.y" => host.cursor().ok().map(|p| Value::Num(f64::from(p.1))),
                "clipboard" => Some(Value::Text(host.clipboard().unwrap_or_default())),
                "window" => Some(Value::Text(
                    host.active_window()
                        .map(|(w, _)| w.title)
                        .unwrap_or_default(),
                )),
                _ => None,
            }
        })
    }

    fn calc(&mut self, src: &str) -> Res<Value> {
        self.with_env(|env| expr::eval(src, env))
    }

    fn num(&mut self, src: &str, default: f64) -> Res<f64> {
        if src.trim().is_empty() {
            return Ok(default);
        }
        let v = self.calc(src)?;
        v.as_num().ok_or_else(|| format!("\"{v}\" is not a number"))
    }

    fn count(&mut self, src: &str, default: u64) -> Res<u64> {
        Ok(self.num(src, default as f64)?.round().clamp(0.0, 1e15) as u64)
    }

    fn seconds(&mut self, src: &str, default: f64) -> Res<Duration> {
        if src.trim().is_empty() {
            return Ok(Duration::from_secs_f64(default));
        }
        self.with_env(|env| expr::eval_seconds(src, env))
            .map(Duration::from_secs_f64)
    }

    /// A time limit; empty means none.
    fn limit(&mut self, src: &str) -> Res<Option<Duration>> {
        if src.trim().is_empty() {
            Ok(None)
        } else {
            self.seconds(src, 0.0).map(Some)
        }
    }

    fn text(&mut self, template: &str) -> Res<String> {
        self.with_env(|env| expr::render(template, env))
    }

    /// A file path: variables, then `%ENVIRONMENT%` names.
    fn path(&mut self, template: &str) -> Res<String> {
        let text = self.text(template)?;
        Ok(expand_env(text.trim().trim_matches('"')))
    }

    // ------------------------------------------------------------ control

    /// Ends the run if asked to; waits while paused.
    fn checkpoint(&mut self) -> Go {
        if self.state.stopping() {
            return Err(End::Done(Outcome::Stopped));
        }
        if self.launch.corner_stop
            && let Some(guard) = &mut self.guard
            && guard.tripped(self.host)?
        {
            return Err(End::Done(Outcome::Corner));
        }
        Ok(())
    }

    fn sleep(&mut self, duration: Duration) -> Go {
        let mut left = duration;
        loop {
            self.checkpoint()?;
            if left.is_zero() {
                return Ok(());
            }
            let slice = left.min(Duration::from_millis(10));
            let before = Instant::now();
            std::thread::sleep(slice);
            // "One step" pressed in the middle of a wait: finish this step.
            if self.state.paused() && !self.stepping {
                self.stepping = self.state.take_single();
            }
            // Time spent paused does not count as waiting.
            if !self.state.paused() || self.stepping {
                left = left.saturating_sub(before.elapsed());
            }
        }
    }

    fn block(&mut self, steps: &[Step]) -> Go<Next> {
        for step in steps {
            match self.step(step)? {
                Next::On => {}
                other => return Ok(other),
            }
        }
        Ok(Next::On)
    }

    fn step(&mut self, step: &Step) -> Go<Next> {
        if !step.enabled || matches!(step.action, Action::Comment { .. }) {
            return Ok(Next::On);
        }
        self.step = Some(step.id);
        self.state.set_current(step.id);
        self.stepping = false;
        while self.state.paused() && !self.stepping {
            self.checkpoint()?;
            self.stepping = self.state.take_single();
            if !self.stepping {
                std::thread::sleep(Duration::from_millis(15));
            }
        }
        let mut tries_left = match step.on_error {
            OnError::Retry(n) => n,
            _ => 0,
        };
        loop {
            self.checkpoint()?;
            match self.action(step) {
                Ok(next) => {
                    self.state.add_mark(step.id, false);
                    self.vars
                        .insert("ok".to_owned(), ("ok".to_owned(), Value::Bool(true)));
                    return Ok(next);
                }
                Err(End::Done(outcome)) => return Err(End::Done(outcome)),
                Err(End::Step(message)) => {
                    // Report the step that failed, not one nested inside or before it.
                    self.step = Some(step.id);
                    self.state.set_current(step.id);
                    self.state.add_mark(step.id, true);
                    self.vars
                        .insert("ok".to_owned(), ("ok".to_owned(), Value::Bool(false)));
                    self.vars.insert(
                        "error".to_owned(),
                        ("error".to_owned(), Value::Text(message.clone())),
                    );
                    if step.on_error == OnError::Continue {
                        self.log(
                            Level::Problem,
                            Some(step.id),
                            format!("{message} (carrying on)"),
                        );
                        return Ok(Next::On);
                    }
                    if tries_left == 0 {
                        return Err(End::Step(message));
                    }
                    self.log(
                        Level::Problem,
                        Some(step.id),
                        format!("{message} (trying again, {tries_left} left)"),
                    );
                    tries_left -= 1;
                    self.sleep(Duration::from_secs(1))?;
                }
            }
        }
    }

    /// Runs a loop body for one round. Returns `false` to leave the loop.
    fn round(&mut self, number: u64, body: &[Step]) -> Go<bool> {
        self.set("round", Value::Num(number as f64));
        let started = Instant::now();
        let next = self.block(body)?;
        self.checkpoint()?;
        // An empty or instant endless loop must not eat a whole processor core.
        if started.elapsed() < Duration::from_micros(500) {
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(next != Next::Break)
    }

    /// Restores `round` for the loop around this one.
    fn looping(&mut self, f: impl FnOnce(&mut Self) -> Go) -> Go<Next> {
        let outer = self.vars.get("round").map(|(_, v)| v.clone());
        f(self)?;
        if let Some(outer) = outer {
            self.set("round", outer);
        }
        Ok(Next::On)
    }

    // ------------------------------------------------------------ looking

    fn picture(&mut self, look: &Look) -> Res<Arc<Picture>> {
        let key = (self.flow.id.clone(), look.image.clone());
        if let Some(picture) = self.pictures.get(&key) {
            return Ok(picture.clone());
        }
        let asset = self
            .flow
            .images
            .get(&look.image)
            .ok_or("This step has no image. Capture one first.")?;
        let picture = Arc::new(Picture::new(&asset.name, &asset.png)?);
        self.pictures.insert(key, picture.clone());
        Ok(picture)
    }

    fn find_image(&mut self, look: &Look, all: bool) -> Res<Vec<Hit>> {
        let picture = self.picture(look)?;
        let hits = self.host.find_image(
            &picture,
            look.strict,
            look.color,
            look.area,
            all,
            self.state.stop_flag(),
        )?;
        if let Some(hit) = hits.first() {
            self.found(hit.rect.center());
        }
        Ok(hits)
    }

    fn find_text(&mut self, text: &str, area: Area) -> Res<Option<(i32, i32)>> {
        let wanted = self.text(text)?;
        let (_, words) = self.host.read_text(area)?;
        let at = find_phrase(&words, &wanted).map(|rect| rect.center());
        if let Some(at) = at {
            self.found(at);
        }
        Ok(at)
    }

    fn found(&mut self, (x, y): (i32, i32)) {
        self.set("found.x", Value::Num(f64::from(x)));
        self.set("found.y", Value::Num(f64::from(y)));
    }

    fn color(&mut self, color: &str) -> Res<[u8; 3]> {
        parse_color(color).ok_or_else(|| format!("\"{color}\" is not a color"))
    }

    /// One look for the target.
    fn locate(&mut self, target: &Target) -> Res<Option<(i32, i32)>> {
        Ok(match target {
            Target::Cursor => Some(self.host.cursor()?),
            Target::Point { x, y, window } => {
                let (mut px, mut py) = (self.num(x, 0.0)?, self.num(y, 0.0)?);
                if *window {
                    let (_, rect) = self
                        .host
                        .active_window()
                        .ok_or("There is no active window")?;
                    px += f64::from(rect.x);
                    py += f64::from(rect.y);
                }
                Some((px.round() as i32, py.round() as i32))
            }
            Target::Image { look, dx, dy } => self.find_image(look, false)?.first().map(|hit| {
                let (x, y) = hit.rect.center();
                (x + dx, y + dy)
            }),
            Target::Text { text, area } => self.find_text(text, *area)?,
            Target::Color {
                color,
                tolerance,
                area,
            } => {
                let rgb = self.color(color)?;
                let at = self.host.find_color(rgb, *tolerance, *area)?;
                if let Some(at) = at {
                    self.found(at);
                }
                at
            }
            Target::Last => {
                let get = |name: &str| {
                    self.vars
                        .get(name)
                        .and_then(|(_, v)| v.as_num())
                        .unwrap_or(0.0) as i32
                };
                let at = (get("found.x"), get("found.y"));
                if at == (0, 0) {
                    return Err("Nothing has been found yet in this flow".to_owned());
                }
                Some(at)
            }
        })
    }

    /// Looks for the target until it is there or time is up.
    fn await_target(&mut self, target: &Target, wait: &str) -> Go<(i32, i32)> {
        let limit = self.limit(wait)?;
        let started = Instant::now();
        loop {
            self.checkpoint()?;
            if let Some(at) = self.locate(target)? {
                // A stop during the search must not still click.
                self.checkpoint()?;
                return Ok(at);
            }
            if limit.is_some_and(|limit| started.elapsed() >= limit) {
                return Err(End::Step(self.not_found(target, started.elapsed())));
            }
            self.sleep(LOOK_AGAIN)?;
        }
    }

    fn not_found(&mut self, target: &Target, waited: Duration) -> String {
        let what = match target {
            Target::Image { look, .. } => format!(
                "the image \"{}\"",
                self.flow.images.get(&look.image).map_or("?", |i| &i.name)
            ),
            Target::Text { text, .. } => {
                format!("the text \"{}\"", self.text(text).unwrap_or_default())
            }
            Target::Color { color, .. } => format!("the color {color}"),
            _ => "it".to_owned(),
        };
        if waited < Duration::from_millis(1500) {
            format!("Could not find {what} on the screen")
        } else {
            format!(
                "Could not find {what} within {} seconds",
                waited.as_secs_f32().round()
            )
        }
    }

    fn test(&mut self, test: &Test) -> Go<bool> {
        let holds = match &test.check {
            Check::Image { look } => !self.find_image(look, false)?.is_empty(),
            Check::Text { text, area } => self.find_text(text, *area)?.is_some(),
            Check::Pixel {
                x,
                y,
                color,
                tolerance,
            } => {
                let (x, y) = (self.num(x, 0.0)?, self.num(y, 0.0)?);
                let wanted = self.color(color)?;
                let seen = self.host.pixel(x.round() as i32, y.round() as i32)?;
                wanted
                    .iter()
                    .zip(seen)
                    .all(|(a, b)| a.abs_diff(b) <= *tolerance)
            }
            Check::Window { title, active } => {
                let title = self.text(title)?;
                self.host
                    .windows()
                    .iter()
                    .any(|w| w.matches(&title) && (!active || w.active))
            }
            Check::KeyHeld { key } => {
                let mut keys = key.modifiers();
                keys.push(key.vk);
                keys.into_iter().all(|vk| self.host.key_held(vk))
            }
            Check::FileExists { path } => {
                let path = self.path(path)?;
                std::path::Path::new(&path).exists()
            }
            Check::Calc { expr } => self.calc(expr)?.truthy(),
        };
        self.checkpoint()?;
        Ok(holds != test.not)
    }

    fn holds(&mut self, cond: &Cond) -> Go<bool> {
        for test in &cond.tests {
            if self.test(test)? != cond.all {
                return Ok(!cond.all);
            }
        }
        Ok(cond.all)
    }

    // ------------------------------------------------------------ hands

    fn move_mouse(&mut self, (x, y): (i32, i32), duration: Duration) -> Go {
        if !duration.is_zero() {
            let (sx, sy) = self.host.cursor()?;
            let started = Instant::now();
            loop {
                let t = started.elapsed().as_secs_f64() / duration.as_secs_f64();
                if t >= 1.0 {
                    break;
                }
                // Ease in and out, like a hand does.
                let e = t * t * (3.0 - 2.0 * t);
                let at = |a: i32, b: i32| a + (f64::from(b - a) * e).round() as i32;
                self.place(at(sx, x), at(sy, y))?;
                std::thread::sleep(Duration::from_millis(7));
                self.checkpoint()?;
            }
        }
        self.place(x, y)?;
        Ok(())
    }

    fn place(&mut self, x: i32, y: i32) -> Res {
        self.host.move_to(x, y)?;
        // Windows keeps the pointer on the desktop, so read back where it ended up.
        let at = self.host.cursor()?;
        if let Some(guard) = &mut self.guard {
            guard.placed(at.0, at.1);
        }
        Ok(())
    }

    fn button(&mut self, button: Button, down: bool) -> Res {
        self.host.button(button, down)?;
        self.held_buttons.retain(|b| *b != button);
        if down {
            self.held_buttons.push(button);
        }
        Ok(())
    }

    fn key(&mut self, vk: u16, down: bool) -> Res {
        self.host.key(vk, down)?;
        self.held_keys.retain(|k| *k != vk);
        if down {
            self.held_keys.push(vk);
        }
        Ok(())
    }

    fn tap(&mut self, keys: crate::keys::Combo) -> Res {
        let modifiers = keys.modifiers();
        for &vk in &modifiers {
            self.key(vk, true)?;
        }
        self.key(keys.vk, true)?;
        // Games poll the keyboard once per frame; a zero-length press can be missed.
        std::thread::sleep(Duration::from_millis(12));
        self.key(keys.vk, false)?;
        for &vk in modifiers.iter().rev() {
            self.key(vk, false)?;
        }
        Ok(())
    }

    fn type_text(&mut self, text: &str, delay: Duration) -> Go {
        let text = text.replace("\r\n", "\n");
        for (i, c) in text.chars().enumerate() {
            if i > 0 && !delay.is_zero() {
                self.sleep(delay)?;
            } else if i % 16 == 15 {
                // Slow programs drop letters when thousands arrive at once.
                self.sleep(Duration::from_millis(4))?;
            }
            match c {
                '\n' => self.tap(crate::keys::Combo::key(VK_ENTER))?,
                '\t' => self.tap(crate::keys::Combo::key(VK_TAB))?,
                c => self.host.type_char(c)?,
            }
        }
        Ok(())
    }

    fn paste(&mut self, text: &str) -> Go {
        let before = self.host.clipboard().ok();
        self.host
            .set_clipboard(&text.replace("\r\n", "\n").replace('\n', "\r\n"))?;
        self.sleep(Duration::from_millis(30))?;
        self.tap(crate::keys::Combo {
            ctrl: true,
            ..crate::keys::Combo::key(0x56)
        })?;
        debug_assert!(!self.held_keys.contains(&VK_CTRL));
        // The other program reads the clipboard a little later; only then put it back.
        self.sleep(Duration::from_millis(250))?;
        if let Some(before) = before {
            let _ = self.host.set_clipboard(&before);
        }
        Ok(())
    }

    // ------------------------------------------------------------ steps

    fn action(&mut self, step: &Step) -> Go<Next> {
        match &step.action {
            Action::Click {
                target,
                button,
                kind,
                times,
                wait,
            } => {
                let at = self.await_target(target, wait)?;
                let times = self.count(times, 1)?;
                let _hands = HANDS.lock().unwrap_or_else(PoisonError::into_inner);
                if *target != Target::Cursor {
                    self.move_mouse(at, Duration::ZERO)?;
                    // Lets the program notice the mouse (hover) before the press.
                    std::thread::sleep(Duration::from_millis(10));
                }
                for i in 0..times {
                    if i > 0 {
                        self.sleep(Duration::from_millis(40))?;
                    }
                    match kind {
                        ClickKind::Down => self.button(*button, true)?,
                        ClickKind::Up => self.button(*button, false)?,
                        ClickKind::Single | ClickKind::Double => {
                            for j in 0..=u8::from(*kind == ClickKind::Double) {
                                if j > 0 {
                                    std::thread::sleep(Duration::from_millis(40));
                                }
                                self.button(*button, true)?;
                                std::thread::sleep(Duration::from_millis(12));
                                self.button(*button, false)?;
                            }
                        }
                    }
                    self.state.set_clicks(self.state.clicks() + 1, None);
                }
            }
            Action::Move {
                target,
                seconds,
                wait,
            } => {
                let at = self.await_target(target, wait)?;
                let duration = self.seconds(seconds, 0.0)?;
                let _hands = HANDS.lock().unwrap_or_else(PoisonError::into_inner);
                self.move_mouse(at, duration)?;
            }
            Action::Drag {
                from,
                to,
                seconds,
                wait,
            } => {
                let start = self.await_target(from, wait)?;
                let end = self.await_target(to, wait)?;
                let duration = self.seconds(seconds, 0.4)?;
                let _hands = HANDS.lock().unwrap_or_else(PoisonError::into_inner);
                self.move_mouse(start, Duration::ZERO)?;
                std::thread::sleep(Duration::from_millis(30));
                self.button(Button::Left, true)?;
                std::thread::sleep(Duration::from_millis(60));
                self.move_mouse(end, duration)?;
                std::thread::sleep(Duration::from_millis(60));
                self.button(Button::Left, false)?;
            }
            Action::Scroll { amount, sideways } => {
                let notches = self.num(amount, 0.0)?.round().clamp(-10_000.0, 10_000.0) as i32;
                let _hands = HANDS.lock().unwrap_or_else(PoisonError::into_inner);
                for i in 0..notches.abs() {
                    if i > 0 {
                        self.sleep(Duration::from_millis(12))?;
                    }
                    self.host.scroll(notches.signum(), *sideways)?;
                }
            }
            Action::Type { text, paste, delay } => {
                let text = self.text(text)?;
                let delay = self.num(delay, 0.0)?.clamp(0.0, 60_000.0);
                let _hands = HANDS.lock().unwrap_or_else(PoisonError::into_inner);
                if *paste {
                    self.paste(&text)?;
                } else {
                    self.type_text(&text, Duration::from_secs_f64(delay / 1000.0))?;
                }
            }
            Action::Keys { keys, kind, times } => {
                let times = self.count(times, 1)?;
                let _hands = HANDS.lock().unwrap_or_else(PoisonError::into_inner);
                match kind {
                    KeyKind::Press => {
                        for i in 0..times {
                            if i > 0 {
                                self.sleep(Duration::from_millis(30))?;
                            }
                            self.tap(*keys)?;
                        }
                    }
                    KeyKind::Down | KeyKind::Up => {
                        let mut all = keys.modifiers();
                        all.push(keys.vk);
                        if *kind == KeyKind::Up {
                            all.reverse();
                        }
                        for vk in all {
                            self.key(vk, *kind == KeyKind::Down)?;
                        }
                    }
                }
            }

            Action::Wait { seconds, up_to } => {
                let mut duration = self.seconds(seconds, 0.0)?;
                if !up_to.trim().is_empty() {
                    let max = self.seconds(up_to, 0.0)?.max(duration);
                    // The tiny offset keeps whole numbers from being drawn only as whole.
                    duration = Duration::from_secs_f64(expr::random_between(
                        duration.as_secs_f64(),
                        max.as_secs_f64() + 1e-6,
                    ));
                }
                self.sleep(duration)?;
            }
            Action::WaitUntil { cond, timeout } => {
                let limit = self.limit(timeout)?;
                let started = Instant::now();
                while !self.holds(cond)? {
                    if limit.is_some_and(|limit| started.elapsed() >= limit) {
                        return Err(End::Step(format!(
                            "Waited {} for something that did not happen",
                            pretty_seconds(&format!("{:.1}", started.elapsed().as_secs_f32()))
                        )));
                    }
                    self.sleep(LOOK_AGAIN)?;
                }
            }

            Action::If { cond, yes, no } => {
                let branch = if self.holds(cond)? { yes } else { no };
                return self.block(branch);
            }
            Action::Repeat { times, body } => {
                let times = if times.trim().is_empty() {
                    u64::MAX
                } else {
                    self.count(times, 0)?
                };
                return self.looping(|run| {
                    for number in 1..=times {
                        if !run.round(number, body)? {
                            break;
                        }
                    }
                    Ok(())
                });
            }
            Action::While { cond, body } => {
                return self.looping(|run| {
                    let mut number = 1;
                    while run.holds(cond)? && run.round(number, body)? {
                        number += 1;
                    }
                    Ok(())
                });
            }
            Action::ForEach { var, items, body } => {
                let items = self.items(var, items)?;
                return self.looping(|run| {
                    for (i, item) in items.into_iter().enumerate() {
                        for (name, value) in item {
                            run.set(&name, value);
                        }
                        if !run.round(i as u64 + 1, body)? {
                            break;
                        }
                    }
                    Ok(())
                });
            }
            Action::Group { body, .. } => return self.block(body),
            Action::Break => return Ok(Next::Break),
            Action::Continue => return Ok(Next::Continue),
            Action::Stop { message } => {
                let message = self.text(message)?;
                return Err(End::Done(Outcome::Finished(message)));
            }
            Action::Call { flow } => {
                let called = (self.launch.flows)(flow)
                    .ok_or_else(|| "The flow to run no longer exists".to_owned())?;
                if self.depth >= MAX_DEPTH {
                    return Err(End::Step(
                        "Flows keep starting each other in a circle".to_owned(),
                    ));
                }
                // Variables are shared, so whatever exists right now is known there too.
                let shared = self.vars.values().map(|(name, _)| name.clone()).collect();
                if let Some((_, problem)) = problems_with(&called, shared).into_iter().next() {
                    return Err(End::Step(format!(
                        "The flow \"{}\" has a mistake: {problem}",
                        called.name
                    )));
                }
                // Its own starting values, unless this flow already uses the name.
                for decl in called.vars.iter().filter(|decl| !decl.name.is_empty()) {
                    if !self.vars.contains_key(&decl.name.to_lowercase()) {
                        self.set(&decl.name, Value::parse(&decl.value));
                    }
                }
                self.prepare_vars(&called);
                let caller = std::mem::replace(&mut self.flow, called.clone());
                self.depth += 1;
                let result = self.block(&called.steps);
                self.depth -= 1;
                self.flow = caller;
                result?;
            }
            Action::Comment { .. } => {}

            Action::Set { var, value, calc } => {
                let value = if *calc {
                    self.calc(value)?
                } else {
                    Value::Text(self.text(value)?)
                };
                self.set(var, value);
            }
            Action::ReadText { var, area } => {
                let (text, _) = self.host.read_text(*area)?;
                self.set(var, Value::Text(text));
            }
            Action::ReadColor { var, target } => {
                let (x, y) = self.await_target(target, "10")?;
                let color = self.host.pixel(x, y)?;
                self.set(var, Value::Text(color_text(color)));
            }
            Action::Ask {
                question,
                var,
                default,
            } => {
                let (question, default) = (self.text(question)?, self.text(default)?);
                let answer = self.ask(question, default)?;
                self.set(var, Value::parse(&answer));
            }
            Action::GetClipboard { var } => {
                let text = self.host.clipboard()?;
                self.set(var, Value::Text(text));
            }
            Action::SetClipboard { text } => {
                let text = self.text(text)?;
                self.host.set_clipboard(&text)?;
            }
            Action::ReadFile { path, var } => {
                let path = self.path(path)?;
                self.set(var, Value::Text(read_file(&path)?));
            }
            Action::WriteFile { path, text, append } => {
                let (path, text) = (self.path(path)?, self.text(text)?);
                write_file(&path, &text, *append)?;
            }

            Action::Open { what, args } => {
                let (what, args) = (self.path(what)?, self.text(args)?);
                self.host.open(&what, &args)?;
            }
            Action::Window { title, op, wait } => {
                let title = self.text(title)?;
                let limit = self.seconds(wait, 0.0)?;
                let started = Instant::now();
                let id = loop {
                    if let Some(w) = self.host.windows().into_iter().find(|w| w.matches(&title)) {
                        break w.id;
                    }
                    if started.elapsed() >= limit {
                        return Err(End::Step(format!("There is no window called \"{title}\"")));
                    }
                    self.sleep(Duration::from_millis(100))?;
                };
                self.host.window_op(id, *op)?;
                self.sleep(Duration::from_millis(80))?;
            }
            Action::Command { command, var } => {
                let command = self.text(command)?;
                let output = self.host.command(&command, self.state.stop_flag())?;
                if !var.is_empty() {
                    self.set(var, Value::Text(output.trim_end().to_owned()));
                }
            }
            Action::Http {
                method,
                url,
                body,
                var,
            } => {
                let (url, body) = (self.text(url)?, self.text(body)?);
                let (status, reply) = self.host.http(method, url.trim(), &body)?;
                if !var.is_empty() {
                    self.set(var, Value::Text(reply));
                    self.set(&format!("{var}.status"), Value::Num(f64::from(status)));
                }
                if status >= 400 {
                    return Err(End::Step(format!(
                        "The server answered with error {status}"
                    )));
                }
            }
            Action::Screenshot { path, area } => {
                let path = self.path(path)?;
                make_parent(&path)?;
                self.host.screenshot(*area, &path)?;
            }
            Action::Tell { text, how } => {
                let text = self.text(text)?;
                self.log(Level::Note, Some(step.id), text.clone());
                if *how == Tell::Notification {
                    self.host.notify(&self.state.name, &text);
                }
            }
            Action::PlaySound { sound } => self.host.sound(*sound),
        }
        Ok(Next::On)
    }

    fn ask(&mut self, question: String, default: String) -> Go<String> {
        let (reply, answer) = mpsc::channel();
        (self.launch.ask)(Ask {
            flow_name: self.state.name.clone(),
            question,
            default,
            reply,
        });
        loop {
            self.checkpoint()?;
            match answer.recv_timeout(Duration::from_millis(30)) {
                Ok(Some(text)) => return Ok(text),
                Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(End::Done(Outcome::Stopped));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// The variables to set for each round of a "for each".
    fn items(&mut self, var: &str, items: &Items) -> Res<Vec<Vec<(String, Value)>>> {
        let single = |values: Vec<Value>| {
            values
                .into_iter()
                .map(|v| vec![(var.to_owned(), v)])
                .collect()
        };
        Ok(match items {
            Items::Lines { text } => {
                let text = self.text(text)?;
                single(Value::Text(text).into_list())
            }
            Items::File { path } => {
                let path = self.path(path)?;
                single(Value::Text(read_file(&path)?).into_list())
            }
            Items::Calc { expr } => single(self.calc(expr)?.into_list()),
            Items::Csv { path } => {
                let path = self.path(path)?;
                let mut rows = parse_csv(&read_file(&path)?).into_iter();
                let header = rows.next().ok_or_else(|| format!("{path} is empty"))?;
                let names: Vec<String> = header.iter().map(|h| column_name(var, h)).collect();
                rows.map(|row| {
                    let mut set = vec![(var.to_owned(), Value::Text(row.join(", ")))];
                    set.extend(names.iter().enumerate().map(|(i, name)| {
                        let cell = row.get(i).map_or("", String::as_str);
                        (name.clone(), Value::parse(cell))
                    }));
                    set
                })
                .collect()
            }
            Items::Matches { look } => {
                let mut hits = self.find_image(look, true)?;
                // Reading order: rows from top to bottom, left to right within a row.
                let height = hits.first().map_or(1, |h| h.rect.h.max(1));
                hits.sort_by_key(|h| h.rect.x);
                hits.sort_by_key(|h| h.rect.y);
                let mut ordered: Vec<Hit> = Vec::with_capacity(hits.len());
                while !hits.is_empty() {
                    let top = hits[0].rect.y;
                    let (mut row, rest): (Vec<Hit>, Vec<Hit>) =
                        hits.into_iter().partition(|h| h.rect.y - top <= height / 2);
                    row.sort_by_key(|h| h.rect.x);
                    ordered.extend(row);
                    hits = rest;
                }
                ordered
                    .into_iter()
                    .map(|hit| {
                        let (x, y) = hit.rect.center();
                        let (x, y) = (Value::Num(f64::from(x)), Value::Num(f64::from(y)));
                        vec![
                            (var.to_owned(), Value::List(vec![x.clone(), y.clone()])),
                            (format!("{var}.x"), x.clone()),
                            (format!("{var}.y"), y.clone()),
                            // So "the thing just found" is this one.
                            ("found.x".to_owned(), x),
                            ("found.y".to_owned(), y),
                        ]
                    })
                    .collect()
            }
        })
    }
}

/// `%NAME%` -> its value; unknown names stay.
fn expand_env(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('%') {
        let after = &rest[open + 1..];
        let value = after
            .find('%')
            .and_then(|end| std::env::var(&after[..end]).ok().map(|v| (v, end)));
        out.push_str(&rest[..open]);
        if let Some((value, end)) = value {
            out.push_str(&value);
            rest = &after[end + 1..];
        } else {
            out.push('%');
            rest = after;
        }
    }
    out + rest
}

fn read_file(path: &str) -> Res<String> {
    let bytes = std::fs::read(path).map_err(|e| file_error("read", path, &e))?;
    // Excel saves "Unicode text" as UTF-16.
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return Ok(String::from_utf16_lossy(&units));
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    Ok(match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        // Older programs write one byte per letter.
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    })
}

fn file_error(verb: &str, path: &str, error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::NotFound => format!("There is no file {path}"),
        std::io::ErrorKind::PermissionDenied => format!("Windows does not allow to {verb} {path}"),
        _ => format!("Could not {verb} {path}: {error}"),
    }
}

fn make_parent(path: &str) -> Res {
    if let Some(dir) = std::path::Path::new(path).parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir).map_err(|e| file_error("create", path, &e))?;
    }
    Ok(())
}

fn write_file(path: &str, text: &str, append: bool) -> Res {
    use std::io::Write;
    make_parent(path)?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(path)
        .map_err(|e| file_error("write", path, &e))?;
    let mut text = text.to_owned();
    if append && !text.ends_with('\n') {
        text.push('\n');
    }
    file.write_all(text.as_bytes())
        .map_err(|e| file_error("write", path, &e))
}

/// `row` + "E-mail address" -> `row.E_mail_address`
fn column_name(var: &str, header: &str) -> String {
    let mut name: String = header
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    if name.is_empty() || !name.starts_with(char::is_alphabetic) {
        name.insert_str(0, "col_");
    }
    format!("{var}.{name}")
}

/// Comma, semicolon or tab separated, with quoted cells.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let first = text.lines().next().unwrap_or("");
    let separator = [',', ';', '\t']
        .into_iter()
        .max_by_key(|sep| first.matches(*sep).count())
        .unwrap_or(',');
    let mut rows = Vec::new();
    let (mut row, mut cell, mut quoted) = (Vec::new(), String::new(), false);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' if quoted || cell.trim().is_empty() => quoted = !quoted,
            c if c == separator && !quoted => row.push(std::mem::take(&mut cell).trim().to_owned()),
            '\r' if !quoted => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell).trim().to_owned());
                rows.push(std::mem::take(&mut row));
            }
            c => cell.push(c),
        }
    }
    row.push(cell.trim().to_owned());
    rows.push(row);
    rows.retain(|row| row.iter().any(|cell| !cell.is_empty()));
    rows
}

/// Finds a phrase among the words of the screen, tolerating how OCR splits words.
pub fn find_phrase(words: &[Word], phrase: &str) -> Option<Rect> {
    let squash = |t: &str| normalize_text(t).replace(' ', "");
    let wanted = squash(phrase);
    if wanted.is_empty() {
        return None;
    }
    let texts: Vec<String> = words.iter().map(|w| squash(&w.text)).collect();
    let mut best: Option<(usize, usize)> = None;
    for start in 0..texts.len() {
        let mut joined = String::new();
        for (end, text) in texts.iter().enumerate().skip(start) {
            joined.push_str(text);
            if joined.contains(&wanted) {
                // Fewest extra letters wins: "Save" beats "Autosave settings".
                let extra = joined.len() - wanted.len();
                if best.is_none_or(|(_, e)| extra < e) {
                    best = Some((start * 100_000 + end, extra));
                }
                break;
            }
            if joined.len() > wanted.len() * 3 + 40 {
                break;
            }
        }
    }
    let (span, _) = best?;
    let hits = &words[span / 100_000..=span % 100_000];
    let left = hits.iter().map(|w| w.rect.x).min()?;
    let top = hits.iter().map(|w| w.rect.y).min()?;
    let right = hits.iter().map(|w| w.rect.x + w.rect.w).max()?;
    let bottom = hits.iter().map(|w| w.rect.y + w.rect.h).max()?;
    Some(Rect::new(left, top, right - left, bottom - top))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn csv_dialects() {
        assert_eq!(
            parse_csv("name;mail\r\n\"Ann; B\";a@b\r\n\r\nBob;\"say \"\"hi\"\"\"\r\n"),
            [
                vec!["name", "mail"],
                vec!["Ann; B", "a@b"],
                vec!["Bob", "say \"hi\""]
            ]
        );
        assert_eq!(
            parse_csv("a,b\n\"x\ny\",2"),
            [vec!["a", "b"], vec!["x\ny", "2"]]
        );
        assert_eq!(column_name("row", "E-mail address"), "row.E_mail_address");
        assert_eq!(column_name("row", "2nd"), "row.col_2nd");
    }

    #[test]
    fn phrases_across_words() {
        let word = |t: &str, x| Word {
            text: t.into(),
            rect: Rect::new(x, 10, 40, 12),
        };
        let words = [
            word("Autosave", 0),
            word("Save", 50),
            word("As...", 100),
            word("Quit", 150),
        ];
        assert_eq!(find_phrase(&words, "save"), Some(Rect::new(50, 10, 40, 12)));
        assert_eq!(
            find_phrase(&words, "Save as"),
            Some(Rect::new(50, 10, 90, 12))
        );
        assert_eq!(
            find_phrase(&words, "SaveAs"),
            Some(Rect::new(50, 10, 90, 12))
        );
        assert_eq!(find_phrase(&words, "Open"), None);
        assert_eq!(find_phrase(&words, "..."), None);
    }

    #[test]
    fn environment_names_in_paths() {
        assert!(!expand_env("%USERPROFILE%\\x").contains('%'));
        assert_eq!(expand_env("100% of %NOPE_X% it"), "100% of %NOPE_X% it");
    }
}
