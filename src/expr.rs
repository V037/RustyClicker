//! The expression language behind every variable-aware field.
//!
//! Two entry points:
//! - [`eval`] for calculation fields: `count + 1`, `random(1, 3)`, `gold >= 500 and ok`.
//! - [`render`] for text fields: plain text with `{expression}` holes: `Hello {name}!`.
//!   Braces that do not hold a valid expression (JSON, code) are left as they are.
//!
//! Values are loosely typed on purpose: text read from the screen ("1,250") takes part in
//! arithmetic and comparisons as a number whenever it looks like one.

use std::cell::Cell;
use std::fmt;
use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Num(f64),
    Text(String),
    Bool(bool),
    List(Vec<Value>),
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => write!(f, "{}", *n as i64),
            Self::Num(n) => {
                let text = format!("{n:.6}");
                f.write_str(text.trim_end_matches('0').trim_end_matches('.'))
            }
            Self::Text(t) => f.write_str(t),
            Self::Bool(b) => write!(f, "{b}"),
            Self::List(items) => {
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{item}")?;
                }
                Ok(())
            }
        }
    }
}

impl Value {
    /// What a user typed into a "starting value" box: a number if it looks like one.
    pub fn parse(text: &str) -> Self {
        match text.trim() {
            "true" => Self::Bool(true),
            "false" => Self::Bool(false),
            _ => match plain_number(text) {
                // Keep things like "007" or phone numbers as text.
                Some(n) if Self::Num(n).to_string() == text.trim() => Self::Num(n),
                _ => Self::Text(text.to_owned()),
            },
        }
    }

    pub fn as_num(&self) -> Option<f64> {
        match self {
            Self::Num(n) => Some(*n),
            Self::Bool(b) => Some(f64::from(u8::from(*b))),
            // A variable nothing has been put into yet counts as 0.
            Self::Text(t) if t.is_empty() => Some(0.0),
            Self::Text(t) => plain_number(t),
            Self::List(_) => None,
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Self::Num(n) => *n != 0.0,
            Self::Text(t) => !t.is_empty() && !t.eq_ignore_ascii_case("false") && t != "0",
            Self::Bool(b) => *b,
            Self::List(l) => !l.is_empty(),
        }
    }

    /// The value as a list: text becomes its non-empty lines.
    pub fn into_list(self) -> Vec<Self> {
        match self {
            Self::List(items) => items,
            Self::Text(text) => text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(Self::parse)
                .collect(),
            other => vec![other],
        }
    }
}

/// `"1,250.5"` -> 1250.5; anything with other characters is not a number.
fn plain_number(text: &str) -> Option<f64> {
    let text = text.trim();
    if text.is_empty()
        || !text
            .bytes()
            .all(|b| b.is_ascii_digit() || b"+-.,".contains(&b))
    {
        return None;
    }
    if text.contains(',') {
        // Only as thousands separators.
        let whole = text.split('.').next().unwrap_or(text);
        let mut groups = whole.trim_start_matches(['+', '-']).split(',');
        let first = groups.next()?;
        if first.is_empty() || first.len() > 3 || !groups.all(|g| g.len() == 3) {
            return None;
        }
    }
    text.replace(',', "").parse().ok()
}

/// Looks variables up by name.
pub type Env<'a> = &'a dyn Fn(&str) -> Option<Value>;

// ---------------------------------------------------------------- parsing

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Num(f64),
    Text(String),
    Name(String),
    Op(&'static str),
}

const OPS: [&str; 24] = [
    "==", "!=", "<=", ">=", "&&", "||", "<>", "+", "-", "*", "/", "%", "&", "<", ">", "=", "!",
    "(", ")", ",", "?", ":", "[", "]",
];

fn lex(src: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            tokens.push(Token::Num(
                text.parse()
                    .map_err(|_| format!("\"{text}\" is not a number"))?,
            ));
        } else if c == '"' || c == '\'' {
            let mut text = String::new();
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err("A quote is never closed".to_owned()),
                    Some(&q) if q == c => break,
                    Some('\\') => {
                        i += 1;
                        match chars.get(i) {
                            Some('n') => text.push('\n'),
                            Some('t') => text.push('\t'),
                            Some(&e) if e == '\\' || e == c => text.push(e),
                            // Keeps Windows paths and regular expressions readable.
                            Some(&other) => {
                                text.push('\\');
                                text.push(other);
                            }
                            None => return Err("A quote is never closed".to_owned()),
                        }
                    }
                    Some(&other) => text.push(other),
                }
                i += 1;
            }
            i += 1;
            tokens.push(Token::Text(text));
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len()
                && (chars[i].is_alphanumeric()
                    || chars[i] == '_'
                    || (chars[i] == '.' && chars.get(i + 1).is_some_and(|n| n.is_alphabetic())))
            {
                i += 1;
            }
            tokens.push(Token::Name(chars[start..i].iter().collect()));
        } else {
            let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
            let op = OPS
                .iter()
                .find(|op| rest.starts_with(**op))
                .ok_or_else(|| format!("Unexpected \"{c}\""))?;
            i += op.len();
            tokens.push(Token::Op(op));
        }
    }
    Ok(tokens)
}

