//! Runs real flows against a fake computer.

use super::*;
use crate::{expr::Value, flow::*, keys::Combo};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};

/// Everything the flow did, as short words, and a scripted screen.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<World>>);

#[derive(Default)]
struct World {
    events: Vec<String>,
    mouse: (i32, i32),
    images: HashMap<String, Vec<Rect>>,
    /// Image appears after this many looks.
    appears_after: HashMap<String, (u32, Rect)>,
    looks: u32,
    words: Vec<Word>,
    pixel: [u8; 3],
    windows: Vec<WindowInfo>,
    clipboard: String,
    http: (u16, String),
    refuse_buttons: bool,
    corner_after_looks: Option<u32>,
}

impl Host for Fake {
    fn cursor(&mut self) -> Res<(i32, i32)> {
        Ok(self.0.lock().unwrap().mouse)
    }
    fn move_to(&mut self, x: i32, y: i32) -> Res {
        let mut w = self.0.lock().unwrap();
        w.mouse = (x, y);
        w.events.push(format!("move {x},{y}"));
        Ok(())
    }
    fn button(&mut self, button: Button, down: bool) -> Res {
        let mut w = self.0.lock().unwrap();
        if w.refuse_buttons {
            return Err("refused".into());
        }
        w.events
            .push(format!("{button:?}{}", if down { "+" } else { "-" }));
        Ok(())
    }
    fn scroll(&mut self, notches: i32, _: bool) -> Res {
        self.0
            .lock()
            .unwrap()
            .events
            .push(format!("scroll {notches}"));
        Ok(())
    }
    fn key(&mut self, vk: u16, down: bool) -> Res {
        let name = crate::keys::key_name(vk);
        self.0
            .lock()
            .unwrap()
            .events
            .push(format!("{name}{}", if down { "+" } else { "-" }));
        Ok(())
    }
    fn type_char(&mut self, c: char) -> Res {
        self.0.lock().unwrap().events.push(format!("'{c}'"));
        Ok(())
    }
    fn key_held(&mut self, _: u16) -> bool {
        false
    }
    fn is_corner(&mut self, x: i32, y: i32) -> bool {
        (x, y) == (0, 0)
    }
    fn find_image(
        &mut self,
        picture: &Picture,
        _: f32,
        _: bool,
        _: Area,
        all: bool,
        _: &AtomicBool,
    ) -> Res<Vec<Hit>> {
        let mut w = self.0.lock().unwrap();
        w.looks += 1;
        if w.corner_after_looks.is_some_and(|n| w.looks >= n) {
            w.mouse = (0, 0);
        }
        let mut rects = w.images.get(&picture.name).cloned().unwrap_or_default();
        if let Some((after, rect)) = w.appears_after.get(&picture.name)
            && w.looks > *after
        {
            rects.push(*rect);
        }
        rects.truncate(if all { 99 } else { 1 });
        Ok(rects
            .into_iter()
            .map(|rect| Hit { rect, score: 0.95 })
            .collect())
    }
    fn read_text(&mut self, _: Area) -> Res<(String, Vec<Word>)> {
        let words = self.0.lock().unwrap().words.clone();
        let text: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        Ok((text.join(" "), words))
    }
    fn pixel(&mut self, _: i32, _: i32) -> Res<[u8; 3]> {
        Ok(self.0.lock().unwrap().pixel)
    }
    fn find_color(&mut self, _: [u8; 3], _: u8, _: Area) -> Res<Option<(i32, i32)>> {
        Ok(None)
    }
    fn screenshot(&mut self, _: Area, _: &str) -> Res {
        Ok(())
    }
    fn windows(&mut self) -> Vec<WindowInfo> {
        self.0.lock().unwrap().windows.clone()
    }
    fn active_window(&mut self) -> Option<(WindowInfo, Rect)> {
        let w = self.0.lock().unwrap();
        let active = w.windows.iter().find(|w| w.active)?.clone();
        Some((active, Rect::new(300, 200, 800, 600)))
    }
    fn window_op(&mut self, id: isize, op: WindowOp) -> Res {
        self.0
            .lock()
            .unwrap()
            .events
            .push(format!("window {id} {op:?}"));
        Ok(())
    }
    fn clipboard(&mut self) -> Res<String> {
        Ok(self.0.lock().unwrap().clipboard.clone())
    }
    fn set_clipboard(&mut self, text: &str) -> Res {
        let mut w = self.0.lock().unwrap();
        w.clipboard = text.to_owned();
        w.events.push(format!("copy {text}"));
        Ok(())
    }
    fn open(&mut self, what: &str, _: &str) -> Res {
        self.0.lock().unwrap().events.push(format!("open {what}"));
        Ok(())
    }
    fn command(&mut self, command: &str, _: &AtomicBool) -> Res<String> {
        Ok(format!("ran {command}\r\n"))
    }
    fn http(&mut self, _: &str, _: &str, _: &str) -> Res<(u16, String)> {
        Ok(self.0.lock().unwrap().http.clone())
    }
    fn notify(&mut self, _: &str, text: &str) {
        self.0.lock().unwrap().events.push(format!("notify {text}"));
    }
    fn sound(&mut self, _: Sound) {}
}

