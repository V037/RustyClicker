//! Steps as readable sentences, for the editor, the log and error messages.

use super::model::*;

/// Groups of actions, each with its own color and place in the "add step" menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Mouse,
    Keyboard,
    Wait,
    Logic,
    Data,
    System,
    Note,
}

pub fn kind(action: &Action) -> Kind {
    match action {
        Action::Click { .. }
        | Action::Move { .. }
        | Action::Drag { .. }
        | Action::Scroll { .. } => Kind::Mouse,
        Action::Type { .. } | Action::Keys { .. } => Kind::Keyboard,
        Action::Wait { .. } | Action::WaitUntil { .. } => Kind::Wait,
        Action::If { .. }
        | Action::Repeat { .. }
        | Action::While { .. }
        | Action::ForEach { .. }
        | Action::Break
        | Action::Continue
        | Action::Stop { .. }
        | Action::Call { .. } => Kind::Logic,
        Action::Set { .. }
        | Action::ReadText { .. }
        | Action::ReadColor { .. }
        | Action::Ask { .. }
        | Action::GetClipboard { .. }
        | Action::SetClipboard { .. }
        | Action::ReadFile { .. }
        | Action::WriteFile { .. } => Kind::Data,
        Action::Open { .. }
        | Action::Window { .. }
        | Action::Command { .. }
        | Action::Http { .. }
        | Action::Screenshot { .. }
        | Action::Tell { .. }
        | Action::PlaySound { .. } => Kind::System,
        Action::Comment { .. } | Action::Group { .. } => Kind::Note,
    }
}

/// A piece of a sentence.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Word(String),
    /// Something the user chose; shown emphasized.
    Value(String),
    /// An image, by id; shown as a thumbnail.
    Image(String),
    /// A `#rrggbb` color.
    Color(String),
}

struct Sentence(Vec<Part>);

impl Sentence {
    fn w(mut self, text: &str) -> Self {
        self.0.push(Part::Word(text.to_owned()));
        self
    }
    fn v(mut self, text: impl AsRef<str>) -> Self {
        let text = text.as_ref().trim();
        let mut line = text.lines().next().unwrap_or("").to_owned();
        if line.chars().count() > 60 {
            line = line.chars().take(57).collect::<String>() + "…";
        } else if text.lines().count() > 1 {
            line.push_str(" …");
        }
        self.0.push(Part::Value(if line.is_empty() {
            "…".to_owned()
        } else {
            line
        }));
        self
    }
    fn add(mut self, parts: Vec<Part>) -> Self {
        self.0.extend(parts);
        self
    }
    fn when(self, yes: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if yes { f(self) } else { self }
    }
}

fn s(text: &str) -> Sentence {
    Sentence(Vec::new()).w(text)
}

/// `90` -> "1.5 min", `0.25` -> "250 ms"; calculations stay as they are.
pub fn pretty_seconds(src: &str) -> String {
    let Ok(n) = src.trim().parse::<f64>() else {
        return src.trim().to_owned();
    };
    let short = |n: f64| crate::expr::Value::Num((n * 100.0).round() / 100.0).to_string();
    match n {
        n if n > 0.0 && n < 1.0 => format!("{} ms", short(n * 1000.0)),
        n if n >= 3600.0 => format!("{} h", short(n / 3600.0)),
        n if n >= 60.0 => format!("{} min", short(n / 60.0)),
        n => format!("{} s", short(n)),
    }
}

fn area(area: &Area) -> Vec<Part> {
    match area {
        Area::Everywhere => Vec::new(),
        Area::Window => s("in the active window").0,
        Area::Rect { .. } => s("in an area").0,
    }
}

fn target(target: &Target) -> Vec<Part> {
    match target {
        Target::Cursor => s("where the mouse is").0,
        Target::Point { x, y, window } => {
            s("at")
                .v(format!("{}, {}", x.trim(), y.trim()))
                .when(*window, |s| s.w("in the window"))
                .0
        }
        Target::Image { look, .. } => vec![Part::Image(look.image.clone())],
        Target::Text { text, .. } => s("the text").v(text).0,
        Target::Color { color, .. } => vec![Part::Color(color.clone())],
        Target::Last => s("the thing just found").0,
    }
}