#[derive(Clone, Debug)]
enum Expr {
    Const(Value),
    Var(String),
    Call(String, Vec<Expr>),
    Not(Box<Expr>),
    Neg(Box<Expr>),
    Bin(&'static str, Box<Expr>, Box<Expr>),
    Pick(Box<Expr>, Box<Expr>, Box<Expr>),
    Index(Box<Expr>, Box<Expr>),
    List(Vec<Expr>),
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn peek_op(&self) -> Option<&'static str> {
        match self.tokens.get(self.at) {
            Some(Token::Op(op)) => Some(op),
            Some(Token::Name(n)) if n == "and" => Some("&&"),
            Some(Token::Name(n)) if n == "or" => Some("||"),
            _ => None,
        }
    }

    fn eat(&mut self, op: &str) -> bool {
        let hit = self.peek_op() == Some(op);
        self.at += usize::from(hit);
        hit
    }

    fn expect(&mut self, op: &str) -> Result<(), String> {
        if self.eat(op) {
            Ok(())
        } else {
            Err(format!("Missing \"{op}\""))
        }
    }

    fn expr(&mut self) -> Result<Expr, String> {
        self.depth += 1;
        if self.depth > 64 {
            return Err("Too many nested parentheses".to_owned());
        }
        let cond = self.binary(0)?;
        let out = if self.eat("?") {
            let yes = self.expr()?;
            self.expect(":")?;
            Expr::Pick(Box::new(cond), Box::new(yes), Box::new(self.expr()?))
        } else {
            cond
        };
        self.depth -= 1;
        Ok(out)
    }