fn png(seed: u32) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(12, 12, |x, y| {
        let v = ((x * 37 + y * 91 + seed) % 256) as u8;
        image::Rgba([v, v, v, 255])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

struct Bench {
    fake: Fake,
    flow: Flow,
    others: Vec<Arc<Flow>>,
    answer: Option<String>,
}

struct Report {
    events: Vec<String>,
    outcome: Outcome,
    log: Vec<String>,
    state: Arc<RunState>,
}

impl Report {
    fn var(&self, name: &str) -> String {
        self.state
            .vars()
            .into_iter()
            .find(|(n, _)| n == name)
            .map_or("(unset)".into(), |(_, v)| v.to_string())
    }
    fn clean(&self) {
        assert!(
            matches!(self.outcome, Outcome::Finished(_)),
            "{:?}",
            self.outcome
        );
    }
    fn error(&self) -> &str {
        match &self.outcome {
            Outcome::Failed { message, .. } => message,
            other => panic!("{other:?}"),
        }
    }
}

impl Bench {
    fn new(steps: Vec<Action>) -> Self {
        let mut flow = Flow::new("test");
        flow.steps = steps.into_iter().map(Step::new).collect();
        let fake = Fake::default();
        fake.0.lock().unwrap().mouse = (500, 500);
        Self {
            fake,
            flow,
            others: Vec::new(),
            answer: None,
        }
    }

    fn world(&self, f: impl FnOnce(&mut World)) -> &Self {
        f(&mut self.fake.0.lock().unwrap());
        self
    }

    /// `during` runs on another thread while the flow does.
    fn run_with(&self, during: impl FnOnce(&RunState) + Send) -> Report {
        let state = Arc::new(RunState::new(self.flow.id.clone(), "test"));
        let log = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                // A failed assertion must end the test, not leave the flow waiting.
                let during = std::panic::AssertUnwindSafe(|| during(&state));
                if let Err(panic) = std::panic::catch_unwind(during) {
                    state.request_stop();
                    std::panic::resume_unwind(panic);
                }
            });
            run_flow(
                Launch {
                    flow: Arc::new(self.flow.clone()),
                    from: None,
                    vars: Vec::new(),
                    corner_stop: true,
                    flows: &|id| self.others.iter().find(|f| f.id == id).cloned(),
                    log: &|line| log.lock().unwrap().push(line.text),
                    ask: &|ask| {
                        let _ = ask.reply.send(self.answer.clone());
                    },
                },
                &state,
                &mut self.fake.clone(),
            );
        });
        Report {
            events: std::mem::take(&mut self.fake.0.lock().unwrap().events),
            outcome: state.outcome().unwrap(),
            log: log.into_inner().unwrap(),
            state,
        }
    }

    fn run(&self) -> Report {
        self.run_with(|_| {})
    }
}

fn set(var: &str, value: &str) -> Action {
    Action::Set {
        var: var.into(),
        value: value.into(),
        calc: true,
    }
}
fn steps(actions: Vec<Action>) -> Vec<Step> {
    actions.into_iter().map(Step::new).collect()
}
fn calc(expr: &str) -> Cond {
    Cond::one(Check::Calc { expr: expr.into() })
}
fn click(target: Target, wait: &str) -> Action {
    Action::Click {
        target,
        button: Button::Left,
        kind: ClickKind::Single,
        times: "1".into(),
        wait: wait.into(),
    }
}
fn repeat(times: &str, body: Vec<Action>) -> Action {
    Action::Repeat {
        times: times.into(),
        body: steps(body),
    }
}
fn type_text(text: &str) -> Action {
    Action::Type {
        text: text.into(),
        paste: false,
        delay: String::new(),
    }
}

