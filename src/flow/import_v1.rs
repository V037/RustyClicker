//! Brings programs and image lists of RustyClicker 1.x over as flows.

use super::model::*;
use serde_json::Value as Json;

/// Turns a 1.x settings file into flows. `load_png` reads an image file as PNG bytes.
pub fn import_v1(json: &Json, load_png: &dyn Fn(&str) -> Option<Vec<u8>>) -> Vec<Flow> {
    let paths: Vec<Option<&str>> = json["image"]["image_paths"]
        .as_array()
        .map(|a| a.iter().map(Json::as_str).collect())
        .unwrap_or_default();
    let mut flows = Vec::new();

    // The image clicker: click each image in turn, forever.
    let mut clicker = Flow::new("Image clicker (from 1.x)");
    let pause = json["image"]["click_delay_ms"].as_f64().unwrap_or(100.0) / 1000.0;
    let mut body = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        if let Some(png) = path.and_then(load_png) {
            let image = clicker.add_image(format!("Image {}", i + 1), png);
            body.push(click(image, 0.9, String::new()));
            body.push(wait(pause));
        }
    }
    if !body.is_empty() {
        clicker.steps = vec![
            Action::Repeat {
                times: String::new(),
                body,
            }
            .into(),
        ];
        flows.push(clicker);
    }

    // The Logic Builder program, unless it is empty or still the untouched example.
    let root = &json["logic"]["root"];
    if !root.is_null() && *root != example_program() {
        let name = json["logic"]["name"].as_str().unwrap_or("Program");
        let mut flow = Flow::new(format!("{name} (from 1.x)"));
        let mut images = vec![None; paths.len() + 1];
        let mut image_for = |flow: &mut Flow, slot: usize| -> String {
            if slot == 0 || slot >= images.len() {
                return String::new();
            }
            images[slot]
                .get_or_insert_with(|| {
                    paths[slot - 1]
                        .and_then(load_png)
                        .map(|png| flow.add_image(format!("Image {slot}"), png))
                        .unwrap_or_default()
                })
                .clone()
        };
        let mut steps = Vec::new();
        convert(root, &mut flow, &mut image_for, &mut steps);
        flow.steps = match steps.len() {
            // The outermost "Main" sequence is just the flow itself.
            1 if matches!(steps[0].action, Action::Group { .. }) => {
                let body = steps[0].action.bodies_mut().remove(0);
                std::mem::take(body)
            }
            _ => steps,
        };
        if !flow.steps.is_empty() {
            flows.push(flow);
        }
    }
    flows
}

fn example_program() -> Json {
    let click = |slot: u32| {
        serde_json::json!({"type": "click_image", "slot": slot, "confidence": 0.9,
            "delay_ms": 100, "timeout_ms": 0})
    };
    serde_json::json!({"type": "sequence", "name": "Main", "children": [
        click(1),
        {"type": "repeat", "times": 3, "children": [click(2)]},
        {"type": "if_else",
         "condition": {"kind": "image_visible", "slot": 3, "confidence": 0.9},
         "then_branch": [click(3)], "else_branch": []}
    ]})
}

fn click(image: String, strict: f32, wait: String) -> Step {
    Action::Click {
        target: Target::Image {
            look: Look {
                image,
                strict: strict.clamp(0.5, 0.99),
                ..Look::default()
            },
            dx: 0,
            dy: 0,
        },
        button: Button::Left,
        kind: ClickKind::Single,
        times: "1".to_owned(),
        wait,
    }
    .into()
}

fn wait(seconds: f64) -> Step {
    Action::Wait {
        seconds: seconds.to_string(),
        up_to: String::new(),
    }
    .into()
}

type ImageFor<'a> = &'a mut dyn FnMut(&mut Flow, usize) -> String;

