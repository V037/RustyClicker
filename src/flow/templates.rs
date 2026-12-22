//! Starter flows: complete, readable examples that need at most an image or a text.

use super::model::*;
use crate::keys::Combo;

pub struct Template {
    pub name: &'static str,
    pub about: &'static str,
    pub build: fn() -> Flow,
}

pub const TEMPLATES: &[Template] = &[
    Template {
        name: "Click it when it shows up",
        about: "Watches the screen for a picture and clicks it every time.",
        build: click_when_visible,
    },
    Template {
        name: "Fill a form from a list",
        about: "Types each row of a CSV file into the fields of a form.",
        build: fill_form,
    },
    Template {
        name: "Watch a number",
        about: "Reads a number off the screen and alerts you when it is high enough.",
        build: watch_number,
    },
    Template {
        name: "Stay active",
        about: "Nudges the mouse now and then while you are away.",
        build: stay_active,
    },
    Template {
        name: "Type my text",
        about: "One key types a signature, an address or a canned reply.",
        build: canned_text,
    },
    Template {
        name: "Collect what I copy",
        about: "Adds everything you copy to a text file, with the time.",
        build: collect_copies,
    },
];

fn comment(text: &str) -> Step {
    Action::Comment {
        text: text.to_owned(),
    }
    .into()
}

fn wait(seconds: &str) -> Step {
    Action::Wait {
        seconds: seconds.to_owned(),
        up_to: String::new(),
    }
    .into()
}

fn tab() -> Step {
    Action::Keys {
        keys: Combo::key(0x09),
        kind: KeyKind::Press,
        times: "1".to_owned(),
    }
    .into()
}

fn type_text(text: &str) -> Step {
    Action::Type {
        text: text.to_owned(),
        paste: false,
        delay: String::new(),
    }
    .into()
}

fn set(var: &str, value: &str) -> Step {
    Action::Set {
        var: var.to_owned(),
        value: value.to_owned(),
        calc: true,
    }
    .into()
}

fn click_when_visible() -> Flow {
    let mut flow = Flow::new("Click it when it shows up");
    flow.steps = vec![
        comment("Select the click step and capture the picture to look for."),
        Action::Repeat {
            times: String::new(),
            body: vec![
                Action::Click {
                    target: Target::Image {
                        look: Look::default(),
                        dx: 0,
                        dy: 0,
                    },
                    button: Button::Left,
                    kind: ClickKind::Single,
                    times: "1".to_owned(),
                    wait: String::new(),
                }
                .into(),
                wait("0.5"),
            ],
        }
        .into(),
    ];
    flow
}

fn fill_form() -> Flow {
    let mut flow = Flow::new("Fill a form from a list");
    flow.vars.push(VarDecl {
        name: "file".to_owned(),
        value: "C:\\people.csv".to_owned(),
        ask: true,
    });
    flow.steps = vec![
        comment("The CSV needs a first line with column names: name, email"),
        comment("Click the first field of the form during these 3 seconds."),
        wait("3"),
        Action::ForEach {
            var: "row".to_owned(),
            items: Items::Csv {
                path: "{file}".to_owned(),
            },
            body: vec![
                type_text("{row.name}"),
                tab(),
                type_text("{row.email}"),
                tab(),
                Action::Keys {
                    keys: Combo::key(0x0D),
                    kind: KeyKind::Press,
                    times: "1".to_owned(),
                }
                .into(),
                wait("1.5"),
            ],
        }
        .into(),
        Action::Tell {
            text: "The whole list is done.".to_owned(),
            how: Tell::Notification,
        }
        .into(),
    ];
    flow
}

fn watch_number() -> Flow {
    let mut flow = Flow::new("Watch a number");
    flow.vars.push(VarDecl {
        name: "goal".to_owned(),
        value: "1000".to_owned(),
        ask: false,
    });
    flow.steps = vec![
        comment("Select \"Read text\" and mark the part of the screen with the number."),
        Action::Repeat {
            times: String::new(),
            body: vec![
                Action::ReadText {
                    var: "seen".to_owned(),
                    area: Area::Everywhere,
                }
                .into(),
                Step {
                    on_error: OnError::Continue,
                    ..set("amount", "number(seen)")
                },
                Action::If {
                    cond: Cond::one(Check::Calc {
                        expr: "ok and amount >= goal".to_owned(),
                    }),
                    yes: vec![
                        Action::PlaySound {
                            sound: Sound::Alert,
                        }
                        .into(),
                        Action::Tell {
                            text: "It reached {amount}.".to_owned(),
                            how: Tell::Notification,
                        }
                        .into(),
                        Action::Break.into(),
                    ],
                    no: Vec::new(),
                }
                .into(),
                wait("2"),
            ],
        }
        .into(),
    ];
    flow
}

fn stay_active() -> Flow {
    let mut flow = Flow::new("Stay active");
    let nudge = |dx: &str| -> Step {
        Action::Move {
            target: Target::Point {
                x: format!("mouse.x {dx}"),
                y: "mouse.y".to_owned(),
                window: false,
            },
            seconds: "0.2".to_owned(),
            wait: String::new(),
        }
        .into()
    };
    flow.steps = vec![
        Action::Repeat {
            times: String::new(),
            body: vec![
                Action::Wait {
                    seconds: "40".to_owned(),
                    up_to: "80".to_owned(),
                }
                .into(),
                nudge("+ 5"),
                nudge("- 5"),
            ],
        }
        .into(),
    ];
    flow
}

fn canned_text() -> Flow {
    let mut flow = Flow::new("Type my text");
    flow.triggers.push(Trigger {
        on: true,
        when: When::Hotkey {
            keys: Combo {
                ctrl: true,
                alt: true,
                ..Combo::key(0x54)
            },
        },
    });
    flow.steps = vec![
        Action::Type {
            text: "Best regards,\nYour name\n{now(\"dd.MM.yyyy\")}".to_owned(),
            paste: true,
            delay: String::new(),
        }
        .into(),
    ];
    flow
}

fn collect_copies() -> Flow {
    let mut flow = Flow::new("Collect what I copy");
    flow.triggers.push(Trigger {
        on: true,
        when: When::ClipboardChanges,
    });
    flow.steps = vec![
        Action::WriteFile {
            path: "%USERPROFILE%\\Documents\\copied.txt".to_owned(),
            text: "{now(\"yyyy-MM-dd HH:mm\")}  {clipboard}\n".to_owned(),
            append: true,
        }
        .into(),
    ];
    flow
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::problems;

    #[test]
    fn templates_are_valid_and_survive_saving() {
        for template in TEMPLATES {
            let flow = (template.build)();
            let found = problems(&flow);
            let expected = usize::from(template.name == "Click it when it shows up");
            assert_eq!(found.len(), expected, "{}: {found:?}", template.name);
            let back = Flow::from_json(&flow.to_json()).unwrap();
            // Ids are not saved, everything else is.
            assert_eq!(back.to_json(), flow.to_json());
            assert_eq!(
                (back.name, back.vars, back.triggers),
                (flow.name, flow.vars, flow.triggers)
            );
        }
    }
}