#[test]
fn variables_loops_and_branches() {
    let report = Bench::new(vec![
        set("total", "0"),
        repeat(
            "5",
            vec![
                Action::If {
                    cond: calc("round == 2"),
                    yes: steps(vec![Action::Continue]),
                    no: vec![],
                },
                Action::If {
                    cond: calc("round == 5"),
                    yes: steps(vec![Action::Break]),
                    no: steps(vec![set("total", "total + round")]),
                },
            ],
        ),
        Action::While {
            cond: calc("total < 20"),
            body: steps(vec![set("total", "total * 2")]),
        },
        Action::Set {
            var: "text".into(),
            value: "Sum {total}!".into(),
            calc: false,
        },
    ])
    .run();
    report.clean();
    // 1 + 3 + 4 = 8, doubled to 32
    assert_eq!(report.var("text"), "Sum 32!");
}

#[test]
fn nested_loops_keep_their_own_round() {
    let report = Bench::new(vec![
        set("seen", "\"\""),
        repeat("2", vec![repeat("3", vec![]), set("seen", "seen & round")]),
    ])
    .run();
    assert_eq!(report.var("seen"), "12");
}

#[test]
fn for_each_walks_lines_calculations_and_csv() {
    let csv = std::env::temp_dir().join(format!("rusty_test_{}.csv", std::process::id()));
    std::fs::write(&csv, "\u{feff}Name;Age\nAnn;30\nBob;41\n").unwrap();
    let report = Bench::new(vec![
        set("out", "\"\""),
        Action::ForEach {
            var: "line".into(),
            items: Items::Lines {
                text: "a\n\n b \n".into(),
            },
            body: steps(vec![set("out", "out & line")]),
        },
        Action::ForEach {
            var: "n".into(),
            items: Items::Calc {
                expr: "split('1,2', ',')".into(),
            },
            body: steps(vec![set("out", "out & n * 2")]),
        },
        Action::ForEach {
            var: "row".into(),
            items: Items::Csv {
                path: csv.display().to_string(),
            },
            body: steps(vec![set("out", "out & row.name & (row.Age + 1)")]),
        },
    ])
    .run();
    std::fs::remove_file(&csv).unwrap();
    report.clean();
    assert_eq!(report.var("out"), "ab24Ann31Bob42");
}

#[test]
fn clicks_an_image_once_it_appears() {
    let mut bench = Bench::new(vec![]);
    let image = bench.flow.add_image("ok button", png(1));
    let look = Look {
        image,
        ..Look::default()
    };
    bench.flow.steps = steps(vec![
        click(
            Target::Image {
                look,
                dx: 5,
                dy: -2,
            },
            "5",
        ),
        click(Target::Last, ""),
    ]);
    bench.world(|w| {
        w.appears_after
            .insert("ok button".into(), (3, Rect::new(100, 100, 12, 12)));
    });
    let report = bench.run();
    report.clean();
    assert_eq!(
        report.events,
        [
            "move 111,104",
            "Left+",
            "Left-",
            "move 106,106",
            "Left+",
            "Left-"
        ]
    );
    assert_eq!(report.state.clicks(), 2);
}

#[test]
fn missing_image_follows_the_error_rule() {
    let mut bench = Bench::new(vec![]);
    let image = bench.flow.add_image("gone", png(1));
    let look = Look {
        image,
        ..Look::default()
    };
    let target = Target::Image { look, dx: 0, dy: 0 };
    let mut step = Step::new(click(target, "0.1"));
    bench.flow.steps = vec![step.clone(), type_text("x").into()];
    let report = bench.run();
    assert_eq!(
        report.error(),
        "Could not find the image \"gone\" on the screen"
    );
    assert!(report.events.is_empty());
    assert!(report.state.mark(step.id).unwrap().failed);

    step.on_error = OnError::Continue;
    bench.flow.steps = vec![
        step.clone(),
        set("worked", "ok").into(),
        type_text("x").into(),
    ];
    let report = bench.run();
    report.clean();
    assert_eq!(
        (report.var("worked"), report.events),
        ("false".into(), vec!["'x'".to_owned()])
    );

    step.on_error = OnError::Retry(1);
    bench.flow.steps = vec![step.clone()];
    let report = bench.run();
    assert_eq!(report.state.mark(step.id).unwrap().runs, 2);
    assert!(report.log[0].contains("trying again"));
}