    fn binary(&mut self, level: usize) -> Result<Expr, String> {
        const LEVELS: [&[&str]; 6] = [
            &["||"],
            &["&&"],
            &["==", "!=", "<>", "=", "<=", ">=", "<", ">"],
            &["&"],
            &["+", "-"],
            &["*", "/", "%"],
        ];
        let Some(ops) = LEVELS.get(level) else {
            return self.unary();
        };
        let mut left = self.binary(level + 1)?;
        while let Some(op) = self.peek_op().filter(|op| ops.contains(op)) {
            self.at += 1;
            let right = self.binary(level + 1)?;
            left = Expr::Bin(op, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        if self.eat("-") {
            return Ok(Expr::Neg(Box::new(self.unary()?)));
        }
        let word = matches!(self.tokens.get(self.at), Some(Token::Name(n)) if n == "not");
        if word || self.peek_op() == Some("!") {
            self.at += 1;
            // `not a == b` means `not (a == b)`; `!a == b` binds tightly.
            let inner = if word { self.binary(2)? } else { self.unary()? };
            return Ok(Expr::Not(Box::new(inner)));
        }
        let mut value = self.atom()?;
        while self.eat("[") {
            let index = self.expr()?;
            self.expect("]")?;
            value = Expr::Index(Box::new(value), Box::new(index));
        }
        Ok(value)
    }

    fn args(&mut self, close: &str) -> Result<Vec<Expr>, String> {
        let mut args = Vec::new();
        if self.eat(close) {
            return Ok(args);
        }
        loop {
            args.push(self.expr()?);
            if self.eat(close) {
                return Ok(args);
            }
            self.expect(",")?;
        }
    }

    fn atom(&mut self) -> Result<Expr, String> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        match token {
            Some(Token::Num(n)) => Ok(Expr::Const(Value::Num(n))),
            Some(Token::Text(t)) => Ok(Expr::Const(Value::Text(t))),
            Some(Token::Name(name)) => {
                if self.eat("(") {
                    let args = self.args(")")?;
                    let lower = name.to_lowercase();
                    let Some(f) = FUNCTIONS.iter().find(|f| f.name == lower) else {
                        return Err(format!("There is no function called \"{name}\""));
                    };
                    if args.len() < f.min || args.len() > f.max {
                        return Err(format!("Use it like this: {}", f.usage));
                    }
                    Ok(Expr::Call(lower, args))
                } else {
                    Ok(match name.as_str() {
                        "true" => Expr::Const(Value::Bool(true)),
                        "false" => Expr::Const(Value::Bool(false)),
                        _ => Expr::Var(name),
                    })
                }
            }
            Some(Token::Op("(")) => {
                let inner = self.expr()?;
                self.expect(")")?;
                Ok(inner)
            }
            Some(Token::Op("[")) => Ok(Expr::List(self.args("]")?)),
            Some(Token::Op(op)) => Err(format!("Unexpected \"{op}\"")),
            None => Err("Something is missing at the end".to_owned()),
        }
    }
}

fn parse(src: &str) -> Result<Expr, String> {
    let tokens = lex(src)?;
    if tokens.is_empty() {
        return Err("This is empty".to_owned());
    }
    let mut parser = Parser {
        tokens,
        at: 0,
        depth: 0,
    };
    let expr = parser.expr()?;
    match parser.tokens.get(parser.at) {
        None => Ok(expr),
        Some(Token::Name(n)) => Err(format!("Unexpected \"{n}\". Text needs \"quotes\"")),
        Some(Token::Op(op)) => Err(format!("Unexpected \"{op}\"")),
        Some(_) => Err("Two values in a row, with nothing between them".to_owned()),
    }
}

// ---------------------------------------------------------------- functions

pub struct Function {
    pub name: &'static str,
    min: usize,
    max: usize,
    pub usage: &'static str,
    pub help: &'static str,
}

const fn f(
    name: &'static str,
    min: usize,
    max: usize,
    usage: &'static str,
    help: &'static str,
) -> Function {
    Function {
        name,
        min,
        max,
        usage,
        help,
    }
}

const MANY: usize = usize::MAX;

/// Every function, in the order the editor lists them.
pub const FUNCTIONS: &[Function] = &[
    f(
        "random",
        2,
        2,
        "random(1, 10)",
        "Random number; whole if both ends are whole",
    ),
    f(
        "pick",
        1,
        MANY,
        "pick(\"a\", \"b\", \"c\")",
        "One of these at random",
    ),
    f(
        "round",
        1,
        2,
        "round(x, 2)",
        "Round, optionally to some decimals",
    ),
    f("floor", 1, 1, "floor(x)", "Round down"),
    f("ceil", 1, 1, "ceil(x)", "Round up"),
    f("abs", 1, 1, "abs(x)", "Without the minus sign"),
    f("min", 1, MANY, "min(a, b)", "Smallest"),
    f("max", 1, MANY, "max(a, b)", "Largest"),
    f(
        "number",
        1,
        1,
        "number(\"Gold: 1,250\")",
        "First number inside a text",
    ),
    f("text", 1, 1, "text(x)", "Treat as text"),
    f("len", 1, 1, "len(name)", "How many letters or items"),
    f("upper", 1, 1, "upper(name)", "UPPER CASE"),
    f("lower", 1, 1, "lower(name)", "lower case"),
    f("trim", 1, 1, "trim(name)", "Without spaces around it"),
    f(
        "contains",
        2,
        2,
        "contains(line, \"error\")",
        "Is it in there? Ignores upper/lower case",
    ),
    f(
        "starts",
        2,
        2,
        "starts(line, \"To:\")",
        "Does it start with this?",
    ),
    f(
        "ends",
        2,
        2,
        "ends(file, \".pdf\")",
        "Does it end with this?",
    ),
    f(
        "replace",
        3,
        3,
        "replace(line, \"a\", \"b\")",
        "Swap every a for b",
    ),
    f(
        "slice",
        2,
        3,
        "slice(name, 1, 3)",
        "Part of a text: from letter 1, take 3",
    ),
    f(
        "split",
        2,
        2,
        "split(line, \";\")",
        "Cut a text into a list",
    ),
    f(
        "lines",
        1,
        1,
        "lines(page)",
        "The lines of a text, as a list",
    ),
    f(
        "item",
        2,
        2,
        "item(list, 1)",
        "One entry of a list, starting at 1",
    ),
    f("join", 2, 2, "join(list, \", \")", "Glue a list together"),
    f(
        "match",
        2,
        2,
        "match(page, \"Order #(\\d+)\")",
        "Text found by a regular expression",
    ),
    f(
        "json",
        2,
        2,
        "json(reply, \"items[0].name\")",
        "One value out of JSON",
    ),
    f(
        "if",
        3,
        3,
        "if(x > 5, \"big\", \"small\")",
        "One or the other",
    ),
    f(
        "now",
        0,
        1,
        "now(\"HH:mm\")",
        "Date and time: yyyy MM dd HH mm ss",
    ),
    f("hour", 0, 0, "hour()", "Hour right now, 0 to 23"),
    f("minute", 0, 0, "minute()", "Minute right now"),
    f("weekday", 0, 0, "weekday()", "1 is Monday, 7 is Sunday"),
    f(
        "timer",
        0,
        0,
        "timer()",
        "Seconds counter, to measure how long things take",
    ),
];

thread_local!(static SEED: Cell<u64> = const { Cell::new(0) });

/// SplitMix64, seeded from the clock.
pub fn random_u64() -> u64 {
    SEED.with(|seed| {
        let mut state = seed.get();
        if state == 0 {
            state = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(1, |d| d.as_nanos() as u64)
                ^ (&raw const state as u64).rotate_left(32);
        }
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        seed.set(state);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    })
}

/// Uniform in `min..=max`: whole when both ends are, else fractional.
pub fn random_between(min: f64, max: f64) -> f64 {
    let (min, max) = if min <= max { (min, max) } else { (max, min) };
    if min.fract() == 0.0 && max.fract() == 0.0 && max - min < 9e15 {
        min + (random_u64() % ((max - min) as u64 + 1)) as f64
    } else {
        min + (max - min) * (random_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Formats the local time; `yyyy MM dd HH mm ss` are replaced, the rest is kept.
pub fn format_now(pattern: &str) -> String {
    let t = unsafe { GetLocalTime() };
    pattern
        .replace("yyyy", &format!("{:04}", t.wYear))
        .replace("MM", &format!("{:02}", t.wMonth))
        .replace("dd", &format!("{:02}", t.wDay))
        .replace("HH", &format!("{:02}", t.wHour))
        .replace("mm", &format!("{:02}", t.wMinute))
        .replace("ss", &format!("{:02}", t.wSecond))
}

/// `(weekday 1 = Monday, hour, minute, day of month)` in local time.
pub fn local_clock() -> (u16, u16, u16, u16) {
    let t = unsafe { GetLocalTime() };
    let weekday = if t.wDayOfWeek == 0 { 7 } else { t.wDayOfWeek };
    (weekday, t.wHour, t.wMinute, t.wDay)
}

fn first_number(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let start = bytes.iter().position(u8::is_ascii_digit)?;
    let mut end = start;
    while end < bytes.len()
        && (bytes[end].is_ascii_digit()
            || (b".,".contains(&bytes[end]) && bytes.get(end + 1).is_some_and(u8::is_ascii_digit)))
    {
        end += 1;
    }
    let digits = &text[start..end];
    // "3,5" is a decimal comma, "1,250" a thousands separator.
    let value = plain_number(digits).or_else(|| digits.replace(',', ".").parse().ok())?;
    let negative = start > 0
        && bytes[start - 1] == b'-'
        && (start == 1 || !bytes[start - 2].is_ascii_alphanumeric());
    Some(if negative { -value } else { value })
}

fn json_path(text: &str, path: &str) -> Result<Value, String> {
    fn convert(v: &serde_json::Value) -> Value {
        match v {
            serde_json::Value::Null => Value::Text(String::new()),
            serde_json::Value::Bool(b) => Value::Bool(*b),
            serde_json::Value::Number(n) => Value::Num(n.as_f64().unwrap_or(0.0)),
            serde_json::Value::String(s) => Value::Text(s.clone()),
            serde_json::Value::Array(a) => Value::List(a.iter().map(convert).collect()),
            serde_json::Value::Object(_) => Value::Text(v.to_string()),
        }
    }
    let root: serde_json::Value =
        serde_json::from_str(text).map_err(|_| "json(): the text is not valid JSON".to_owned())?;
    let mut at = &root;
    for key in path.split(['.', '[', ']']).filter(|k| !k.is_empty()) {
        at = key
            .parse::<usize>()
            .ok()
            .and_then(|i| at.get(i))
            .or_else(|| at.get(key))
            .ok_or_else(|| format!("json(): there is no \"{key}\" in \"{path}\""))?;
    }
    Ok(convert(at))
}

fn call(name: &str, args: Vec<Value>) -> Result<Value, String> {
    let num = |i: usize| -> Result<f64, String> {
        args[i]
            .as_num()
            .ok_or_else(|| format!("{name}(): \"{}\" is not a number", args[i]))
    };
    let text = |i: usize| args.get(i).map(ToString::to_string).unwrap_or_default();
    let number = |n: f64| Ok(Value::Num(n));
    let string = |s: String| Ok(Value::Text(s));
    match name {
        "random" => number(random_between(num(0)?, num(1)?)),
        "pick" => {
            let mut items = if args.len() == 1 {
                args[0].clone().into_list()
            } else {
                args.clone()
            };
            if items.is_empty() {
                return Err("pick(): the list is empty".to_owned());
            }
            let i = (random_u64() % items.len() as u64) as usize;
            Ok(items.swap_remove(i))
        }
        "round" => {
            let places = if args.len() > 1 {
                num(1)?.clamp(0.0, 10.0)
            } else {
                0.0
            };
            let scale = 10f64.powi(places as i32);
            number((num(0)? * scale).round() / scale)
        }
        "floor" => number(num(0)?.floor()),
        "ceil" => number(num(0)?.ceil()),
        "abs" => number(num(0)?.abs()),
        "min" | "max" => {
            let items: Vec<Value> = if args.len() == 1 {
                args[0].clone().into_list()
            } else {
                args.clone()
            };
            let mut best: Option<f64> = None;
            for item in &items {
                let n = item
                    .as_num()
                    .ok_or_else(|| format!("{name}(): \"{item}\" is not a number"))?;
                best = Some(match best {
                    None => n,
                    Some(b) if name == "min" => b.min(n),
                    Some(b) => b.max(n),
                });
            }
            number(best.ok_or_else(|| format!("{name}(): the list is empty"))?)
        }
        "number" => match &args[0] {
            Value::Num(n) => number(*n),
            other => number(
                first_number(&other.to_string())
                    .ok_or_else(|| format!("number(): no number in \"{other}\""))?,
            ),
        },
        "text" => string(text(0)),
        "len" => number(match &args[0] {
            Value::List(items) => items.len(),
            other => other.to_string().chars().count(),
        } as f64),
        "upper" => string(text(0).to_uppercase()),
        "lower" => string(text(0).to_lowercase()),
        "trim" => string(text(0).trim().to_owned()),
        "contains" => Ok(Value::Bool(match &args[0] {
            Value::List(items) => items.iter().any(|item| equal(item, &args[1])),
            _ => text(0).to_lowercase().contains(&text(1).to_lowercase()),
        })),
        "starts" => Ok(Value::Bool(
            text(0).to_lowercase().starts_with(&text(1).to_lowercase()),
        )),
        "ends" => Ok(Value::Bool(
            text(0).to_lowercase().ends_with(&text(1).to_lowercase()),
        )),
        "replace" => {
            let from = text(1);
            string(if from.is_empty() {
                text(0)
            } else {
                text(0).replace(&from, &text(2))
            })
        }
        "slice" => {
            let start = (num(1)?.max(1.0) as usize) - 1;
            let count = if args.len() > 2 {
                num(2)?.max(0.0) as usize
            } else {
                MANY
            };
            string(text(0).chars().skip(start).take(count).collect())
        }
        "split" => {
            let (whole, sep) = (text(0), text(1));
            Ok(Value::List(if sep.is_empty() {
                whole
                    .chars()
                    .map(|c| Value::parse(&c.to_string()))
                    .collect()
            } else {
                whole
                    .split(&sep)
                    .map(|part| Value::parse(part.trim()))
                    .collect()
            }))
        }
        "lines" => Ok(Value::List(args[0].clone().into_list())),
        "item" => {
            let items = args[0].clone().into_list();
            let i = num(1)?;
            items
                .get((i as usize).wrapping_sub(1))
                .cloned()
                .ok_or_else(|| {
                    format!("item(): there is no item {i}; the list has {}", items.len())
                })
        }
        "join" => {
            let sep = text(1);
            let items = args[0].clone().into_list();
            string(
                items
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(&sep),
            )
        }
        "match" => {
            let regex = regex_lite::Regex::new(&text(1))
                .map_err(|e| format!("match(): the pattern is not valid: {e}"))?;
            let whole = text(0);
            string(regex.captures(&whole).map_or(String::new(), |c| {
                c.get(1)
                    .or_else(|| c.get(0))
                    .map_or("", |m| m.as_str())
                    .to_owned()
            }))
        }
        "json" => json_path(&text(0), &text(1)),
        "now" => string(format_now(&if args.is_empty() {
            "yyyy-MM-dd HH:mm:ss".to_owned()
        } else {
            text(0)
        })),
        "hour" => number(f64::from(local_clock().1)),
        "minute" => number(f64::from(local_clock().2)),
        "weekday" => number(f64::from(local_clock().0)),
        "timer" => {
            use std::{sync::OnceLock, time::Instant};
            static START: OnceLock<Instant> = OnceLock::new();
            number(
                (START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0).round() / 1000.0,
            )
        }
        _ => Err(format!("There is no function called \"{name}\"")),
    }
}

// ---------------------------------------------------------------- evaluation

pub fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::List(x), Value::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| equal(x, y))
        }
        (Value::Bool(x), _) => *x == b.truthy(),
        (_, Value::Bool(y)) => *y == a.truthy(),
        _ => match (a.as_num(), b.as_num()) {
            (Some(x), Some(y)) => (x - y).abs() < 1e-9,
            _ => a.to_string() == b.to_string(),
        },
    }
}

