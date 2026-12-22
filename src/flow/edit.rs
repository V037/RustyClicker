//! Editing the step tree by step id.

use super::model::{Action, Check, Items, Look, Step, StepId, Target, next_id};

/// Which nested list of a step: the body (or "then"), or the "otherwise" part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Branch {
    Main,
    Else,
}

/// Where to put steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Before(StepId),
    After(StepId),
    /// At the start of a container's branch.
    First(StepId, Branch),
    /// At the end of a container's branch.
    Last(StepId, Branch),
    /// At the end of the flow.
    End,
}

pub fn find(steps: &[Step], id: StepId) -> Option<&Step> {
    steps.iter().find_map(|step| {
        if step.id == id {
            Some(step)
        } else {
            step.action
                .bodies()
                .into_iter()
                .find_map(|body| find(body, id))
        }
    })
}

pub fn find_mut(steps: &mut [Step], id: StepId) -> Option<&mut Step> {
    steps.iter_mut().find_map(|step| {
        if step.id == id {
            Some(step)
        } else {
            step.action
                .bodies_mut()
                .into_iter()
                .find_map(|body| find_mut(body, id))
        }
    })
}

/// Is `id` this step or somewhere inside it?
pub fn contains(step: &Step, id: StepId) -> bool {
    find(std::slice::from_ref(step), id).is_some()
}

/// The list holding `id`, and its position there.
fn locate(steps: &mut Vec<Step>, id: StepId) -> Option<(&mut Vec<Step>, usize)> {
    if let Some(at) = steps.iter().position(|step| step.id == id) {
        return Some((steps, at));
    }
    steps
        .iter_mut()
        .flat_map(|step| step.action.bodies_mut())
        .find_map(|body| locate(body, id))
}

pub fn remove(steps: &mut Vec<Step>, id: StepId) -> Option<Step> {
    locate(steps, id).map(|(list, at)| list.remove(at))
}

/// Removes the steps with these ids and returns them in document order. A selected step
/// inside another selected one stays inside it.
pub fn take_all(steps: &mut Vec<Step>, ids: &[StepId]) -> Vec<Step> {
    let mut taken = Vec::new();
    let mut i = 0;
    while i < steps.len() {
        if ids.contains(&steps[i].id) {
            taken.push(steps.remove(i));
        } else {
            for body in steps[i].action.bodies_mut() {
                taken.extend(take_all(body, ids));
            }
            i += 1;
        }
    }
    taken
}

/// Inserts steps; if the place no longer exists they go to the end of the flow.
pub fn insert(steps: &mut Vec<Step>, place: Place, new: Vec<Step>) {
    let branch_index = |branch| usize::from(branch == Branch::Else);
    let (list, at) = match place {
        Place::Before(id) | Place::After(id) if find(steps, id).is_some() => {
            let (list, at) = locate(steps, id).expect("just found");
            (list, at + usize::from(matches!(place, Place::After(_))))
        }
        Place::First(id, branch) | Place::Last(id, branch)
            if find(steps, id)
                .is_some_and(|step| step.action.bodies().len() > branch_index(branch)) =>
        {
            let step = find_mut(steps, id).expect("just found");
            let list = step.action.bodies_mut().swap_remove(branch_index(branch));
            let at = if matches!(place, Place::First(..)) {
                0
            } else {
                list.len()
            };
            (list, at)
        }
        _ => {
            let at = steps.len();
            (steps, at)
        }
    };
    list.splice(at..at, new);
}

/// Gives copies their own identity.
pub fn renew_ids(steps: &mut [Step]) {
    for step in steps {
        step.id = next_id();
        for body in step.action.bodies_mut() {
            renew_ids(body);
        }
    }
}

/// The images a step itself looks for (not those of steps inside it).
pub fn looks(action: &Action) -> Vec<&Look> {
    fn target(t: &Target) -> Option<&Look> {
        match t {
            Target::Image { look, .. } => Some(look),
            _ => None,
        }
    }
    match action {
        Action::Click { target: t, .. }
        | Action::Move { target: t, .. }
        | Action::ReadColor { target: t, .. } => target(t).into_iter().collect(),
        Action::Drag { from, to, .. } => target(from).into_iter().chain(target(to)).collect(),
        Action::WaitUntil { cond, .. } | Action::If { cond, .. } | Action::While { cond, .. } => {
            cond.tests
                .iter()
                .filter_map(|test| match &test.check {
                    Check::Image { look } => Some(look),
                    _ => None,
                })
                .collect()
        }
        Action::ForEach {
            items: Items::Matches { look },
            ..
        } => vec![look],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::Action;

    fn note(text: &str) -> Step {
        Action::Comment {
            text: text.to_owned(),
        }
        .into()
    }

    fn outline(steps: &[Step]) -> String {
        steps
            .iter()
            .map(|step| match &step.action {
                Action::Comment { text } => text.clone(),
                other => format!(
                    "[{}]",
                    other
                        .bodies()
                        .iter()
                        .map(|b| outline(b))
                        .collect::<Vec<_>>()
                        .join("|")
                ),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn sample() -> (Vec<Step>, StepId, StepId) {
        let cond = crate::flow::Cond::one(crate::flow::Check::Calc {
            expr: "true".into(),
        });
        let branch: Step = Action::If {
            cond,
            yes: vec![note("b"), note("c")],
            no: vec![note("d")],
        }
        .into();
        let (if_id, c_id) = (branch.id, branch.action.bodies()[0][1].id);
        (vec![note("a"), branch, note("e")], if_id, c_id)
    }

    #[test]
    fn insert_everywhere() {
        let (mut s, if_id, c) = sample();
        insert(&mut s, Place::Before(c), vec![note("1"), note("2")]);
        insert(&mut s, Place::After(c), vec![note("3")]);
        insert(&mut s, Place::First(if_id, Branch::Else), vec![note("4")]);
        insert(&mut s, Place::Last(if_id, Branch::Else), vec![note("5")]);
        insert(&mut s, Place::End, vec![note("6")]);
        // Gone, or not a container: goes to the end instead of vanishing.
        insert(&mut s, Place::After(u64::MAX), vec![note("7")]);
        insert(&mut s, Place::Last(c, Branch::Main), vec![note("8")]);
        assert_eq!(outline(&s), "a [b 1 2 c 3|4 d 5] e 6 7 8");
    }

    #[test]
    fn take_keeps_nesting_and_order() {
        let (mut s, if_id, c) = sample();
        let e = s[2].id;
        assert!(contains(&s[1], c) && !contains(&s[0], c));
        let taken = take_all(&mut s, &[e, c]);
        assert_eq!(
            (outline(&taken), outline(&s)),
            ("c e".into(), "a [b|d]".into())
        );
        let (mut s, if2, c2) = sample();
        let taken = take_all(&mut s, &[c2, if2]);
        assert_eq!(outline(&taken), "[b c|d]");
        assert!(remove(&mut s, if_id).is_none());
    }

    #[test]
    fn copies_get_new_ids() {
        let (s, _, c) = sample();
        let mut copy = s.clone();
        renew_ids(&mut copy);
        assert!(find(&copy, c).is_none() && find(&s, c).is_some());
    }
}