#[test]
fn every_match_in_reading_order() {
    let mut bench = Bench::new(vec![]);
    let image = bench.flow.add_image("box", png(1));
    bench.flow.steps = steps(vec![Action::ForEach {
        var: "spot".into(),
        items: Items::Matches {
            look: Look {
                image,
                ..Look::default()
            },
        },
        body: steps(vec![click(Target::Last, "")]),
    }]);
    bench.world(|w| {
        let r = |x, y| Rect::new(x, y, 10, 10);
        w.images.insert(
            "box".into(),
            vec![r(90, 52), r(10, 50), r(50, 10), r(50, 48)],
        );
    });
    let moves: Vec<String> = bench
        .run()
        .events
        .into_iter()
        .filter(|e| e.starts_with("move"))
        .collect();
    assert_eq!(
        moves,
        ["move 55,15", "move 15,55", "move 55,53", "move 95,57"]
    );
}

#[test]
fn text_and_window_targets() {
    let bench = Bench::new(vec![
        click(
            Target::Text {
                text: "{label}".into(),
                area: Area::Everywhere,
            },
            "1",
        ),
        click(
            Target::Point {
                x: "10".into(),
                y: "5 + 5".into(),
                window: true,
            },
            "",
        ),
        Action::Window {
            title: "note".into(),
            op: WindowOp::Focus,
            wait: "0".into(),
        },
        Action::Window {
            title: "nope".into(),
            op: WindowOp::Focus,
            wait: "0.05".into(),
        },
    ]);
    let mut bench = bench;
    bench.flow.vars.push(VarDecl {
        name: "label".into(),
        value: "Sign in".into(),
        ask: false,
    });
    bench.world(|w| {
        let word = |t: &str, x| Word {
            text: t.into(),
            rect: Rect::new(x, 40, 20, 10),
        };
        w.words = vec![word("Sign", 100), word("in", 124)];
        w.windows = vec![WindowInfo {
            id: 7,
            title: "Untitled".into(),
            program: "Notepad.exe".into(),
            active: true,
        }];
    });
    let report = bench.run();
    let moves: Vec<_> = report
        .events
        .iter()
        .filter(|e| !e.starts_with("Left"))
        .collect();
    assert_eq!(moves, ["move 122,45", "move 310,210", "window 7 Focus"]);
    assert_eq!(report.error(), "There is no window called \"nope\"");
}

#[test]
fn typing_keys_and_pasting() {
    let bench = Bench::new(vec![
        type_text("a{1 + 1}\n"),
        Action::Keys {
            keys: Combo::parse("Ctrl+Shift+S").unwrap(),
            kind: KeyKind::Press,
            times: "1".into(),
        },
        Action::Type {
            text: "hey".into(),
            paste: true,
            delay: String::new(),
        },
    ]);
    bench.world(|w| w.clipboard = "mine".into());
    let report = bench.run();
    report.clean();
    assert_eq!(
        report.events,
        [
            "'a'",
            "'2'",
            "Enter+",
            "Enter-",
            "Ctrl+",
            "Shift+",
            "S+",
            "S-",
            "Shift-",
            "Ctrl-",
            "copy hey",
            "Ctrl+",
            "V+",
            "V-",
            "Ctrl-",
            "copy mine"
        ]
    );
}

#[test]
fn held_keys_and_buttons_are_released_however_it_ends() {
    let report = Bench::new(vec![
        Action::Keys {
            keys: Combo::parse("Shift").unwrap(),
            kind: KeyKind::Down,
            times: "".into(),
        },
        Action::Click {
            target: Target::Cursor,
            button: Button::Right,
            kind: ClickKind::Down,
            times: "1".into(),
            wait: String::new(),
        },
        set("x", "1 / 0"),
    ])
    .run();
    assert!(report.error().contains("divide by zero"));
    assert_eq!(report.events, ["Shift+", "Right+", "Shift-", "Right-"]);
}

