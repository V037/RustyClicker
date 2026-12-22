//! Finds mistakes before a flow runs: missing images, unknown variables, typos in
//! calculations. The editor marks the steps; running is refused with the same message.

use super::model::*;
use crate::expr;
use std::collections::BTreeSet;

/// Variables that always exist: name and what they hold.
pub const BUILT_IN_VARS: &[(&str, &str)] = &[
    ("round", "Which round of the innermost loop this is, from 1"),
    ("ok", "Did the last step work?"),
    ("error", "What went wrong last"),
    ("found.x", "Where the last search found something"),
    ("found.y", "Where the last search found something"),
    ("mouse.x", "Mouse position"),
    ("mouse.y", "Mouse position"),
    ("clipboard", "Copied text"),
    ("window", "Title of the active window"),
];

/// Every variable a flow can use: declared ones, and those its steps fill in.
/// A name ending in `.*` stands for a whole family (CSV columns).
pub fn known_vars(flow: &Flow) -> BTreeSet<String> {
    fn visit(steps: &[Step], out: &mut BTreeSet<String>) {
        for step in steps {
            match &step.action {
                Action::Set { var, .. }
                | Action::ReadText { var, .. }
                | Action::ReadColor { var, .. }
                | Action::Ask { var, .. }
                | Action::GetClipboard { var }
                | Action::ReadFile { var, .. }
                | Action::Command { var, .. } => {
                    out.insert(var.clone());
                }
                Action::Http { var, .. } if !var.is_empty() => {
                    out.insert(var.clone());
                    out.insert(format!("{var}.status"));
                }
                Action::ForEach { var, items, .. } => {
                    out.insert(var.clone());
                    match items {
                        Items::Csv { .. } => {
                            out.insert(format!("{var}.*"));
                        }
                        Items::Matches { .. } => {
                            out.insert(format!("{var}.x"));
                            out.insert(format!("{var}.y"));
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            for body in step.action.bodies() {
                visit(body, out);
            }
        }
    }
    let mut out: BTreeSet<String> = flow.vars.iter().map(|v| v.name.clone()).collect();
    visit(&flow.steps, &mut out);
    out.remove("");
    out
}

/// Does the flow run other flows? Their variables are shared, so unknown names may be fine.
fn calls_others(steps: &[Step]) -> bool {
    steps.iter().any(|step| {
        matches!(step.action, Action::Call { .. })
            || step
                .action
                .bodies()
                .into_iter()
                .any(|body| calls_others(body))
    })
}

struct Checker<'a> {
    flow: &'a Flow,
    known: &'a BTreeSet<String>,
    lenient: bool,
}

type Check1 = Result<(), String>;

impl Checker<'_> {
    fn vars(&self, used: Vec<String>) -> Check1 {
        for name in used {
            let known = BUILT_IN_VARS
                .iter()
                .any(|(b, _)| name.eq_ignore_ascii_case(b))
                || self.known.iter().any(|k| {
                    k.eq_ignore_ascii_case(&name)
                        || k.strip_suffix('*').is_some_and(|family| {
                            name.to_lowercase().starts_with(&family.to_lowercase())
                        })
                });
            if !known && !self.lenient {
                return Err(format!(
                    "Nothing sets a variable called \"{name}\". For plain text use \"quotes\"."
                ));
            }
        }
        Ok(())
    }

    fn calc(&self, what: &str, src: &str) -> Check1 {
        if src.trim().is_empty() {
            return Err(format!("{what} is empty."));
        }
        let used = expr::check(src).map_err(|e| format!("{what}: {e}."))?;
        self.vars(used)
    }

    fn calc_or_empty(&self, what: &str, src: &str) -> Check1 {
        if src.trim().is_empty() {
            Ok(())
        } else {
            self.calc(what, src)
        }
    }

    fn text(&self, src: &str) -> Check1 {
        self.vars(expr::template_vars(src))
    }

    fn text_needed(&self, what: &str, src: &str) -> Check1 {
        if src.trim().is_empty() {
            return Err(format!("{what} is empty."));
        }
        self.text(src)
    }

    fn name(&self, var: &str) -> Check1 {
        if var.is_empty() {
            return Err("Choose a name for the variable.".to_owned());
        }
        if !expr::valid_name(var) {
            return Err(format!(
                "\"{var}\" cannot be a variable name. Use letters, digits and _ without spaces."
            ));
        }
        Ok(())
    }

    fn look(&self, look: &Look) -> Check1 {
        if look.image.is_empty() {
            return Err("Capture or choose an image.".to_owned());
        }
        if !self.flow.images.contains_key(&look.image) {
            return Err("The image is missing. Capture it again.".to_owned());
        }
        Ok(())
    }

    fn color(&self, color: &str) -> Check1 {
        parse_color(color)
            .map(|_| ())
            .ok_or_else(|| "Pick a color.".to_owned())
    }

    fn target(&self, target: &Target) -> Check1 {
        match target {
            Target::Cursor | Target::Last => Ok(()),
            Target::Point { x, y, .. } => {
                if x.trim().is_empty() && y.trim().is_empty() {
                    return Err("Pick a point on the screen.".to_owned());
                }
                self.calc("X", x)?;
                self.calc("Y", y)
            }
            Target::Image { look, .. } => self.look(look),
            Target::Text { text, .. } => self.text_needed("The text to look for", text),
            Target::Color { color, .. } => self.color(color),
        }
    }

    fn cond(&self, cond: &Cond) -> Check1 {
        if cond.tests.is_empty() {
            return Err("Add a condition.".to_owned());
        }
        for test in &cond.tests {
            match &test.check {
                Check::Image { look } => self.look(look)?,
                Check::Text { text, .. } => self.text_needed("The text to look for", text)?,
                Check::Pixel { x, y, color, .. } => {
                    if x.trim().is_empty() && y.trim().is_empty() {
                        return Err("Pick a pixel on the screen.".to_owned());
                    }
                    self.calc("X", x)?;
                    self.calc("Y", y)?;
                    self.color(color)?;
                }
                Check::Window { title, .. } => self.text_needed("The window title", title)?,
                Check::KeyHeld { key } if !key.is_set() => {
                    return Err("Choose a key.".to_owned());
                }
                Check::KeyHeld { .. } => {}
                Check::FileExists { path } => self.text_needed("The file", path)?,
                Check::Calc { expr } => self.calc("The calculation", expr)?,
            }
        }
        Ok(())
    }

    fn action(&self, action: &Action, in_loop: bool) -> Check1 {
        match action {
            Action::Click {
                target,
                times,
                wait,
                ..
            } => {
                self.target(target)?;
                self.calc_or_empty("Times", times)?;
                self.calc_or_empty("Give up after", wait)
            }
            Action::Move {
                target,
                seconds,
                wait,
            } => {
                self.target(target)?;
                self.calc_or_empty("Duration", seconds)?;
                self.calc_or_empty("Give up after", wait)
            }
            Action::Drag {
                from,
                to,
                seconds,
                wait,
            } => {
                self.target(from)?;
                self.target(to)?;
                self.calc_or_empty("Duration", seconds)?;
                self.calc_or_empty("Give up after", wait)
            }
            Action::Scroll { amount, .. } => self.calc("Notches", amount),
            Action::Type { text, delay, .. } => {
                self.text_needed("The text", text)?;
                self.calc_or_empty("Delay", delay)
            }
            Action::Keys { keys, times, .. } => {
                if !keys.is_set() {
                    return Err("Choose which keys to press.".to_owned());
                }
                self.calc_or_empty("Times", times)
            }
            Action::Wait { seconds, up_to } => {
                self.calc("Seconds", seconds)?;
                self.calc_or_empty("Up to", up_to)
            }
            Action::WaitUntil { cond, timeout } => {
                self.cond(cond)?;
                self.calc_or_empty("Give up after", timeout)
            }
            Action::If { cond, .. } | Action::While { cond, .. } => self.cond(cond),
            Action::Repeat { times, .. } => self.calc_or_empty("Times", times),
            Action::ForEach { var, items, .. } => {
                self.name(var)?;
                match items {
                    Items::Lines { text } => self.text_needed("The list", text),
                    Items::File { path } | Items::Csv { path } => {
                        self.text_needed("The file", path)
                    }
                    Items::Calc { expr } => self.calc("The list", expr),
                    Items::Matches { look } => self.look(look),
                }
            }
            Action::Break | Action::Continue if !in_loop => {
                Err("This only works inside a loop.".to_owned())
            }
            Action::Break | Action::Continue | Action::Group { .. } | Action::Comment { .. } => {
                Ok(())
            }
            Action::Stop { message } => self.text(message),
            Action::Call { flow } if flow.is_empty() => Err("Choose a flow to run.".to_owned()),
            Action::Call { .. } => Ok(()),
            Action::Set { var, value, calc } => {
                self.name(var)?;
                if *calc {
                    self.calc("The value", value)
                } else {
                    self.text(value)
                }
            }
            Action::ReadText { var, .. } | Action::GetClipboard { var } => self.name(var),
            Action::ReadColor { var, target } => {
                self.name(var)?;
                self.target(target)
            }
            Action::Ask {
                question,
                var,
                default,
            } => {
                self.text_needed("The question", question)?;
                self.name(var)?;
                self.text(default)
            }
            Action::SetClipboard { text } => self.text(text),
            Action::ReadFile { path, var } => {
                self.text_needed("The file", path)?;
                self.name(var)
            }
            Action::WriteFile { path, text, .. } => {
                self.text_needed("The file", path)?;
                self.text(text)
            }
            Action::Open { what, args } => {
                self.text_needed("What to open", what)?;
                self.text(args)
            }
            Action::Window { title, wait, .. } => {
                self.text_needed("The window title", title)?;
                self.calc_or_empty("Wait for it", wait)
            }
            Action::Command { command, var } => {
                self.text_needed("The command", command)?;
                if var.is_empty() {
                    Ok(())
                } else {
                    self.name(var)
                }
            }
            Action::Http { url, body, var, .. } => {
                self.text_needed("The address", url)?;
                self.text(body)?;
                if var.is_empty() {
                    Ok(())
                } else {
                    self.name(var)
                }
            }
            Action::Screenshot { path, .. } => self.text_needed("The file", path),
            Action::Tell { text, .. } => self.text_needed("The message", text),
            Action::PlaySound { .. } => Ok(()),
        }
    }

    fn all(&self, steps: &[Step], in_loop: bool, out: &mut Vec<(StepId, String)>) {
        for step in steps.iter().filter(|step| step.enabled) {
            if let Err(problem) = self.action(&step.action, in_loop) {
                out.push((step.id, problem));
            }
            for body in step.action.bodies() {
                self.all(body, in_loop || step.action.is_loop(), out);
            }
        }
    }
}

/// Everything wrong with a flow, in step order. Disabled steps are not checked.
pub fn problems(flow: &Flow) -> Vec<(StepId, String)> {
    problems_with(flow, BTreeSet::new())
}

/// Like [`problems`], for a flow called while `extra` variables exist.
pub fn problems_with(flow: &Flow, extra: BTreeSet<String>) -> Vec<(StepId, String)> {
    let mut known = known_vars(flow);
    known.extend(extra);
    let checker = Checker {
        flow,
        known: &known,
        lenient: calls_others(&flow.steps),
    };
    let mut out = Vec::new();
    checker.all(&flow.steps, false, &mut out);
    out
}

/// `#rrggbb` to RGB.
pub fn parse_color(color: &str) -> Option<[u8; 3]> {
    let hex = color.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let n = u32::from_str_radix(hex, 16).ok()?;
    Some([(n >> 16) as u8, (n >> 8) as u8, n as u8])
}

pub fn color_text([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(var: &str, value: &str) -> Step {
        Action::Set {
            var: var.into(),
            value: value.into(),
            calc: true,
        }
        .into()
    }

    #[test]
    fn finds_mistakes_and_accepts_good_steps() {
        let mut flow = Flow::new("t");
        flow.vars.push(VarDecl {
            name: "Start".into(),
            ..VarDecl::default()
        });
        flow.steps = vec![
            set("a", "start + round"),
            set("a", "b + 1"),
            set("a b", "1"),
            Action::Break.into(),
            Action::ForEach {
                var: "row".into(),
                items: Items::Csv {
                    path: "x.csv".into(),
                },
                body: vec![
                    Action::Type {
                        text: "{row.email}".into(),
                        paste: false,
                        delay: String::new(),
                    }
                    .into(),
                    Action::Continue.into(),
                    set("a", "raw.email"),
                ],
            }
            .into(),
        ];
        let found = problems(&flow);
        let texts: Vec<&str> = found.iter().map(|(_, p)| p.as_str()).collect();
        assert_eq!(texts.len(), 4, "{texts:?}");
        assert!(texts[0].contains("\"b\""));
        assert!(texts[1].contains("cannot be a variable name"));
        assert!(texts[2].contains("inside a loop"));
        assert!(texts[3].contains("raw.email"));

        flow.steps[1].enabled = false;
        assert_eq!(problems(&flow).len(), 3);
    }

    #[test]
    fn colors() {
        assert_eq!(parse_color("#FF8000"), Some([255, 128, 0]));
        assert_eq!(color_text([255, 128, 0]), "#FF8000");
        assert_eq!(parse_color("red"), None);
    }
}