/// After "from" and "to" a point needs no "at".
fn place(t: &Target) -> Vec<Part> {
    let mut parts = target(t);
    if matches!(t, Target::Point { .. }) {
        parts.remove(0);
    }
    parts
}

fn check(test: &Test) -> Vec<Part> {
    let not = test.not;
    let is = |yes: &str, no: &str| if not { no.to_owned() } else { yes.to_owned() };
    match &test.check {
        Check::Image { look } => {
            Sentence(vec![Part::Image(look.image.clone())])
                .w(&is("is visible", "is not visible"))
                .add(area(&look.area))
                .0
        }
        Check::Text { text, area: a } => {
            s("the text")
                .v(text)
                .w(&is("is visible", "is not visible"))
                .add(area(a))
                .0
        }
        Check::Pixel { x, y, color, .. } => {
            let mut parts = s("the pixel at")
                .v(format!("{}, {}", x.trim(), y.trim()))
                .w(&is("is", "is not"))
                .0;
            parts.push(Part::Color(color.clone()));
            parts
        }
        Check::Window { title, active } => {
            s("window")
                .v(title)
                .w(&match active {
                    true => is("is active", "is not active"),
                    false => is("is open", "is not open"),
                })
                .0
        }
        Check::KeyHeld { key } => {
            s("")
                .v(key.to_string())
                .w(&is("is held down", "is not held down"))
                .0
        }
        Check::FileExists { path } => s("file").v(path).w(&is("exists", "does not exist")).0,
        Check::Calc { expr } => s(&is("", "not")).v(expr).0,
    }
}

fn cond(cond: &Cond) -> Vec<Part> {
    let mut parts = Vec::new();
    for (i, test) in cond.tests.iter().enumerate() {
        if i > 0 {
            parts.push(Part::Word(if cond.all { "and" } else { "or" }.to_owned()));
        }
        parts.extend(check(test));
    }
    if parts.is_empty() {
        parts.push(Part::Value("…".to_owned()));
    }
    parts
}

fn button(button: Button) -> &'static str {
    match button {
        Button::Left => "",
        Button::Right => "Right-",
        Button::Middle => "Middle-",
    }
}