#[test]
fn stops_quickly_and_pauses() {
    let bench = Bench::new(vec![Action::Wait {
        seconds: "60".into(),
        up_to: String::new(),
    }]);
    let started = Instant::now();
    let report = bench.run_with(|state| {
        std::thread::sleep(Duration::from_millis(60));
        state.request_stop();
    });
    assert_eq!(report.outcome, Outcome::Stopped);
    assert!(started.elapsed() < Duration::from_millis(500));

    // Paused from the start: one step at a time, even through a wait.
    let bench = Bench::new(vec![
        Action::Wait {
            seconds: "0.02".into(),
            up_to: String::new(),
        },
        type_text("a"),
        type_text("b"),
    ]);
    let fake = bench.fake.clone();
    let report = bench.run_with(|state| {
        let events = || fake.0.lock().unwrap().events.len();
        state.set_paused(true);
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(events(), 0);
        state.step_once();
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(events(), 0);
        state.step_once();
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(events(), 1);
        state.set_paused(false);
    });
    report.clean();
    assert_eq!(report.events, ["'a'", "'b'"]);
}

#[test]
fn corner_stops_but_our_own_moves_do_not() {
    let at = |x: &str| Target::Point {
        x: x.into(),
        y: "0".into(),
        window: false,
    };
    let report = Bench::new(vec![click(at("0"), ""), type_text("x")]).run();
    report.clean();

    let mut bench = Bench::new(vec![]);
    let image = bench.flow.add_image("never", png(1));
    let look = Look {
        image,
        ..Look::default()
    };
    bench.flow.steps = steps(vec![click(Target::Image { look, dx: 0, dy: 0 }, "")]);
    bench.world(|w| w.corner_after_looks = Some(3));
    assert_eq!(bench.run().outcome, Outcome::Corner);
}

#[test]
fn flows_call_flows_with_shared_variables() {
    let mut helper = Flow::new("helper");
    helper.vars.push(VarDecl {
        name: "greeting".into(),
        value: "Hi".into(),
        ask: false,
    });
    helper.steps = steps(vec![set("result", "greeting & name")]);
    let mut bench = Bench::new(vec![
        set("name", "'Ann'"),
        Action::Call {
            flow: helper.id.clone(),
        },
        set("result", "result & '!'"),
    ]);
    bench.others = vec![Arc::new(helper)];
    let report = bench.run();
    report.clean();
    assert_eq!(report.var("result"), "HiAnn!");

    let mut circle = Flow::new("circle");
    circle.steps = steps(vec![Action::Call {
        flow: circle.id.clone(),
    }]);
    let mut bench = Bench::new(vec![Action::Call {
        flow: circle.id.clone(),
    }]);
    bench.others = vec![Arc::new(circle)];
    assert!(bench.run().error().contains("in a circle"));
}

#[test]
fn asking_commands_and_web() {
    let actions = vec![
        Action::Ask {
            question: "Who?".into(),
            var: "who".into(),
            default: String::new(),
        },
        Action::Command {
            command: "echo {who}".into(),
            var: "out".into(),
        },
        Action::Http {
            method: "GET".into(),
            url: "http://x".into(),
            body: "".into(),
            var: "r".into(),
        },
        set("name", "json(r, 'user.name')"),
        Action::Tell {
            text: "Hello {name}".into(),
            how: Tell::Notification,
        },
    ];
    let mut bench = Bench::new(actions);
    bench.world(|w| w.http = (200, "{\"user\":{\"name\":\"Zoe\"}}".into()));
    // Cancelling the question stops the flow.
    assert_eq!(bench.run().outcome, Outcome::Stopped);
    bench.answer = Some("me".into());
    let report = bench.run();
    report.clean();
    assert_eq!(report.var("out"), "ran echo me");
    assert_eq!(report.events, ["notify Hello Zoe"]);
    assert_eq!(report.var("r.status"), "200");
    bench.world(|w| w.http = (404, String::new()));
    assert!(bench.run().error().contains("404"));
}

