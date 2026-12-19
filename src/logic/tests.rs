use super::*;
use crate::engine::fakes::*;
use crate::engine::{RunHandle, StopReason, run_blocking};
use crate::input::ClickButton;
use crate::matching::PreparedTemplate;
use image::{Rgba, RgbaImage};

// ---------------------------------------------------------------- model

/// A file exported by the previous Logic Builder (free-text conditions, no timeouts).
const LEGACY_EXPORT: &str = r#"{
  "name": "Exported Behavior Tree",
  "root": {
    "type": "sequence",
    "name": "Main Sequence",
    "children": [
      { "type": "click_image", "slot": 1, "confidence": 0.9, "delay_ms": 100 },
      { "type": "repeat", "times": 3, "children": [
        { "type": "click_image", "slot": 2, "confidence": 0.9, "delay_ms": 150 } ] },
      { "type": "if_else", "condition": "Slot 3 Detected",
        "then_branch": [ { "type": "click_image", "slot": 3, "confidence": 0.95, "delay_ms": 200 } ],
        "else_branch": [] },
      { "type": "if_else", "condition": "image_found", "then_branch": [], "else_branch": [] }
    ]
  }
}"#;

#[test]
fn previous_logic_builder_files_still_load() {
    let program = Program::from_json(LEGACY_EXPORT).unwrap();
    let Node::Sequence { children, .. } = &program.root else {
        panic!("root is a sequence")
    };
    assert_eq!(
        children[0],
        Node::ClickImage {
            slot: 1,
            confidence: 0.9,
            delay_ms: 100,
            timeout_ms: 0
        }
    );
    let Node::IfElse { condition, .. } = &children[2] else {
        panic!()
    };
    assert_eq!(
        *condition,
        Condition::ImageVisible {
            slot: 3,
            confidence: model::DEFAULT_CONFIDENCE
        }
    );
    let Node::IfElse { condition, .. } = &children[3] else {
        panic!()
    };
    assert_eq!(
        *condition,
        Condition::ImageVisible {
            slot: 1,
            confidence: model::DEFAULT_CONFIDENCE
        },
        "a condition without a number falls back to slot 1"
    );
    assert_eq!(
        program.slots_used().into_iter().collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
}

#[test]
fn programs_round_trip_through_json() {
    let mut program = Program::default();
    if let Node::Sequence { children, .. } = &mut program.root {
        children.push(Node::Wait { ms: 250 });
        children.push(Node::ClickImage {
            slot: 7,
            confidence: 0.8,
            delay_ms: 0,
            timeout_ms: 5_000,
        });
    }
    assert_eq!(Program::from_json(&program.to_json()).unwrap(), program);
}

#[test]
fn loading_clamps_out_of_range_values() {
    let program = Program::from_json(
        r#"{"root": {"type": "sequence", "children": [
            {"type": "click_image", "slot": 0, "confidence": 7.5, "delay_ms": 99999999},
            {"type": "if_else", "condition": {"kind": "image_visible", "slot": 500, "confidence": 0.0}}
        ]}}"#,
    )
    .unwrap();
    assert_eq!(program.name, "Untitled");
    let Node::Sequence { children, .. } = &program.root else {
        panic!()
    };
    assert_eq!(
        children[0],
        Node::ClickImage {
            slot: 1,
            confidence: 1.0,
            delay_ms: model::MAX_DURATION_MS,
            timeout_ms: 0
        }
    );
    assert_eq!(
        children[1],
        Node::IfElse {
            condition: Condition::ImageVisible {
                slot: crate::config::MAX_IMAGE_COUNT,
                confidence: model::MIN_CONFIDENCE
            },
            then_branch: vec![],
            else_branch: vec![]
        }
    );
}

fn seq(children: Vec<Node>) -> Program {
    Program {
        name: "t".to_owned(),
        root: Node::Sequence {
            name: String::new(),
            children,
        },
    }
}

