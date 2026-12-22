//! One flow being edited: undo history, selection, problems, and when to save.

use crate::flow::{self, Flow, ImageAsset, Look, Place, Step, StepId, edit::looks, problems};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

const UNDO_STEPS: usize = 200;

pub struct Doc {
    pub flow: Flow,
    /// The last committed state; what runs and what is on disk (soon).
    pub shared: Arc<Flow>,
    undo: Vec<(Arc<Flow>, Vec<StepId>)>,
    redo: Vec<(Arc<Flow>, Vec<StepId>)>,
    last_change: Option<(Instant, Option<egui::Id>)>,
    pub selection: Vec<StepId>,
    /// Where a Shift-selection starts.
    pub anchor: Option<StepId>,
    pub collapsed: HashSet<StepId>,
    pub problems: Vec<(StepId, String)>,
    pub unsaved: Option<Instant>,
}

/// Steps on the clipboard, as readable JSON that can also be sent to someone.
#[derive(Serialize, Deserialize)]
pub struct Clip {
    pub rusty_steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub images: BTreeMap<String, ImageAsset>,
}

fn visit<'a>(steps: &'a [Step], out: &mut Vec<&'a Look>) {
    for step in steps {
        out.extend(looks(&step.action));
        step.action
            .bodies()
            .into_iter()
            .for_each(|body| visit(body, out));
    }
}

pub fn images_used(steps: &[Step]) -> BTreeSet<String> {
    let mut found = Vec::new();
    visit(steps, &mut found);
    found.into_iter().map(|look| look.image.clone()).collect()
}

impl Doc {
    pub fn new(flow: Flow) -> Self {
        let shared = Arc::new(flow.clone());
        Self {
            problems: problems(&flow),
            flow,
            shared,
            undo: Vec::new(),
            redo: Vec::new(),
            last_change: None,
            selection: Vec::new(),
            anchor: None,
            collapsed: HashSet::new(),
            unsaved: None,
        }
    }

