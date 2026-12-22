//! Drives the real interface without a window. Pictures of it go to `target/shots` when
//! `RUSTY_SHOTS` is set.

use super::*;
use crate::flow::{Button, *};
use egui_kittest::{Harness, kittest::Queryable};

type Window = Harness<'static, Option<App>>;

fn sample_picture() -> Vec<u8> {
    let image = image::RgbaImage::from_fn(96, 34, |x, y| {
        let edge = x < 2 || y < 2 || x > 93 || y > 31;
        let mark = (30..66).contains(&x) && (12..22).contains(&y) && (x + y) % 5 < 3;
        image::Rgba(if edge {
            [90, 160, 100, 255]
        } else if mark {
            [255, 255, 255, 255]
        } else {
            [58, 120, 70, 255]
        })
    });
    fields::encode_png(&image)
}

fn sample_flow() -> Flow {
    let mut flow = Flow::new("Collect rewards");
    flow.note = "Clicks the reward button whenever it shows up and counts the gold.".into();
    flow.triggers = vec![
        Trigger {
            on: true,
            when: When::Hotkey {
                keys: crate::keys::Combo::parse("Ctrl+Shift+R").unwrap(),
            },
        },
        Trigger {
            on: false,
            when: When::Daily {
                hour: 9,
                minute: 30,
                days: 0x1F,
            },
        },
    ];
    flow.vars = vec![VarDecl {
        name: "goal".into(),
        value: "500".into(),
        ask: true,
    }];
    let image = flow.add_image("Reward", sample_picture());
    let look = Look {
        image,
        ..Look::default()
    };
    let click = |target| Action::Click {
        target,
        button: Button::Left,
        kind: ClickKind::Single,
        times: "1".into(),
        wait: "10".into(),
    };
    let calc = |expr: &str| Cond::one(Check::Calc { expr: expr.into() });
    flow.steps = vec![
        Action::Comment {
            text: "Open the game first".into(),
        }
        .into(),
        Action::Window {
            title: "game.exe".into(),
            op: WindowOp::Focus,
            wait: "10".into(),
        }
        .into(),
        Action::While {
            cond: calc("gold < goal"),
            body: vec![
                Action::WaitUntil {
                    cond: Cond::one(Check::Image { look: look.clone() }),
                    timeout: "60".into(),
                }
                .into(),
                click(Target::Image { look, dx: 0, dy: 0 }).into(),
                Action::ReadText {
                    var: "text".into(),
                    area: Area::Rect {
                        x: 1,
                        y: 1,
                        w: 200,
                        h: 40,
                    },
                }
                .into(),
                Action::Set {
                    var: "gold".into(),
                    value: "number(text)".into(),
                    calc: true,
                }
                .into(),
                Action::If {
                    cond: calc("gold > 400 and not ok"),
                    yes: vec![
                        Action::Tell {
                            text: "Almost there: {gold}".into(),
                            how: Tell::Notification,
                        }
                        .into(),
                    ],
                    no: vec![
                        Action::Wait {
                            seconds: "1".into(),
                            up_to: "3".into(),
                        }
                        .into(),
                    ],
                }
                .into(),
            ],
        }
        .into(),
        Action::Type {
            text: "Got {gold} of {goal}".into(),
            paste: false,
            delay: String::new(),
        }
        .into(),
        Action::Keys {
            keys: crate::keys::Combo::parse("Ctrl+S").unwrap(),
            kind: KeyKind::Press,
            times: "1".into(),
        }
        .into(),
        click(Target::Point {
            x: String::new(),
            y: String::new(),
            window: false,
        })
        .into(),
        Action::ReadColor {
            var: "c".into(),
            target: Target::Color {
                color: "#e0663c".into(),
                tolerance: 10,
                area: Area::Everywhere,
            },
        }
        .into(),
    ];
    flow
}

struct Stage {
    window: Window,
    name: &'static str,
    folder: PathBuf,
}

impl Stage {
    fn new(name: &'static str, flows: Vec<Flow>, dark: bool, (w, h): (f32, f32)) -> Self {
        let folder = std::env::temp_dir().join(format!("rusty_app_{name}_{}", std::process::id()));
        let settings = Settings {
            dark,
            hide_while_running: false,
            show_status: false,
            corner_stop: false,
            open_flow: flows.first().map(|f| f.id.clone()).unwrap_or_default(),
            ..Settings::default()
        };
        let runtime = Runtime::new(settings.clone(), || {});
        let mut builder = Harness::builder()
            .with_size(vec2(w, h))
            .with_pixels_per_point(1.25)
            .with_max_steps(12);
        if std::env::var_os("RUSTY_SHOTS").is_some() {
            builder = builder.wgpu();
        }
        let home = folder.clone();
        let window = builder.build_ui_state(
            move |ui, app: &mut Option<App>| {
                let app = app.get_or_insert_with(|| {
                    let store = Store {
                        folder: home.clone(),
                    };
                    App::new(
                        ui.ctx(),
                        store,
                        runtime.clone(),
                        settings.clone(),
                        flows.clone(),
                    )
                });
                app.background();
                app.show(ui);
            },
            None,
        );
        let mut stage = Self {
            window,
            name,
            folder,
        };
        stage.settle();
        stage
    }