fn eval_expr(expr: &Expr, env: Env<'_>) -> Result<Value, String> {
    Ok(match expr {
        Expr::Const(v) => v.clone(),
        Expr::Var(name) => env(name).ok_or_else(|| {
            format!("There is no variable called \"{name}\". For plain text use \"quotes\"")
        })?,
        Expr::List(items) => Value::List(
            items
                .iter()
                .map(|item| eval_expr(item, env))
                .collect::<Result<_, _>>()?,
        ),
        Expr::Not(inner) => Value::Bool(!eval_expr(inner, env)?.truthy()),
        Expr::Neg(inner) => {
            let v = eval_expr(inner, env)?;
            Value::Num(
                -v.as_num()
                    .ok_or_else(|| format!("\"{v}\" is not a number"))?,
            )
        }
        Expr::Pick(cond, yes, no) => {
            let branch = if eval_expr(cond, env)?.truthy() {
                yes
            } else {
                no
            };
            eval_expr(branch, env)?
        }
        Expr::Index(list, index) => {
            let args = vec![eval_expr(list, env)?, eval_expr(index, env)?];
            call("item", args)?
        }
        Expr::Call(name, args) if name == "if" => {
            let branch = if eval_expr(&args[0], env)?.truthy() {
                1
            } else {
                2
            };
            eval_expr(&args[branch], env)?
        }
        Expr::Call(name, args) => {
            let args = args
                .iter()
                .map(|arg| eval_expr(arg, env))
                .collect::<Result<_, _>>()?;
            call(name, args)?
        }
        Expr::Bin("&&", a, b) => {
            Value::Bool(eval_expr(a, env)?.truthy() && eval_expr(b, env)?.truthy())
        }
        Expr::Bin("||", a, b) => {
            Value::Bool(eval_expr(a, env)?.truthy() || eval_expr(b, env)?.truthy())
        }
        Expr::Bin(op, a, b) => {
            let (a, b) = (eval_expr(a, env)?, eval_expr(b, env)?);
            match *op {
                "==" | "=" => Value::Bool(equal(&a, &b)),
                "!=" | "<>" => Value::Bool(!equal(&a, &b)),
                "&" => Value::Text(format!("{a}{b}")),
                "<" | ">" | "<=" | ">=" => {
                    let order = match (a.as_num(), b.as_num()) {
                        (Some(x), Some(y)) => x.partial_cmp(&y),
                        _ => Some(a.to_string().cmp(&b.to_string())),
                    }
                    .ok_or("These cannot be compared")?;
                    Value::Bool(match *op {
                        "<" => order.is_lt(),
                        ">" => order.is_gt(),
                        "<=" => order.is_le(),
                        _ => order.is_ge(),
                    })
                }
                _ => match (a.as_num(), b.as_num()) {
                    (Some(x), Some(y)) => Value::Num(match *op {
                        "+" => x + y,
                        "-" => x - y,
                        "*" => x * y,
                        _ if y == 0.0 => return Err("Cannot divide by zero".to_owned()),
                        "/" => x / y,
                        _ => x.rem_euclid(y),
                    }),
                    _ if *op == "+" => match (a, b) {
                        (Value::List(mut x), Value::List(y)) => {
                            x.extend(y);
                            Value::List(x)
                        }
                        (Value::List(mut x), y) => {
                            x.push(y);
                            Value::List(x)
                        }
                        (a, b) => Value::Text(format!("{a}{b}")),
                    },
                    (None, _) => return Err(format!("\"{a}\" is not a number")),
                    _ => return Err(format!("\"{b}\" is not a number")),
                },
            }
        }
    })
}