#[test]
fn validation_names_slots_without_an_image() {
    let program = seq(vec![Node::click(2), Node::click(5), Node::click(2)]);
    let error = program.validate(|slot| slot == 5).unwrap_err();
    assert!(error.contains("slot 2 "), "{error}");
    assert!(program.validate(|_| true).is_ok());
}

#[test]
fn validation_rejects_endless_loops_that_never_pause() {
    let forever = |children| Node::Repeat { times: 0, children };
    let spins = [
        seq(vec![forever(vec![])]),
        seq(vec![forever(vec![Node::Wait { ms: 0 }])]),
        seq(vec![forever(vec![Node::IfElse {
            condition: Condition::default(),
            then_branch: vec![Node::click(1)],
            else_branch: vec![],
        }])]),
        seq(vec![Node::Repeat {
            times: 2,
            children: vec![forever(vec![])],
        }]),
    ];
    for program in spins {
        assert!(program.validate(|_| true).is_err(), "{:?}", program.root);
    }
    let paced = [
        seq(vec![forever(vec![Node::click(1)])]),
        seq(vec![forever(vec![Node::Wait { ms: 10 }])]),
        seq(vec![forever(vec![Node::Sequence {
            name: String::new(),
            children: vec![Node::Wait { ms: 1 }],
        }])]),
        seq(vec![forever(vec![forever(vec![Node::click(1)])])]),
        seq(vec![Node::Repeat {
            times: 5,
            children: vec![],
        }]),
    ];
    for program in paced {
        assert!(program.validate(|_| true).is_ok(), "{:?}", program.root);
    }
}

// --------------------------------------------------------------- editor

fn if_else(then_branch: Vec<Node>, else_branch: Vec<Node>) -> Node {
    Node::IfElse {
        condition: Condition::default(),
        then_branch,
        else_branch,
    }
}

#[test]
fn editor_round_trip_keeps_else_branches() {
    // Regression: exporting merged the Else branch into Then.
    let program = seq(vec![
        if_else(
            vec![Node::click(1)],
            vec![Node::click(2), Node::Wait { ms: 5 }],
        ),
        Node::Repeat {
            times: 2,
            children: vec![if_else(vec![], vec![Node::click(3)])],
        },
    ]);
    assert_eq!(Editor::from_program(&program).to_program(), program);
    let default = Program::default();
    assert_eq!(Editor::from_program(&default).to_program(), default);
}

#[test]
fn a_non_sequence_root_is_wrapped() {
    let program = Program {
        name: "x".to_owned(),
        root: Node::click(4),
    };
    let editor = Editor::from_program(&program);
    assert_eq!(editor.to_program().slots_used().len(), 1);
    assert!(matches!(editor.to_program().root, Node::Sequence { .. }));
}

fn find_id(editor: &Editor, label: &str) -> usize {
    editor
        .items()
        .iter()
        .find(|item| editor.label(item.id) == label)
        .unwrap_or_else(|| panic!("no item labeled {label}"))
        .id
}

#[test]
fn inserting_respects_the_selection() {
    let mut editor = Editor::from_program(&seq(vec![
        Node::click(1),
        if_else(vec![], vec![]),
        Node::click(2),
    ]));
    // After a selected action, as its next sibling (regression: became its child and
    // was lost on export).
    let first = find_id(&editor, &Node::click(1).label());
    editor.insert(Some(first), Node::Wait { ms: 1 });
    // A selected If → into Then; a selected Else branch → into Else.
    let condition = find_id(&editor, &if_else(vec![], vec![]).label());
    editor.insert(Some(condition), Node::click(3));
    let else_id = find_id(&editor, "Else");
    editor.insert(Some(else_id), Node::click(4));
    // Nothing selected → end of the main sequence.
    editor.insert(None, Node::Wait { ms: 9 });
    assert_eq!(
        editor.to_program(),
        seq(vec![
            Node::click(1),
            Node::Wait { ms: 1 },
            if_else(vec![Node::click(3)], vec![Node::click(4)]),
            Node::click(2),
            Node::Wait { ms: 9 },
        ])
    );
    // Parents always come before their children (the tree control relies on it).
    for (index, item) in editor.items().iter().enumerate() {
        if let Some(parent) = item.parent {
            assert!(editor.items()[..index].iter().any(|p| p.id == parent));
        }
    }
}