fn convert(node: &Json, flow: &mut Flow, image_for: ImageFor<'_>, out: &mut Vec<Step>) {
    let mut children = |key: &str, flow: &mut Flow| {
        let mut steps = Vec::new();
        for child in node[key].as_array().into_iter().flatten() {
            convert(child, flow, image_for, &mut steps);
        }
        steps
    };
    match node["type"].as_str().unwrap_or("") {
        "sequence" => {
            let body = children("children", flow);
            let name = node["name"].as_str().unwrap_or("Sequence").to_owned();
            out.push(Action::Group { name, body }.into());
        }
        "repeat" => {
            let times = match node["times"].as_u64().unwrap_or(0) {
                0 => String::new(),
                n => n.to_string(),
            };
            let body = children("children", flow);
            out.push(Action::Repeat { times, body }.into());
        }
        "if_else" => {
            let condition = &node["condition"];
            // Very old files store free text such as "Slot 3 Detected".
            let slot = condition["slot"].as_u64().or_else(|| {
                let digits: String = condition
                    .as_str()?
                    .chars()
                    .skip_while(|c| !c.is_ascii_digit())
                    .take_while(char::is_ascii_digit)
                    .collect();
                digits.parse().ok()
            });
            let (yes, no) = (children("then_branch", flow), children("else_branch", flow));
            let look = Look {
                image: image_for(flow, slot.unwrap_or(1) as usize),
                strict: strictness(condition),
                ..Look::default()
            };
            out.push(
                Action::If {
                    cond: Cond::one(Check::Image { look }),
                    yes,
                    no,
                }
                .into(),
            );
        }
        "click_image" => {
            let image = image_for(flow, node["slot"].as_u64().unwrap_or(1) as usize);
            let give_up = match node["timeout_ms"].as_f64().unwrap_or(0.0) {
                0.0 => String::new(),
                ms => (ms / 1000.0).to_string(),
            };
            out.push(click(image, strictness(node), give_up));
            let delay = node["delay_ms"].as_f64().unwrap_or(0.0);
            if delay > 0.0 {
                out.push(wait(delay / 1000.0));
            }
        }
        "wait" => out.push(wait(node["ms"].as_f64().unwrap_or(0.0) / 1000.0)),
        _ => {}
    }
}

fn strictness(node: &Json) -> f32 {
    node["confidence"].as_f64().unwrap_or(0.9) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_images_and_program() {
        let mut json = serde_json::json!({
            "image": {"image_paths": ["a.png", null, "gone.png"], "click_delay_ms": 250},
            "logic": {"name": "Farm", "root": example_program()}
        });
        let load = |p: &str| (p != "gone.png").then(|| p.as_bytes().to_vec());
        // The untouched example program is not worth importing.
        let flows = import_v1(&json, &load);
        assert_eq!(flows.len(), 1);
        assert_eq!(flows[0].images.len(), 1);
        assert_eq!(flows[0].steps[0].action.bodies()[0].len(), 2);

        json["logic"]["root"]["children"][0]["timeout_ms"] = 1500.into();
        json["logic"]["root"]["children"][2]["condition"] = "Slot 1 Detected".into();
        let flows = import_v1(&json, &load);
        let farm = &flows[1];
        assert_eq!(farm.name, "Farm (from 1.x)");
        // click, wait, repeat, if
        assert_eq!(farm.steps.len(), 4);
        let Action::Click {
            wait,
            target: Target::Image { look, .. },
            ..
        } = &farm.steps[0].action
        else {
            panic!()
        };
        assert_eq!(wait, "1.5");
        assert!(farm.images.contains_key(&look.image));
        // Slot 2 has no image: the step stays, and the checker points it out.
        assert!(!crate::flow::problems(farm).is_empty());
        let Action::If { cond, .. } = &farm.steps[3].action else {
            panic!()
        };
        assert_eq!(
            cond.tests[0].check,
            Check::Image {
                look: Look {
                    image: look.image.clone(),
                    strict: 0.9,
                    ..Look::default()
                }
            }
        );
    }
}