/// The step as a sentence. `flow_name` resolves the name of a called flow.
pub fn describe(action: &Action, flow_name: &dyn Fn(&str) -> Option<String>) -> Vec<Part> {
    let once = |times: &str| matches!(times.trim(), "" | "1");
    let sentence = match action {
        Action::Click {
            target: t,
            button: b,
            kind,
            times,
            ..
        } => {
            let verb = match kind {
                ClickKind::Single => format!("{}click", button(*b)),
                ClickKind::Double => format!("{}double-click", button(*b)),
                ClickKind::Down => format!("{}press and hold", button(*b)),
                ClickKind::Up => format!("{}release", button(*b)),
            };
            let mut verb = verb.to_lowercase();
            verb[..1].make_ascii_uppercase();
            s(&verb)
                .add(target(t))
                .when(!once(times), |s| s.v(times.trim()).w("times"))
        }
        Action::Move {
            target: t, seconds, ..
        } => s("Move the mouse to")
            .add(place(t))
            .when(!matches!(seconds.trim(), "" | "0"), |s| {
                s.w("over").v(pretty_seconds(seconds))
            }),
        Action::Drag { from, to, .. } => s("Drag from").add(place(from)).w("to").add(place(to)),
        Action::Scroll { amount, sideways } => {
            let back = amount.trim().starts_with('-');
            let way = match (sideways, back) {
                (false, false) => "Scroll down",
                (false, true) => "Scroll up",
                (true, false) => "Scroll right",
                (true, true) => "Scroll left",
            };
            let amount = amount.trim().trim_start_matches('-');
            s(way)
                .v(amount)
                .w(if amount == "1" { "notch" } else { "notches" })
        }
        Action::Type { text, paste, .. } => s(if *paste { "Paste" } else { "Type" }).v(text),
        Action::Keys { keys, kind, times } => s(match kind {
            KeyKind::Press => "Press",
            KeyKind::Down => "Hold down",
            KeyKind::Up => "Release",
        })
        .v(keys.to_string())
        .when(!once(times), |s| s.v(times.trim()).w("times")),
        Action::Wait { seconds, up_to } => {
            let s = s("Wait").v(pretty_seconds(seconds));
            if up_to.trim().is_empty() {
                s
            } else {
                s.w("to").v(pretty_seconds(up_to))
            }
        }
        Action::WaitUntil { cond: c, timeout } => s("Wait until")
            .add(cond(c))
            .when(!timeout.trim().is_empty(), |s| {
                s.w("for up to").v(pretty_seconds(timeout))
            }),
        Action::If { cond: c, .. } => s("If").add(cond(c)),
        Action::Repeat { times, .. } if times.trim().is_empty() => s("Repeat until stopped"),
        Action::Repeat { times, .. } => s("Repeat").v(times).w("times"),
        Action::While { cond: c, .. } => s("While").add(cond(c)),
        Action::ForEach { var, items, .. } => {
            let s = s("For each").v(var).w("in");
            match items {
                Items::Lines { text } => {
                    let n = text.lines().filter(|l| !l.trim().is_empty()).count();
                    s.v(format!("{n} lines"))
                }
                Items::File { path } | Items::Csv { path } => s.v(path),
                Items::Calc { expr } => s.v(expr),
                Items::Matches { look } => s
                    .w("every")
                    .add(vec![Part::Image(look.image.clone())])
                    .w("on screen"),
            }
        }
        Action::Group { name, .. } => s("").v(name),
        Action::Break => s("Leave the loop"),
        Action::Continue => s("Skip to the next round"),
        Action::Stop { message } => {
            s("Stop the flow").when(!message.trim().is_empty(), |s| s.v(message))
        }
        Action::Call { flow } => s("Run flow").v(flow_name(flow).unwrap_or_else(|| "…".to_owned())),
        Action::Comment { text } => s(text.lines().next().unwrap_or("")),
        Action::Set { var, value, .. } => s("Set").v(var).w("to").v(value),
        Action::ReadText { var, area: a } => s("Read text").add(area(a)).w("into").v(var),
        Action::ReadColor { var, target: t } => s("Read the color").add(target(t)).w("into").v(var),
        Action::Ask { question, var, .. } => s("Ask").v(question).w("and keep it in").v(var),
        Action::GetClipboard { var } => s("Keep the clipboard in").v(var),
        Action::SetClipboard { text } => s("Copy").v(text).w("to the clipboard"),
        Action::ReadFile { path, var } => s("Read file").v(path).w("into").v(var),
        Action::WriteFile { path, text, append } => s(if *append { "Add" } else { "Write" })
            .v(text)
            .w("to file")
            .v(path),
        Action::Open { what, .. } => s("Open").v(what),
        Action::Window { title, op, .. } => s(match op {
            WindowOp::Focus => "Switch to window",
            WindowOp::Minimize => "Minimize window",
            WindowOp::Maximize => "Maximize window",
            WindowOp::Restore => "Restore window",
            WindowOp::Close => "Close window",
            WindowOp::Place { .. } => "Move and resize window",
        })
        .v(title),
        Action::Command { command, var } => s("Run command")
            .v(command)
            .when(!var.is_empty(), |s| s.w("into").v(var)),
        Action::Http {
            method, url, var, ..
        } => s("Web request")
            .v(format!("{method} {url}"))
            .when(!var.is_empty(), |s| s.w("into").v(var)),
        Action::Screenshot { path, area: a } => s("Save a screenshot").add(area(a)).w("to").v(path),
        Action::Tell { text, how } => s(match how {
            Tell::Notification => "Notify",
            Tell::Log => "Log",
        })
        .v(text),
        Action::PlaySound { sound } => s("Play the")
            .v(match sound {
                Sound::Done => "done",
                Sound::Alert => "alert",
                Sound::Error => "error",
            })
            .w("sound"),
    };
    sentence
        .0
        .into_iter()
        .filter(|p| !matches!(p, Part::Word(w) if w.is_empty()))
        .collect()
}