/// Evaluates a calculation.
pub fn eval(src: &str, env: Env<'_>) -> Result<Value, String> {
    eval_expr(&parse(src)?, env)
}

/// Seconds from a duration field: a calculation, or a number with a unit (`250ms`, `2 min`).
pub fn eval_seconds(src: &str, env: Env<'_>) -> Result<f64, String> {
    let seconds = match literal_duration(src) {
        Some(seconds) => seconds,
        None => {
            let v = eval(src, env)?;
            v.as_num()
                .ok_or_else(|| format!("\"{v}\" is not a number of seconds"))?
        }
    };
    Ok(seconds.clamp(0.0, 31_536_000.0))
}

fn literal_duration(src: &str) -> Option<f64> {
    let src = src.trim();
    let split = src.find(|c: char| c.is_ascii_alphabetic())?;
    let value: f64 = src[..split].trim().parse().ok()?;
    Some(match src[split..].trim() {
        "ms" => value / 1000.0,
        "s" | "sec" => value,
        "m" | "min" => value * 60.0,
        "h" => value * 3600.0,
        _ => return None,
    })
}

// ---------------------------------------------------------------- templates

enum Part<'a> {
    Text(&'a str),
    /// The calculation, and where the hole (with its braces) is.
    Hole(Expr, std::ops::Range<usize>),
}