    /// Notices edits made since the last call and makes them undoable. Edits in the same
    /// widget (`source`) shortly after another become one undo step.
    pub fn commit(&mut self, source: Option<egui::Id>) -> bool {
        if self.flow == *self.shared {
            return false;
        }
        let now = Instant::now();
        let same = self.last_change.is_some_and(|(at, from)| {
            source.is_some() && from == source && now - at < Duration::from_millis(1500)
        });
        if !same || self.undo.is_empty() {
            self.undo
                .push((self.shared.clone(), self.selection.clone()));
            if self.undo.len() > UNDO_STEPS {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_change = Some((now, source));
        self.publish();
        true
    }

    fn publish(&mut self) {
        self.shared = Arc::new(self.flow.clone());
        self.problems = problems(&self.flow);
        self.unsaved = Some(Instant::now());
        self.selection
            .retain(|id| flow::find(&self.flow.steps, *id).is_some());
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        self.commit(None);
        if let Some((flow, selection)) = self.undo.pop() {
            self.redo
                .push((self.shared.clone(), self.selection.clone()));
            self.restore(&flow, selection);
        }
    }

    pub fn redo(&mut self) {
        if let Some((flow, selection)) = self.redo.pop() {
            self.undo
                .push((self.shared.clone(), self.selection.clone()));
            self.restore(&flow, selection);
        }
    }

    fn restore(&mut self, flow: &Flow, selection: Vec<StepId>) {
        self.flow = flow.clone();
        self.selection = selection;
        self.last_change = None;
        self.publish();
    }

    pub fn problem(&self, id: StepId) -> Option<&str> {
        self.problems
            .iter()
            .find(|(step, _)| *step == id)
            .map(|(_, text)| text.as_str())
    }

    pub fn select(&mut self, id: StepId) {
        self.selection = vec![id];
        self.anchor = Some(id);
    }

    /// The selected step, if it is just one.
    pub fn single(&self) -> Option<StepId> {
        match self.selection[..] {
            [id] => Some(id),
            _ => None,
        }
    }

    /// Selected steps without those that are inside another selected step, in flow order.
    pub fn selected_steps(&self) -> Vec<&Step> {
        fn walk<'a>(steps: &'a [Step], chosen: &[StepId], out: &mut Vec<&'a Step>) {
            for step in steps {
                if chosen.contains(&step.id) {
                    out.push(step);
                } else {
                    step.action
                        .bodies()
                        .into_iter()
                        .for_each(|b| walk(b, chosen, out));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.flow.steps, &self.selection, &mut out);
        out
    }

    /// After the selection, or at the end.
    pub fn insertion_place(&self) -> Place {
        self.selected_steps()
            .last()
            .map_or(Place::End, |step| Place::After(step.id))
    }

    pub fn insert(&mut self, place: Place, steps: Vec<Step>) {
        self.selection = steps.iter().map(|s| s.id).collect();
        self.anchor = self.selection.first().copied();
        if let Place::First(id, _) | Place::Last(id, _) = place {
            self.collapsed.remove(&id);
        }
        flow::insert(&mut self.flow.steps, place, steps);
    }

    pub fn delete_selected(&mut self) {
        // Keep the keyboard going: select what comes after, or before.
        let order = self.visible_order();
        let last = order.iter().rposition(|id| self.selection.contains(id));
        let next = last.and_then(|last| {
            let left = |id: &&StepId| !self.selection.contains(id);
            order[last..]
                .iter()
                .find(left)
                .or_else(|| order[..last].iter().rev().find(left))
                .copied()
        });
        flow::take_all(&mut self.flow.steps, &self.selection);
        self.selection = next
            .filter(|id| flow::find(&self.flow.steps, *id).is_some())
            .into_iter()
            .collect();
        self.anchor = self.selection.first().copied();
    }

    pub fn duplicate_selected(&mut self) {
        let mut copies: Vec<Step> = self.selected_steps().into_iter().cloned().collect();
        if copies.is_empty() {
            return;
        }
        flow::renew_ids(&mut copies);
        self.insert(self.insertion_place(), copies);
    }

    pub fn copy_selected(&self) -> Option<String> {
        let steps: Vec<Step> = self.selected_steps().into_iter().cloned().collect();
        if steps.is_empty() {
            return None;
        }
        let used = images_used(&steps);
        let images = self.flow.images.iter().filter(|(id, _)| used.contains(*id));
        let clip = Clip {
            images: images.map(|(id, a)| (id.clone(), a.clone())).collect(),
            rusty_steps: steps,
        };
        serde_json::to_string_pretty(&clip).ok()
    }

    /// Pastes copied steps; `false` if the text is something else.
    pub fn paste(&mut self, text: &str, place: Place) -> bool {
        let Ok(mut clip) = serde_json::from_str::<Clip>(text) else {
            return false;
        };
        flow::renew_ids(&mut clip.rusty_steps);
        for (id, image) in clip.images {
            self.flow.images.entry(id).or_insert(image);
        }
        self.insert(place, clip.rusty_steps);
        true
    }

    /// Moves the selection one place up or down among its neighbors.
    pub fn nudge(&mut self, down: bool) {
        fn go(steps: &mut [Step], id: StepId, down: bool) -> bool {
            if let Some(i) = steps.iter().position(|s| s.id == id) {
                let j = if down { i + 1 } else { i.wrapping_sub(1) };
                if j < steps.len() {
                    steps.swap(i, j);
                }
                return true;
            }
            steps
                .iter_mut()
                .any(|s| s.action.bodies_mut().into_iter().any(|b| go(b, id, down)))
        }
        if let Some(id) = self.single() {
            go(&mut self.flow.steps, id, down);
        }
    }

    /// Puts the selected steps into a new container.
    pub fn wrap_selected(&mut self, make: impl FnOnce(Vec<Step>) -> Step) {
        let ids: Vec<StepId> = self.selected_steps().iter().map(|s| s.id).collect();
        let Some(first) = ids.first() else { return };
        // A marker keeps the place while the steps are taken out.
        let marker = Step::new(flow::Action::Break);
        let marker_id = marker.id;
        flow::insert(&mut self.flow.steps, Place::Before(*first), vec![marker]);
        let taken = flow::take_all(&mut self.flow.steps, &ids);
        self.insert(Place::Before(marker_id), vec![make(taken)]);
        flow::remove(&mut self.flow.steps, marker_id);
    }

    /// Replaces a container by its contents.
    pub fn unwrap(&mut self, id: StepId) {
        let Some(step) = flow::find(&self.flow.steps, id) else {
            return;
        };
        let inside: Vec<Step> = step
            .action
            .bodies()
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        if inside.is_empty() {
            return;
        }
        self.insert(Place::After(id), inside);
        flow::remove(&mut self.flow.steps, id);
    }

    /// Ids of all steps not hidden in a collapsed container, top to bottom.
    pub fn visible_order(&self) -> Vec<StepId> {
        fn walk(steps: &[Step], collapsed: &HashSet<StepId>, out: &mut Vec<StepId>) {
            for step in steps {
                out.push(step.id);
                if !collapsed.contains(&step.id) {
                    step.action
                        .bodies()
                        .into_iter()
                        .for_each(|b| walk(b, collapsed, out));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.flow.steps, &self.collapsed, &mut out);
        out
    }

    /// Opens every container around a step, so it can be seen.
    pub fn reveal(&mut self, id: StepId) {
        fn walk(steps: &[Step], id: StepId, open: &mut Vec<StepId>) -> bool {
            steps.iter().any(|step| {
                step.id == id
                    || (step.action.bodies().into_iter().any(|b| walk(b, id, open)) && {
                        open.push(step.id);
                        true
                    })
            })
        }
        let mut open = Vec::new();
        walk(&self.flow.steps, id, &mut open);
        open.iter().for_each(|id| {
            self.collapsed.remove(id);
        });
        self.select(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{Action, Branch};

    fn comment(text: &str) -> Step {
        Action::Comment { text: text.into() }.into()
    }
    fn names(steps: &[Step]) -> String {
        steps
            .iter()
            .map(|s| match &s.action {
                Action::Comment { text } => text.clone(),
                Action::Repeat { body, .. } => format!("[{}]", names(body)),
                _ => "?".into(),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn doc() -> Doc {
        let mut flow = Flow::new("t");
        flow.steps = ["a", "b", "c", "d"].map(comment).to_vec();
        Doc::new(flow)
    }
    fn repeat(body: Vec<Step>) -> Step {
        Action::Repeat {
            times: "2".into(),
            body,
        }
        .into()
    }

    #[test]
    fn wrap_unwrap_and_undo() {
        let mut d = doc();
        d.selection = vec![d.flow.steps[1].id, d.flow.steps[2].id];
        d.wrap_selected(repeat);
        assert!(d.commit(None));
        assert_eq!(names(&d.flow.steps), "a [b c] d");
        let id = d.single().unwrap();
        d.unwrap(id);
        d.commit(None);
        assert_eq!(names(&d.flow.steps), "a b c d");
        assert_eq!(d.selection.len(), 2);
        d.undo();
        assert_eq!(names(&d.flow.steps), "a [b c] d");
        d.undo();
        assert_eq!(names(&d.flow.steps), "a b c d");
        assert!(!d.can_undo());
        d.redo();
        d.redo();
        assert_eq!(names(&d.flow.steps), "a b c d");
        assert!(!d.can_redo());
    }

    #[test]
    fn typing_is_one_undo_step() {
        let mut d = doc();
        let field = Some(egui::Id::unique("field"));
        for name in ["n", "na", "nam"] {
            d.flow.name = name.into();
            assert!(d.commit(field));
        }
        assert!(!d.commit(field), "nothing changed");
        d.undo();
        assert_eq!(d.flow.name, "t");
    }

    #[test]
    fn copies_travel_with_their_images() {
        let mut d = doc();
        let image = d.flow.add_image("Knopf", vec![1, 2, 3]);
        d.flow.add_image("unrelated", vec![4]);
        d.flow.steps.push(repeat(vec![
            Action::Click {
                target: flow::Target::Image {
                    look: Look {
                        image: image.clone(),
                        ..Look::default()
                    },
                    dx: 0,
                    dy: 0,
                },
                button: Default::default(),
                kind: Default::default(),
                times: "1".into(),
                wait: "10".into(),
            }
            .into(),
        ]));
        d.selection = vec![d.flow.steps[4].id];
        let text = d.copy_selected().unwrap();
        let mut other = Doc::new(Flow::new("other"));
        assert!(!other.paste("hello", Place::End));
        assert!(other.paste(&text, Place::End));
        assert_eq!(other.flow.images.keys().collect::<Vec<_>>(), [&image]);
        assert!(other.commit(None));
        assert_eq!(other.problems, []);
        assert_ne!(other.flow.steps[0].id, d.flow.steps[4].id);
    }

    #[test]
    fn deleting_moves_the_selection_on() {
        let mut d = doc();
        d.select(d.flow.steps[3].id);
        d.delete_selected();
        assert_eq!(d.single(), Some(d.flow.steps[2].id));
        d.select(d.flow.steps[0].id);
        d.nudge(true);
        assert_eq!(names(&d.flow.steps), "b a c");
        d.insert(Place::End, vec![repeat(vec![])]);
        let container = d.single().unwrap();
        d.collapsed.insert(container);
        d.insert(Place::First(container, Branch::Main), vec![comment("x")]);
        assert_eq!(names(&d.flow.steps), "b a c [x]");
        assert!(d.collapsed.is_empty());
    }
}