#[test]
fn inserting_an_if_adds_both_branches() {
    let mut editor = Editor::from_program(&seq(vec![]));
    let id = editor.insert(None, if_else(vec![], vec![]));
    let branches: Vec<String> = editor.children(id).map(|c| editor.label(c.id)).collect();
    assert_eq!(branches, ["Then", "Else"]);
}

#[test]
fn deleting_removes_subtrees_but_protects_root_and_branches() {
    let mut editor = Editor::from_program(&seq(vec![
        Node::Repeat {
            times: 2,
            children: vec![if_else(vec![Node::click(1)], vec![])],
        },
        Node::click(2),
    ]));
    assert!(editor.delete(editor.root_id()).is_err());
    assert!(editor.delete(find_id(&editor, "Then")).is_err());
    editor.delete(find_id(&editor, "Loop [2 times]")).unwrap();
    assert_eq!(editor.to_program(), seq(vec![Node::click(2)]));
    assert_eq!(editor.items().len(), 2);
}

#[test]
fn moving_swaps_whole_subtrees_among_siblings() {
    let repeat = Node::Repeat {
        times: 2,
        children: vec![Node::click(9)],
    };
    let mut editor =
        Editor::from_program(&seq(vec![Node::click(1), repeat.clone(), Node::click(2)]));
    let repeat_id = find_id(&editor, "Loop [2 times]");
    assert!(editor.move_item(repeat_id, true));
    assert_eq!(
        editor.to_program(),
        seq(vec![repeat.clone(), Node::click(1), Node::click(2)])
    );
    assert!(!editor.move_item(repeat_id, true), "already first");
    assert!(editor.move_item(repeat_id, false));
    assert!(editor.move_item(repeat_id, false));
    assert_eq!(
        editor.to_program(),
        seq(vec![Node::click(1), Node::click(2), repeat])
    );
    assert!(!editor.move_item(editor.root_id(), true));
    // A child never leaves its parent.
    let inner = find_id(&editor, &Node::click(9).label());
    assert!(!editor.move_item(inner, true));
}

// ------------------------------------------------------------- executor

/// Slot 1 and 2 are on the fake screen; slot 3 is not.
fn job_for(program: Program, screen: &FakeScreen) -> Box<LogicJob> {
    let absent = PreparedTemplate::new(RgbaImage::from_fn(32, 32, |x, y| {
        Rgba([
            ((x * 37 + y * 11) % 256) as u8,
            (x * 3) as u8,
            (y * 5) as u8,
            255,
        ])
    }))
    .unwrap();
    let templates = vec![
        Some(template_from(screen, 40, 30, 32)),   // center (56, 46)
        Some(template_from(screen, 200, 120, 32)), // center (216, 136)
        Some(absent),
    ];
    Box::new(LogicJob::new(program, templates, ClickButton::Left, 1))
}

fn run_program(program: Program, mouse: &mut FakeMouse) -> (StopReason, Vec<(i32, i32)>) {
    let mut screen = textured_screen(300, 200, (0, 0));
    let job = job_for(program, &screen);
    let handle = RunHandle::new(crate::engine::JobKind::Logic);
    let reason = run_blocking(job, &handle, mouse, &mut screen);
    let clicks = mouse.log().clicks.iter().map(|click| click.0).collect();
    (reason, clicks)
}

const A: (i32, i32) = (56, 46);
const B: (i32, i32) = (216, 136);