#[test]
fn files_are_written_and_read() {
    let dir = std::env::temp_dir().join(format!("rusty_files_{}", std::process::id()));
    let path = dir.join("sub").join("log.txt").display().to_string();
    let write = |text: &str, append| Action::WriteFile {
        path: path.clone(),
        text: text.into(),
        append,
    };
    let report = Bench::new(vec![
        write("one", true),
        write("two", true),
        Action::ReadFile {
            path: path.clone(),
            var: "log".into(),
        },
        set("n", "len(lines(log))"),
        write("new", false),
        Action::ReadFile {
            path: path.clone(),
            var: "log".into(),
        },
        Action::ReadFile {
            path: "Z:\\nope.txt".into(),
            var: "log".into(),
        },
    ])
    .run();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        (report.var("n"), report.var("log")),
        ("2".into(), "new".into())
    );
    assert!(report.error().contains("There is no file"));
}

#[test]
fn random_wait_and_timeouts() {
    let started = Instant::now();
    let report = Bench::new(vec![
        Action::Wait {
            seconds: "20ms".into(),
            up_to: "0.05".into(),
        },
        Action::WaitUntil {
            cond: calc("1 == 2"),
            timeout: "0.1".into(),
        },
    ])
    .run();
    assert!(report.error().starts_with("Waited"));
    assert!(started.elapsed() >= Duration::from_millis(115));
}

#[test]
fn an_endless_empty_loop_is_gentle_and_stoppable() {
    let bench = Bench::new(vec![repeat("", vec![])]);
    let report = bench.run_with(|state| {
        std::thread::sleep(Duration::from_millis(100));
        state.request_stop();
    });
    assert_eq!(report.outcome, Outcome::Stopped);
    let rounds: f64 = report.var("round").parse().unwrap();
    assert!(rounds < 150.0, "{rounds} rounds in 100 ms");
}

fn clicker(config: ClickerConfig, ms: u64) -> (Vec<String>, Arc<RunState>) {
    let fake = Fake::default();
    fake.0.lock().unwrap().mouse = (500, 500);
    let state = Arc::new(RunState::new("", "clicker"));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(ms));
            state.request_stop();
        });
        run_clicker(&config, &state, &mut fake.clone(), true);
    });
    let events = std::mem::take(&mut fake.0.lock().unwrap().events);
    (events, state)
}

#[test]
fn clicker_limit_position_and_keys() {
    let config = ClickerConfig {
        interval_ms: 1.0,
        limit: 3,
        at: Some((9, 8)),
        ..Default::default()
    };
    let (events, state) = clicker(config, 2000);
    assert_eq!(events, ["move 9,8", "Left+", "Left-"].repeat(3));
    assert_eq!(state.outcome(), Some(Outcome::Finished("3 clicks".into())));

    let what = ClickWhat::Key(Combo::parse("Ctrl+X").unwrap());
    let (events, _) = clicker(
        ClickerConfig {
            what,
            limit: 1,
            ..Default::default()
        },
        1000,
    );
    assert_eq!(events, ["Ctrl+", "X+", "X-", "Ctrl-"]);

    let config = ClickerConfig {
        interval_ms: 0.0,
        limit: 200,
        scatter: 5,
        ..Default::default()
    };
    let (events, _) = clicker(config, 2000);
    for event in events.iter().filter_map(|e| e.strip_prefix("move ")) {
        let (x, y) = event.split_once(',').unwrap();
        for v in [x, y] {
            assert!(
                (495..=505).contains(&v.parse::<i32>().unwrap()),
                "drifted: {event}"
            );
        }
    }
}

#[test]
fn clicker_keeps_the_pace() {
    let (_, state) = clicker(
        ClickerConfig {
            interval_ms: 10.0,
            ..Default::default()
        },
        600,
    );
    assert_eq!(state.outcome(), Some(Outcome::Stopped));
    // 60 at best; a busy test machine may lose some, but never gain any.
    assert!(
        (35..=62).contains(&state.clicks()),
        "{} clicks",
        state.clicks()
    );
}

#[test]
fn clicker_reports_refused_input() {
    let fake = Fake::default();
    {
        let mut w = fake.0.lock().unwrap();
        w.mouse = (5, 5);
        w.refuse_buttons = true;
    }
    let state = RunState::new("", "clicker");
    run_clicker(&ClickerConfig::default(), &state, &mut fake.clone(), true);
    assert_eq!(
        state.outcome(),
        Some(Outcome::Failed {
            step: None,
            message: "refused".into()
        })
    );
    assert_eq!(state.vars(), Vec::<(String, Value)>::new());
}