/// Where a hole ends, or where it turns out not to be one. Quoted braces do not count.
fn hole_end(inner: &str) -> Option<usize> {
    let mut quote = None;
    inner.char_indices().find_map(|(i, c)| {
        match (quote, c) {
            (Some(q), c) if q == c => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (None, '{' | '}') => return Some(i),
            _ => {}
        }
        None
    })
}

/// Splits a template. A `{` whose content is not a valid expression is plain text.
fn template_parts(template: &str) -> Vec<Part<'_>> {
    let mut parts = Vec::new();
    let mut text_start = 0;
    let mut from = 0;
    while let Some(open) = template[from..].find('{').map(|i| from + i) {
        let inner = &template[open + 1..];
        let Some(end) = hole_end(inner) else {
            from = open + 1;
            continue;
        };
        if inner.as_bytes()[end] == b'}'
            && let Ok(expr) = parse(&inner[..end])
        {
            parts.push(Part::Text(&template[text_start..open]));
            text_start = open + 1 + end + 1;
            parts.push(Part::Hole(expr, open..text_start));
            from = text_start;
        } else {
            from = open + 1;
        }
    }
    parts.push(Part::Text(&template[text_start..]));
    parts
}

/// Fills the `{holes}` of a text field.
pub fn render(template: &str, env: Env<'_>) -> Result<String, String> {
    let mut out = String::with_capacity(template.len());
    for part in template_parts(template) {
        match part {
            Part::Text(t) => out.push_str(t),
            Part::Hole(expr, _) => out.push_str(&eval_expr(&expr, env)?.to_string()),
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- checking

fn collect_vars(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Const(_) => {}
        Expr::Var(name) => out.push(name.clone()),
        Expr::Not(a) | Expr::Neg(a) => collect_vars(a, out),
        Expr::Bin(_, a, b) | Expr::Index(a, b) => {
            collect_vars(a, out);
            collect_vars(b, out);
        }
        Expr::Pick(a, b, c) => {
            collect_vars(a, out);
            collect_vars(b, out);
            collect_vars(c, out);
        }
        Expr::Call(_, args) | Expr::List(args) => args.iter().for_each(|a| collect_vars(a, out)),
    }
}

/// The variables a calculation uses, or what is wrong with it.
pub fn check(src: &str) -> Result<Vec<String>, String> {
    if literal_duration(src).is_some() {
        return Ok(Vec::new());
    }
    let mut vars = Vec::new();
    collect_vars(&parse(src)?, &mut vars);
    Ok(vars)
}

/// The variables a text field uses.
pub fn template_vars(template: &str) -> Vec<String> {
    let mut vars = Vec::new();
    for part in template_parts(template) {
        if let Part::Hole(expr, _) = part {
            collect_vars(&expr, &mut vars);
        }
    }
    vars
}

/// Where the `{holes}` of a text field are, for highlighting.
pub fn hole_ranges(template: &str) -> Vec<std::ops::Range<usize>> {
    template_parts(template)
        .into_iter()
        .filter_map(|part| match part {
            Part::Hole(_, range) => Some(range),
            Part::Text(_) => None,
        })
        .collect()
}

/// Can this be a variable name?
pub fn valid_name(name: &str) -> bool {
    !["and", "or", "not", "true", "false"].contains(&name)
        && matches!(lex(name).as_deref(), Ok([Token::Name(n)]) if n == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(name: &str) -> Option<Value> {
        Some(match name {
            "count" => Value::Num(4.0),
            "name" => Value::Text("Ada".to_owned()),
            "gold" => Value::Text("1,250".to_owned()),
            "row.email" => Value::Text("a@b.c".to_owned()),
            "items" => Value::List(vec![Value::Num(3.0), Value::Text("x".to_owned())]),
            _ => return None,
        })
    }

    fn ev(src: &str) -> String {
        eval(src, &env).map_or_else(|e| format!("ERR {e}"), |v| v.to_string())
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(ev("1 + 2 * 3"), "7");
        assert_eq!(ev("(1 + 2) * 3 - -1"), "10");
        assert_eq!(ev("7 % 3 + 10 / 4"), "3.5");
        assert_eq!(ev("0.1 + 0.2"), "0.3");
        assert_eq!(ev("-count + 1"), "-3");
        assert!(ev("1 / 0").starts_with("ERR Cannot divide"));
    }

    #[test]
    fn text_that_looks_like_a_number_is_one() {
        assert_eq!(ev("gold + 1"), "1251");
        assert_eq!(ev("gold > 999"), "true");
        assert_eq!(ev("\"5\" == 5"), "true");
        assert_eq!(ev("name + count"), "Ada4");
        assert_eq!(ev("1 & 2"), "12");
        assert!(ev("name * 2").contains("\"Ada\" is not a number"));
    }

    #[test]
    fn logic_words_and_symbols() {
        assert_eq!(ev("count == 4 and name == 'Ada'"), "true");
        assert_eq!(ev("not count == 4 or false"), "false");
        assert_eq!(ev("!false && count >= 4 ? \"yes\" : \"no\""), "yes");
        // Short circuit: the missing variable is never looked up.
        assert_eq!(ev("false and missing"), "false");
        assert_eq!(ev("if(true, 1, missing)"), "1");
    }

    #[test]
    fn functions() {
        assert_eq!(ev("number('Gold: 1,250 pcs')"), "1250");
        assert_eq!(ev("number('about -3,5 deg')"), "-3.5");
        assert_eq!(ev("slice('abcdef', 2, 3)"), "bcd");
        assert_eq!(ev("contains('Hello World', 'WORLD')"), "true");
        assert_eq!(ev("contains(items, 3)"), "true");
        assert_eq!(ev("item(split('a;b;c', ';'), 2)"), "b");
        assert_eq!(ev("items[2]"), "x");
        assert_eq!(ev("join(items + 7, '-')"), "3-x-7");
        assert_eq!(ev("match('Order #991 ok', '#(\\d+)')"), "991");
        assert_eq!(ev("json('{\"a\":[{\"b\":5}]}', 'a[0].b')"), "5");
        assert_eq!(ev("round(2.345, 2)"), "2.35");
        assert_eq!(ev("max(1, 9, 3) - min(4, 2)"), "7");
        assert!(ev("item(items, 9)").contains("the list has 2"));
        assert!(ev("nope(1)").contains("no function called"));
        assert!(ev("round()").contains("Use it like this"));
    }

    #[test]
    fn random_stays_in_range() {
        for _ in 0..2000 {
            let n = eval("random(2, 5)", &env).unwrap().as_num().unwrap();
            assert!((2.0..=5.0).contains(&n) && n.fract() == 0.0);
            let n = eval("random(0.5, 1)", &env).unwrap().as_num().unwrap();
            assert!((0.5..=1.0).contains(&n));
        }
    }

    #[test]
    fn errors_are_readable() {
        assert!(ev("hello").contains("no variable called \"hello\""));
        assert!(ev("hello world").contains("quotes"));
        assert!(ev("(1 + 2").contains("Missing \")\""));
        assert!(ev("1 +").contains("missing at the end"));
        assert!(ev("'abc").contains("never closed"));
        assert!(ev(&"(".repeat(5000)).starts_with("ERR"));
    }

    #[test]
    fn templates_fill_holes_and_keep_other_braces() {
        let r = |t: &str| render(t, &env).unwrap();
        assert_eq!(r("Hi {name}, {count + 1}!"), "Hi Ada, 5!");
        assert_eq!(r("{row.email}"), "a@b.c");
        assert_eq!(
            r("{\"content\": \"hi {name}\"}"),
            "{\"content\": \"hi Ada\"}"
        );
        assert_eq!(r("{} { 1 2 } {"), "{} { 1 2 } {");
        assert!(render("{missing}", &env).is_err());
        assert_eq!(template_vars("x {name} {count*2}"), ["name", "count"]);
    }

    #[test]
    fn durations_accept_units() {
        let s = |t: &str| eval_seconds(t, &env).unwrap();
        assert_eq!(s("250ms"), 0.25);
        assert_eq!(s("2 min"), 120.0);
        assert_eq!(s("1.5"), 1.5);
        assert_eq!(s("count / 2"), 2.0);
        assert_eq!(s("-3"), 0.0);
        assert!(check("5 s").is_ok());
        assert!(check("5 x").is_err());
    }

    #[test]
    fn names_and_start_values() {
        assert!(valid_name("row.email") && valid_name("été_1"));
        assert!(!valid_name("a b") && !valid_name("1a") && !valid_name("and") && !valid_name(""));
        assert_eq!(Value::parse("12"), Value::Num(12.0));
        assert_eq!(Value::parse("007"), Value::Text("007".to_owned()));
    }
}
