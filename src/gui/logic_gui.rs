//! The Logic Builder panel: edits a [`crate::logic::Program`] in a tree control and runs
//! it. The program model, editing rules and execution live in `crate::logic`; this file
//! holds the Win32 glue (tree, property fields, commands).

use super::{
    preferences::vk_to_string,
    state::{AppState, get_text, set_text},
    ui::LogicStep,
};
use crate::engine::JobKind;
use crate::logic::{Branch, Condition, Editor, Item, LogicJob, Node, Program};
use std::fs;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::{
            Controls::{
                HTREEITEM, SetWindowTheme, TVE_EXPAND, TVGN_CARET, TVI_LAST, TVI_ROOT, TVIF_PARAM,
                TVIF_TEXT, TVINSERTSTRUCTW, TVINSERTSTRUCTW_0, TVITEMW, TVM_DELETEITEM, TVM_EXPAND,
                TVM_INSERTITEMW, TVM_SELECTITEM, TVM_SETBKCOLOR, TVM_SETINDENT, TVM_SETITEMHEIGHT,
                TVM_SETITEMW, TVM_SETLINECOLOR, TVM_SETTEXTCOLOR,
            },
            WindowsAndMessaging::{MB_ICONERROR, MB_ICONWARNING, SendMessageW},
        },
    },
    core::{PWSTR, w},
};

/// What the properties card shows for the selected item.
pub(crate) struct StepInfo {
    pub(crate) title: &'static str,
    pub(crate) description: &'static str,
    pub(crate) fields: Vec<(&'static str, String)>,
}

/// Describes the selected item (`None` = nothing selected).
pub(crate) fn step_info(editor: &Editor, id: Option<usize>) -> StepInfo {
    let info = |title, description, fields| StepInfo {
        title,
        description,
        fields,
    };
    match id.and_then(|id| editor.get(id)).map(|item| &item.item) {
        None => info(
            "No step selected",
            "Select a step in the program to edit it, or add one.",
            vec![],
        ),
        Some(Item::Branch(Branch::Then)) => info(
            "Then",
            "Steps here run when the If condition holds. Add steps while it is selected.",
            vec![],
        ),
        Some(Item::Branch(Branch::Else)) => info(
            "Else",
            "Steps here run when the If condition does not hold.",
            vec![],
        ),
        Some(Item::Node(node)) => match node {
            Node::Sequence { name, .. } => info(
                "Program",
                "Runs its steps from top to bottom.",
                vec![("Name", name.clone())],
            ),
            Node::Repeat { times, .. } => info(
                "Loop",
                "Repeats the steps inside it. 0 repeats until you stop.",
                vec![("Times", times.to_string())],
            ),
            Node::IfElse {
                condition: Condition::ImageVisible { slot, confidence },
                ..
            } => info(
                "If image is visible",
                "Looks once; runs Then if the image is on screen, else Else.",
                vec![
                    ("Image slot", slot.to_string()),
                    ("Confidence (0.1 - 1.0)", format!("{confidence:.2}")),
                ],
            ),
            Node::ClickImage {
                slot,
                confidence,
                delay_ms,
                timeout_ms,
            } => info(
                "Click image",
                "Waits until the image appears, then clicks it. Give up after 0 waits forever.",
                vec![
                    ("Image slot", slot.to_string()),
                    ("Confidence (0.1 - 1.0)", format!("{confidence:.2}")),
                    ("Pause after click (ms)", delay_ms.to_string()),
                    ("Give up after (ms)", timeout_ms.to_string()),
                ],
            ),
            Node::Wait { ms } => info(
                "Wait",
                "Pauses before the next step.",
                vec![("Duration (ms)", ms.to_string())],
            ),
        },
    }
}

/// Rebuilds the tree control from the editor, expands everything and selects `select`.
pub(crate) fn populate_treeview(state: &mut AppState, select: Option<usize>) {
    let tree = state.logic_tree;
    let editor = &state.logic_editor;
    let mut handles: Vec<(usize, HTREEITEM)> = Vec::with_capacity(editor.items().len());
    unsafe {
        let _ = SendMessageW(tree, TVM_DELETEITEM, Some(WPARAM(0)), Some(LPARAM(0)));
        for item in editor.items() {
            let parent = item
                .parent
                .and_then(|pid| handles.iter().find(|(id, _)| *id == pid).map(|(_, h)| *h))
                .unwrap_or(TVI_ROOT);
            let mut text: Vec<u16> = editor
                .label(item.id)
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let insert = TVINSERTSTRUCTW {
                hParent: parent,
                hInsertAfter: TVI_LAST,
                Anonymous: TVINSERTSTRUCTW_0 {
                    item: TVITEMW {
                        mask: TVIF_TEXT | TVIF_PARAM,
                        pszText: PWSTR(text.as_mut_ptr()),
                        lParam: LPARAM(item.id as isize),
                        ..Default::default()
                    },
                },
            };
            let handle = SendMessageW(
                tree,
                TVM_INSERTITEMW,
                Some(WPARAM(0)),
                Some(LPARAM(&insert as *const _ as isize)),
            )
            .0;
            if handle != 0 {
                handles.push((item.id, HTREEITEM(handle)));
            }
        }
        for (_, handle) in &handles {
            let _ = SendMessageW(
                tree,
                TVM_EXPAND,
                Some(WPARAM(TVE_EXPAND.0 as usize)),
                Some(LPARAM(handle.0)),
            );
        }
        if let Some((_, handle)) = select.and_then(|id| handles.iter().find(|(hid, _)| *hid == id))
        {
            let _ = SendMessageW(
                tree,
                TVM_SELECTITEM,
                Some(WPARAM(TVGN_CARET as usize)),
                Some(LPARAM(handle.0)),
            );
        }
    }
    state.logic_tree_items = handles;
}

/// Row height and indent for the current DPI.
pub(crate) fn apply_tree_metrics(state: &AppState) {
    let px = |v: i32| super::scale(v, state.dpi_scale) as usize;
    unsafe {
        let _ = SendMessageW(
            state.logic_tree,
            TVM_SETITEMHEIGHT,
            Some(WPARAM(px(28))),
            Some(LPARAM(0)),
        );
        let _ = SendMessageW(
            state.logic_tree,
            TVM_SETINDENT,
            Some(WPARAM(px(18))),
            Some(LPARAM(0)),
        );
    }
}

impl AppState {
    /// Colors the tree control with the current theme (it ignores WM_CTLCOLOR*).
    pub(crate) fn apply_logic_theme(&self) {
        let palette = self.palette();
        unsafe {
            let _ = SetWindowTheme(
                self.logic_tree,
                if palette.is_light {
                    w!("Explorer")
                } else {
                    w!("DarkMode_Explorer")
                },
                None,
            );
            for (message, color) in [
                (TVM_SETBKCOLOR, palette.card),
                (TVM_SETTEXTCOLOR, palette.text),
                (TVM_SETLINECOLOR, palette.border),
            ] {
                let _ = SendMessageW(
                    self.logic_tree,
                    message,
                    Some(WPARAM(0)),
                    Some(LPARAM(color as isize)),
                );
            }
        }
    }