    fn settle(&mut self) {
        self.window.run_ok();
    }

    fn app(&mut self) -> &mut App {
        self.window.state_mut().as_mut().unwrap()
    }

    fn doc(&mut self) -> &mut Doc {
        self.app().doc().expect("a flow is open")
    }

    /// Clicks the thing with this name.
    fn click(&mut self, label: &str) {
        self.window
            .get_all_by_label(label)
            .next()
            .expect(label)
            .click();
        self.settle();
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        self.window.key_press_modifiers(modifiers, key);
        self.settle();
    }

    fn type_text(&mut self, text: &str) {
        self.window.event(egui::Event::Text(text.to_owned()));
        self.settle();
    }

    fn mouse(&mut self, at: egui::Pos2, pressed: bool) {
        let button = egui::PointerButton::Primary;
        self.window.event(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        });
        self.window.step();
    }

    /// Where the row of a step is.
    fn row(&self, id: StepId) -> egui::Rect {
        let response = self.window.ctx.read_response(Id::unique(("step row", id)));
        response.expect("the row is on screen").rect
    }

    fn shot(&mut self) {
        if std::env::var_os("RUSTY_SHOTS").is_some() {
            std::fs::create_dir_all("target/shots").unwrap();
            let image = self.window.render().expect("rendering works");
            image
                .save(format!("target/shots/{}.png", self.name))
                .unwrap();
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

const BIG: (f32, f32) = (1180.0, 780.0);

fn id_at(doc: &Doc, i: usize) -> StepId {
    doc.visible_order()[i]
}

#[test]
fn shot_flow_with_click_image() {
    let mut s = Stage::new(
        "flow_dark",
        vec![sample_flow(), Flow::new("Second"), Flow::new("Third one")],
        true,
        BIG,
    );
    let id = id_at(s.doc(), 4);
    s.doc().select(id);
    s.settle();
    s.shot();
}

#[test]
fn shot_flow_light() {
    let mut s = Stage::new("flow_light", vec![sample_flow()], false, BIG);
    s.app().drawer = Drawer::Log;
    let flow = s.doc().flow.clone();
    let runtime = s.app().cx.runtime.clone();
    runtime.log(Some(&flow), None, crate::run::Level::Info, "Started");
    runtime.log(
        Some(&flow),
        None,
        crate::run::Level::Problem,
        "The image \"Reward\" did not show up within 10 s",
    );
    let id = id_at(s.doc(), 7);
    s.doc().select(id);
    s.settle();
    s.shot();
}

#[test]
fn shot_about_flow() {
    let mut s = Stage::new("about", vec![sample_flow()], true, BIG);
    s.shot();
}

#[test]
fn shot_clicker() {
    let mut s = Stage::new("clicker", vec![], true, BIG);
    s.shot();
}

#[test]
fn shot_gallery() {
    let mut s = Stage::new("gallery", vec![], true, BIG);
    s.app().open(Page::Gallery);
    s.settle();
    s.shot();
}

#[test]
fn shot_settings() {
    let mut s = Stage::new("settings", vec![sample_flow()], true, BIG);
    s.app().open(Page::Settings);
    s.settle();
    s.shot();
}

#[test]
fn shot_chooser() {
    let mut s = Stage::new("chooser", vec![sample_flow()], true, BIG);
    s.key(Modifiers::COMMAND, Key::K);
    s.shot();
}

#[test]
fn shot_small_window() {
    let mut s = Stage::new("small", vec![sample_flow()], true, (860.0, 560.0));
    let id = id_at(s.doc(), 9);
    s.doc().select(id);
    s.settle();
    s.shot();
}

#[test]
fn shot_empty_flow() {
    let mut s = Stage::new("empty", vec![Flow::new("Brand new")], true, BIG);
    s.shot();
}

/// From nothing to a flow that ran, using only the mouse and keyboard.
#[test]
fn build_and_run_a_flow_by_hand() {
    let mut s = Stage::new("by_hand", vec![], true, BIG);
    s.click("New flow");
    s.click("Start empty");
    s.key(Modifiers::COMMAND, Key::K);
    s.type_text("repeat");
    s.key(Modifiers::NONE, Key::Enter);
    assert!(matches!(
        s.doc().flow.steps[0].action,
        Action::Repeat { .. }
    ));
    // The first field has the cursor: how many times.
    s.type_text("4");
    s.click("Add step");
    s.type_text("set a var");
    s.key(Modifiers::NONE, Key::Enter);
    let outer = s.doc().flow.steps[0].clone();
    let Action::Repeat { times, body } = &outer.action else {
        panic!()
    };
    assert_eq!(times, "4");
    assert!(matches!(&body[0].action, Action::Set { var, calc: true, .. } if var == "count"));
    assert_eq!(
        s.doc().problems,
        [],
        "count + 1 is fine: the step itself creates count"
    );

    s.key(Modifiers::NONE, Key::F5);
    let id = s.doc().flow.id.clone();
    let run = s.app().cx.runtime.run_of(&id).expect("F5 runs it");
    for _ in 0..200 {
        if !run.running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        run.outcome(),
        Some(crate::run::Outcome::Finished(String::new()))
    );
    assert_eq!(
        run.vars()
            .iter()
            .find(|(n, _)| n == "count")
            .map(|(_, v)| v.to_string()),
        Some("4".into())
    );
    s.settle();

    // It is saved without asking, and comes back after a restart.
    std::thread::sleep(SAVE_AFTER);
    s.window.step();
    s.app().saver.flush();
    let loaded = Store {
        folder: s.folder.clone(),
    }
    .load(None);
    assert_eq!(loaded.flows.len(), 1);
    assert_eq!(loaded.settings.open_flow, id);
    let Action::Repeat { times, .. } = &loaded.flows[0].steps[0].action else {
        panic!()
    };
    assert_eq!(times, "4");

    s.key(Modifiers::NONE, Key::Escape);
    while s.doc().can_undo() {
        s.doc().undo();
    }
    assert_eq!(s.doc().flow.steps.len(), 0);
}

#[test]
fn dragging_moves_steps() {
    let mut flow = Flow::new("drag");
    let comment = |t: &str| Step::new(Action::Comment { text: t.into() });
    flow.steps = vec![
        comment("a"),
        Action::Group {
            name: "G".into(),
            body: vec![comment("in")],
        }
        .into(),
        comment("b"),
    ];
    let mut s = Stage::new("drag", vec![flow], true, BIG);
    let ids = s.doc().visible_order();
    // "a" into the group: onto the lower half of its header.
    let from = s.row(ids[0]).center();
    let to = s.row(ids[1]).center() + vec2(0.0, 9.0);
    s.window.event(egui::Event::PointerMoved(from));
    s.window.step();
    s.mouse(from, true);
    for t in [0.3, 0.7, 1.0] {
        s.window
            .event(egui::Event::PointerMoved(from + (to - from) * t));
        s.window.step();
    }
    s.shot();
    s.mouse(to, false);
    s.settle();
    assert_eq!(s.doc().visible_order(), [ids[1], ids[0], ids[2], ids[3]]);
    let Action::Group { body, .. } = &s.doc().flow.steps[0].action else {
        panic!()
    };
    assert_eq!(body.len(), 2);
    s.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(s.doc().visible_order(), ids);

    // Copy and paste through the clipboard text.
    s.doc().select(ids[1]);
    let text = s.doc().copy_selected().unwrap();
    s.window.event(egui::Event::Paste(text));
    s.settle();
    assert_eq!(s.doc().flow.steps.len(), 4);
    s.key(Modifiers::NONE, Key::Delete);
    assert_eq!(s.doc().flow.steps.len(), 3);
}

/// Every kind of step can be opened in the inspector, in both shapes of the window.
#[test]
fn every_step_has_an_editor() {
    let mut flow = Flow::new("all");
    flow.steps = catalog::ENTRIES
        .iter()
        .map(|e| Step::new((e.make)()))
        .collect();
    let checks = [
        Check::Image {
            look: Look::default(),
        },
        Check::Text {
            text: String::new(),
            area: Area::Window,
        },
        Check::Pixel {
            x: "1".into(),
            y: "2".into(),
            color: "#ffffff".into(),
            tolerance: 1,
        },
        Check::Window {
            title: String::new(),
            active: true,
        },
        Check::KeyHeld {
            key: Default::default(),
        },
        Check::FileExists {
            path: String::new(),
        },
        Check::Calc { expr: "1 +".into() },
    ];
    let tests = checks.into_iter().map(Test::from).collect();
    flow.steps.push(
        Action::WaitUntil {
            cond: Cond { all: false, tests },
            timeout: String::new(),
        }
        .into(),
    );
    let mut s = Stage::new("all", vec![flow], true, BIG);
    for id in s.doc().visible_order() {
        s.doc().select(id);
        s.settle();
    }
    assert!(!s.doc().can_undo(), "just looking changes nothing");
}

#[test]
fn deleting_a_flow_can_be_undone() {
    let mut s = Stage::new(
        "undo_delete",
        vec![sample_flow(), Flow::new("Other")],
        true,
        BIG,
    );
    let id = s.doc().flow.id.clone();
    s.app().cx.cmd(Cmd::DeleteFlow(id.clone()));
    s.settle();
    assert_eq!(s.app().docs.len(), 1);
    assert_eq!(s.doc().flow.name, "Other");
    s.click("Undo");
    assert_eq!(s.app().docs.len(), 2);
    assert_eq!(s.doc().flow.id, id);
}