fn quick_click(slot: usize) -> Node {
    Node::ClickImage {
        slot,
        confidence: 0.9,
        delay_ms: 0,
        timeout_ms: 0,
    }
}

#[test]
fn runs_sequences_loops_and_branches_in_order() {
    let program = seq(vec![
        quick_click(1),
        Node::Repeat {
            times: 2,
            children: vec![quick_click(2), Node::Wait { ms: 1 }],
        },
        // Slot 3 is absent → Else; slot 1 is present → Then.
        if_else(vec![quick_click(1)], vec![quick_click(2)]),
        Node::IfElse {
            condition: Condition::ImageVisible {
                slot: 3,
                confidence: 0.9,
            },
            then_branch: vec![quick_click(1)],
            else_branch: vec![quick_click(2)],
        },
    ]);
    let (reason, clicks) = run_program(program, &mut FakeMouse::at(150, 150));
    assert_eq!(reason, StopReason::Completed);
    assert_eq!(clicks, vec![A, B, B, A, B]);
}

#[test]
fn a_timed_out_click_ends_its_sequence_but_not_the_loop() {
    let give_up = Node::ClickImage {
        slot: 3,
        confidence: 0.9,
        delay_ms: 0,
        timeout_ms: 30,
    };
    let program = seq(vec![
        Node::Repeat {
            times: 3,
            children: vec![quick_click(1), give_up.clone(), quick_click(2)],
        },
        quick_click(1),
    ]);
    let (reason, clicks) = run_program(program, &mut FakeMouse::at(150, 150));
    assert_eq!(reason, StopReason::Completed);
    // B is never reached: each pass stops at the timeout; the loop goes on.
    assert_eq!(clicks, vec![A, A, A, A]);

    // At the top level a failure ends the program.
    let (reason, clicks) = run_program(
        seq(vec![give_up, quick_click(1)]),
        &mut FakeMouse::at(150, 150),
    );
    assert_eq!(reason, StopReason::Completed);
    assert!(clicks.is_empty());
}

#[test]
fn the_fail_safe_stops_a_program() {
    let mut mouse = FakeMouse::at(150, 150);
    mouse.log().flee_to_corner_after = Some(2);
    let program = seq(vec![Node::Repeat {
        times: 0,
        children: vec![quick_click(1)],
    }]);
    let (reason, clicks) = run_program(program, &mut mouse);
    assert_eq!(reason, StopReason::FailSafe);
    assert_eq!(clicks.len(), 2);
}

#[test]
fn a_missing_image_is_an_error_not_a_hang() {
    let (reason, _) = run_program(seq(vec![quick_click(9)]), &mut FakeMouse::at(150, 150));
    assert!(matches!(reason, StopReason::Error(_)), "{reason:?}");
    assert!(reason.describe().contains("slot 9"));
}

#[test]
fn a_stop_request_ends_an_endless_program() {
    let handle = std::sync::Arc::new(RunHandle::new(crate::engine::JobKind::Logic));
    let mut screen = textured_screen(300, 200, (0, 0));
    let job = job_for(
        seq(vec![Node::Repeat {
            times: 0,
            children: vec![Node::ClickImage {
                slot: 3,
                confidence: 0.9,
                delay_ms: 0,
                timeout_ms: 0,
            }],
        }]),
        &screen,
    );
    let thread_handle = std::sync::Arc::clone(&handle);
    let worker = std::thread::spawn(move || {
        run_blocking(
            job,
            &thread_handle,
            &mut FakeMouse::at(150, 150),
            &mut screen,
        )
    });
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(
        handle.activity().contains("slot 3"),
        "{}",
        handle.activity()
    );
    let asked = std::time::Instant::now();
    handle.request_stop();
    assert_eq!(worker.join().unwrap(), StopReason::Requested);
    assert!(asked.elapsed() < std::time::Duration::from_millis(500));
}