/// A trigger in a few words, for the chips in the header and sidebar.
pub fn trigger_text(when: &When) -> String {
    match when {
        When::Hotkey { keys } if keys.is_set() => keys.to_string(),
        When::Hotkey { .. } => "no key yet".to_owned(),
        When::Every { minutes } => {
            format!("every {}", pretty_seconds(&(minutes * 60.0).to_string()))
        }
        When::Daily { hour, minute, days } => {
            const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            let which = match days & 0x7F {
                0x7F => "daily".to_owned(),
                0x1F => "weekdays".to_owned(),
                0x60 => "weekends".to_owned(),
                0 => "never".to_owned(),
                days => (0..7)
                    .filter(|d| days & (1 << d) != 0)
                    .map(|d| NAMES[d])
                    .collect::<Vec<_>>()
                    .join(" "),
            };
            format!("{which} {hour:02}:{minute:02}")
        }
        When::WindowOpens { title } => format!("when \"{title}\" opens"),
        When::ClipboardChanges => "on copy".to_owned(),
        When::AppStarts => "at launch".to_owned(),
    }
}

/// The sentence as plain text; `image_name` names the images.
pub fn plain(parts: &[Part], image_name: &dyn Fn(&str) -> Option<String>) -> String {
    parts
        .iter()
        .map(|part| match part {
            Part::Word(t) | Part::Value(t) | Part::Color(t) => t.clone(),
            Part::Image(id) => image_name(id).unwrap_or_else(|| "(no image)".to_owned()),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(action: Action) -> String {
        plain(&describe(&action, &|_| None), &|_| Some("Save".into()))
    }

    #[test]
    fn sentences_read_naturally() {
        let look = Look {
            image: "x".into(),
            ..Look::default()
        };
        assert_eq!(
            text(Action::Click {
                target: Target::Image {
                    look: look.clone(),
                    dx: 0,
                    dy: 0
                },
                button: Button::Right,
                kind: ClickKind::Double,
                times: "3".into(),
                wait: "10".into(),
            }),
            "Right-double-click Save 3 times"
        );
        assert_eq!(
            text(Action::If {
                cond: Cond {
                    all: false,
                    tests: vec![
                        Check::Image { look }.into(),
                        Test {
                            not: true,
                            check: Check::Calc {
                                expr: "n > 3".into()
                            }
                        },
                    ],
                },
                yes: vec![],
                no: vec![],
            }),
            "If Save is visible or not n > 3"
        );
        assert_eq!(
            text(Action::Wait {
                seconds: "0.25".into(),
                up_to: "90".into()
            }),
            "Wait 250 ms to 1.5 min"
        );
        assert_eq!(
            text(Action::Scroll {
                amount: "-3".into(),
                sideways: false
            }),
            "Scroll up 3 notches"
        );
        assert_eq!(
            text(Action::Repeat {
                times: " ".into(),
                body: vec![]
            }),
            "Repeat until stopped"
        );
    }

    #[test]
    fn trigger_chips() {
        let daily = |days| {
            trigger_text(&When::Daily {
                hour: 9,
                minute: 5,
                days,
            })
        };
        assert_eq!(daily(0x7F), "daily 09:05");
        assert_eq!(daily(0b101), "Mon Wed 09:05");
        assert_eq!(trigger_text(&When::Every { minutes: 0.5 }), "every 30 s");
    }
}