    /// Fills the property fields for the selected item.
    pub(crate) fn show_logic_props(&self, id: Option<usize>) {
        let info = step_info(&self.logic_editor, id);
        for (index, control) in self.logic_props.iter().enumerate() {
            set_text(
                *control,
                info.fields
                    .get(index)
                    .map_or("", |(_, value)| value.as_str()),
            );
        }
    }

    pub(crate) fn handle_logic_tree_selchanged(&mut self, window: HWND, node_id: usize) {
        if self.logic_selected_node_id == Some(node_id) {
            return;
        }
        self.logic_selected_node_id = Some(node_id);
        self.show_logic_props(Some(node_id));
        self.relayout(window);
    }

    /// After a structural edit: rebuild the tree, keep `select` selected, save.
    fn logic_edited(&mut self, window: HWND, select: Option<usize>, status: &str) {
        self.logic_selected_node_id = select;
        populate_treeview(self, select);
        self.show_logic_props(select);
        self.config.logic = self.logic_editor.to_program();
        self.save_preferences();
        self.set_status(JobKind::Logic, status);
        self.relayout(window);
    }

    pub(crate) fn logic_add(&mut self, window: HWND, step: LogicStep) {
        let node = match step {
            LogicStep::Click => Node::click(1),
            LogicStep::Loop => Node::Repeat {
                times: 3,
                children: Vec::new(),
            },
            LogicStep::If => Node::IfElse {
                condition: Condition::default(),
                then_branch: Vec::new(),
                else_branch: Vec::new(),
            },
            LogicStep::Wait => Node::Wait { ms: 1000 },
        };
        let status = format!("Added {}.", node.label());
        let new_id = self.logic_editor.insert(self.logic_selected_node_id, node);
        self.logic_edited(window, Some(new_id), &status);
    }

    pub(crate) fn logic_delete(&mut self, window: HWND) {
        match self
            .logic_selected_node_id
            .map(|id| self.logic_editor.delete(id))
        {
            Some(Ok(())) => self.logic_edited(window, None, "Deleted the step and its contents."),
            Some(Err(reason)) => self.set_status(JobKind::Logic, reason),
            None => self.set_status(JobKind::Logic, "Select a step first."),
        }
        Self::invalidate(window);
    }

    pub(crate) fn logic_move(&mut self, window: HWND, up: bool) {
        if let Some(selected) = self.logic_selected_node_id
            && self.logic_editor.move_item(selected, up)
        {
            self.logic_edited(
                window,
                Some(selected),
                if up { "Moved up." } else { "Moved down." },
            );
        }
    }

    /// Applies the property fields to the selected step (when a field loses focus).
    /// Only the labels in the tree change, so the tree is not rebuilt.
    pub(crate) fn commit_logic_props(&mut self, window: HWND) {
        let Some(selected) = self.logic_selected_node_id else {
            return;
        };
        let values = self.logic_props.map(get_text);
        let Some(node) = self.logic_editor.node_mut(selected) else {
            return;
        };
        let before = node.clone();
        fn set<T: std::str::FromStr>(target: &mut T, text: &str) {
            if let Ok(value) = text.parse() {
                *target = value;
            }
        }
        match node {
            Node::Sequence { name, .. } => {
                if !values[0].is_empty() {
                    values[0].clone_into(name);
                }
            }
            Node::Repeat { times, .. } => set(times, &values[0]),
            Node::IfElse {
                condition: Condition::ImageVisible { slot, confidence },
                ..
            } => {
                set(slot, &values[0]);
                set(confidence, &values[1]);
            }
            Node::ClickImage {
                slot,
                confidence,
                delay_ms,
                timeout_ms,
            } => {
                set(slot, &values[0]);
                set(confidence, &values[1]);
                set(delay_ms, &values[2]);
                set(timeout_ms, &values[3]);
            }
            Node::Wait { ms } => set(ms, &values[0]),
        }
        node.normalize();
        let changed = *node != before;
        // Show the normalized values (e.g. a clamped confidence).
        self.show_logic_props(Some(selected));
        if !changed {
            return;
        }
        self.refresh_tree_labels();
        self.config.logic = self.logic_editor.to_program();
        self.save_preferences();
        self.set_status(JobKind::Logic, "Saved.");
        Self::invalidate(window);
    }

    fn refresh_tree_labels(&self) {
        for (id, handle) in &self.logic_tree_items {
            let mut text: Vec<u16> = self
                .logic_editor
                .label(*id)
                .encode_utf16()
                .chain(Some(0))
                .collect();
            let item = TVITEMW {
                mask: TVIF_TEXT,
                hItem: *handle,
                pszText: PWSTR(text.as_mut_ptr()),
                ..Default::default()
            };
            unsafe {
                let _ = SendMessageW(
                    self.logic_tree,
                    TVM_SETITEMW,
                    Some(WPARAM(0)),
                    Some(LPARAM(&item as *const _ as isize)),
                );
            }
        }
    }

    /// Validates the program, loads the images it uses and starts it.
    pub(crate) fn start_logic(&mut self, window: HWND) {
        if self.logic_running() {
            return;
        }
        let program = self.logic_editor.to_program();
        let paths = &self.config.image.image_paths;
        let has_image = |slot: usize| paths.get(slot - 1).is_some_and(Option::is_some);
        if let Err(problem) = program.validate(has_image) {
            self.show_message(&problem, MB_ICONWARNING);
            return;
        }
        let mut templates: Vec<Option<crate::matching::PreparedTemplate>> =
            std::iter::repeat_with(|| None)
                .take(crate::config::MAX_IMAGE_COUNT)
                .collect();
        for slot in program.slots_used() {
            let path = paths[slot - 1].clone().expect("validated");
            match self.load_template(&path) {
                Ok(template) => templates[slot - 1] = Some(template),
                Err(error) => {
                    self.show_message(&format!("Slot {slot}: {error}"), MB_ICONERROR);
                    return;
                }
            }
        }
        let job = LogicJob::new(
            program,
            templates,
            crate::input::ClickButton::Left,
            self.config.image.match_threads,
        );
        if self.begin_run(window, Box::new(job), None) {
            self.set_status(JobKind::Logic, "Running…");
            Self::invalidate(window);
        }
    }

    pub(crate) fn logic_ready_text(&self) -> String {
        format!(
            "Press {} to run the program.",
            vk_to_string(self.config.general.start_hotkey)
        )
    }

    /// Serializes the current program.
    pub(crate) fn logic_json(&self) -> String {
        self.logic_editor.to_program().to_json()
    }

    /// Writes an already serialized program to `path` (chosen by the caller's dialog).
    pub(crate) fn export_logic_to(&mut self, window: HWND, path: &std::path::Path, json: &str) {
        if let Err(e) = fs::write(path, json) {
            self.show_message(&format!("Could not save the program: {e}"), MB_ICONERROR);
        } else {
            self.set_status(
                JobKind::Logic,
                format!(
                    "Exported to {}.",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ),
            );
            Self::invalidate(window);
        }
    }

    /// Loads a program from `path` (chosen by the caller's dialog).
    pub(crate) fn import_logic_from(&mut self, window: HWND, path: &std::path::Path) {
        let program = match fs::read_to_string(path)
            .map_err(|e| format!("Could not read file: {e}"))
            .and_then(|json| Program::from_json(&json))
        {
            Ok(program) => program,
            Err(error) => {
                self.show_message(&error, MB_ICONERROR);
                return;
            }
        };
        self.logic_editor = Editor::from_program(&program);
        self.logic_edited(window, None, &format!("Loaded '{}'.", program.name));
    }
}
