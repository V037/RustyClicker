//! The Logic Builder panel: edits a [`crate::logic::Program`] in a tree control and runs
//! it. The program model, editing rules and execution live in `crate::logic`; this file
//! is only the Win32 view.

use super::{
    BUTTON_STYLE,
    controls::create_control,
    layout::{move_control, scale},
    preferences::vk_to_string,
    state::{AppState, set_text},
};
use crate::engine::JobKind;
use crate::logic::{Branch, Condition, Editor, Item, LogicJob, Node, Program};
use std::fs;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::{
            Controls::{
                HTREEITEM, TVE_EXPAND, TVGN_CARET, TVI_LAST, TVI_ROOT, TVIF_PARAM, TVIF_TEXT,
                TVINSERTSTRUCTW, TVINSERTSTRUCTW_0, TVITEMW, TVM_DELETEITEM, TVM_EXPAND,
                TVM_INSERTITEMW, TVM_SELECTITEM, TVM_SETBKCOLOR, TVM_SETLINECOLOR,
                TVM_SETTEXTCOLOR, TVS_HASBUTTONS, TVS_HASLINES, TVS_LINESATROOT, TVS_SHOWSELALWAYS,
            },
            WindowsAndMessaging::{
                ES_AUTOHSCROLL, GetWindowTextW, MB_ICONERROR, MB_ICONWARNING, SW_HIDE, SW_SHOW,
                SendMessageW, ShowWindow, WINDOW_STYLE, WS_BORDER, WS_CHILD, WS_VISIBLE,
            },
        },
    },
    core::{PWSTR, w},
};

pub(crate) const ID_LOGIC_BUTTON: usize = 15;
pub(crate) const ID_LOGIC_TREE_VIEW: usize = 400;
pub(crate) const ID_LOGIC_ADD_CLICK_BTN: usize = 401;
pub(crate) const ID_LOGIC_ADD_REPEAT_BTN: usize = 402;
pub(crate) const ID_LOGIC_ADD_IFELSE_BTN: usize = 403;
pub(crate) const ID_LOGIC_DELETE_BTN: usize = 404;
pub(crate) const ID_LOGIC_PROP1_EDIT: usize = 405;
pub(crate) const ID_LOGIC_PROP2_EDIT: usize = 406;
pub(crate) const ID_LOGIC_PROP3_EDIT: usize = 407;
pub(crate) const ID_LOGIC_APPLY_BTN: usize = 408;
pub(crate) const ID_LOGIC_SAVE_BTN: usize = 409;
pub(crate) const ID_LOGIC_LOAD_BTN: usize = 410;
pub(crate) const ID_LOGIC_TREE_TITLE: usize = 412;
pub(crate) const ID_LOGIC_PROPS_TITLE: usize = 413;
pub(crate) const ID_LOGIC_STATUS: usize = 414;
pub(crate) const ID_LOGIC_NODE_TYPE_LBL: usize = 415;
pub(crate) const ID_LOGIC_PROP1_LBL: usize = 416;
pub(crate) const ID_LOGIC_PROP2_LBL: usize = 417;
pub(crate) const ID_LOGIC_PROP3_LBL: usize = 418;
pub(crate) const ID_LOGIC_ADD_WAIT_BTN: usize = 419;
pub(crate) const ID_LOGIC_MOVE_UP_BTN: usize = 420;
pub(crate) const ID_LOGIC_MOVE_DOWN_BTN: usize = 421;
pub(crate) const ID_LOGIC_RUN_BTN: usize = 422;
pub(crate) const ID_LOGIC_PROP4_EDIT: usize = 423;
pub(crate) const ID_LOGIC_PROP4_LBL: usize = 424;

/// Every command id this panel handles in [`AppState::handle_logic_command`]
/// (Save/Load open dialogs and are handled by the window procedure).
pub(crate) fn is_logic_command(id: usize) -> bool {
    matches!(
        id,
        ID_LOGIC_ADD_CLICK_BTN
            | ID_LOGIC_ADD_REPEAT_BTN
            | ID_LOGIC_ADD_IFELSE_BTN
            | ID_LOGIC_ADD_WAIT_BTN
            | ID_LOGIC_DELETE_BTN
            | ID_LOGIC_MOVE_UP_BTN
            | ID_LOGIC_MOVE_DOWN_BTN
            | ID_LOGIC_APPLY_BTN
            | ID_LOGIC_RUN_BTN
    )
}

const EDIT_STYLE: u32 = WS_CHILD.0 | WS_VISIBLE.0 | WS_BORDER.0 | ES_AUTOHSCROLL as u32;

pub(crate) unsafe fn create_logic_controls(window: HWND, state: &mut AppState) {
    unsafe {
        let label = |text: &str, id: usize| {
            create_control(
                window,
                w!("STATIC"),
                text,
                WINDOW_STYLE(0),
                0,
                0,
                10,
                10,
                id,
            )
        };
        let button = |text: &str, id: usize| {
            create_control(
                window,
                w!("BUTTON"),
                text,
                WINDOW_STYLE(BUTTON_STYLE),
                0,
                0,
                10,
                10,
                id,
            )
        };
        let edit = |id: usize| {
            create_control(
                window,
                w!("EDIT"),
                "",
                WINDOW_STYLE(EDIT_STYLE),
                0,
                0,
                10,
                10,
                id,
            )
        };

        state.logic_tree_title = label("PROGRAM", ID_LOGIC_TREE_TITLE);
        state.logic_tree_view = create_control(
            window,
            w!("SysTreeView32"),
            "",
            WINDOW_STYLE(
                WS_CHILD.0
                    | WS_VISIBLE.0
                    | WS_BORDER.0
                    | TVS_HASBUTTONS
                    | TVS_HASLINES
                    | TVS_LINESATROOT
                    | TVS_SHOWSELALWAYS,
            ),
            0,
            0,
            10,
            10,
            ID_LOGIC_TREE_VIEW,
        );
        state.logic_add_click_btn = button("+ Click", ID_LOGIC_ADD_CLICK_BTN);
        state.logic_add_repeat_btn = button("+ Loop", ID_LOGIC_ADD_REPEAT_BTN);
        state.logic_add_ifelse_btn = button("+ If", ID_LOGIC_ADD_IFELSE_BTN);
        state.logic_add_wait_btn = button("+ Wait", ID_LOGIC_ADD_WAIT_BTN);
        state.logic_delete_btn = button("Delete", ID_LOGIC_DELETE_BTN);
        state.logic_move_up_btn = button("▲", ID_LOGIC_MOVE_UP_BTN);
        state.logic_move_down_btn = button("▼", ID_LOGIC_MOVE_DOWN_BTN);

        state.logic_props_title = label("PROPERTIES", ID_LOGIC_PROPS_TITLE);
        state.logic_node_type_label = label("Select a step to edit it.", ID_LOGIC_NODE_TYPE_LBL);
        state.logic_prop1_label = label("", ID_LOGIC_PROP1_LBL);
        state.logic_prop1_edit = edit(ID_LOGIC_PROP1_EDIT);
        state.logic_prop2_label = label("", ID_LOGIC_PROP2_LBL);
        state.logic_prop2_edit = edit(ID_LOGIC_PROP2_EDIT);
        state.logic_prop3_label = label("", ID_LOGIC_PROP3_LBL);
        state.logic_prop3_edit = edit(ID_LOGIC_PROP3_EDIT);
        state.logic_prop4_label = label("", ID_LOGIC_PROP4_LBL);
        state.logic_prop4_edit = edit(ID_LOGIC_PROP4_EDIT);
        state.logic_apply_btn = button("Apply", ID_LOGIC_APPLY_BTN);
        state.logic_run_btn = button("▶ Run", ID_LOGIC_RUN_BTN);
        state.logic_save_btn = button("Export", ID_LOGIC_SAVE_BTN);
        state.logic_load_btn = button("Import", ID_LOGIC_LOAD_BTN);
        state.logic_status_label = label("", ID_LOGIC_STATUS);

        state.logic_controls = vec![
            state.logic_tree_title,
            state.logic_tree_view,
            state.logic_add_click_btn,
            state.logic_add_repeat_btn,
            state.logic_add_ifelse_btn,
            state.logic_add_wait_btn,
            state.logic_delete_btn,
            state.logic_move_up_btn,
            state.logic_move_down_btn,
            state.logic_props_title,
            state.logic_node_type_label,
            state.logic_prop1_label,
            state.logic_prop1_edit,
            state.logic_prop2_label,
            state.logic_prop2_edit,
            state.logic_prop3_label,
            state.logic_prop3_edit,
            state.logic_prop4_label,
            state.logic_prop4_edit,
            state.logic_apply_btn,
            state.logic_run_btn,
            state.logic_save_btn,
            state.logic_load_btn,
            state.logic_status_label,
        ];
        for control in &state.logic_controls {
            let _ = ShowWindow(*control, SW_HIDE);
        }
        state.show_logic_props(None);
        state.apply_logic_theme();
        populate_treeview(state.logic_tree_view, &state.logic_editor, None);
    }
}

/// Rebuilds the tree control from the editor, expands everything and selects `select`.
pub(crate) fn populate_treeview(tree: HWND, editor: &Editor, select: Option<usize>) {
    unsafe {
        let _ = SendMessageW(tree, TVM_DELETEITEM, Some(WPARAM(0)), Some(LPARAM(0)));
        let mut handles: Vec<(usize, HTREEITEM)> = Vec::with_capacity(editor.items().len());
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
}

pub(crate) fn layout_logic_controls(
    width: i32,
    height: i32,
    margin: i32,
    s: f32,
    state: &AppState,
) {
    let top_y = scale(55, s);
    let gap = scale(10, s);
    let small_gap = scale(6, s);
    let row_h = scale(28, s);
    let content_width = (width - margin * 2).max(1);
    let left_width = (content_width - gap) / 2;
    let right_x = margin + left_width + gap;
    let right_width = content_width - left_width - gap;

    let tree_height = (height - top_y - scale(124, s)).max(scale(140, s));
    let row1_y = top_y + scale(24, s) + tree_height + scale(8, s);
    let row2_y = row1_y + row_h + small_gap;

    move_control(
        state.logic_tree_title,
        margin,
        top_y,
        left_width,
        scale(20, s),
    );
    move_control(
        state.logic_tree_view,
        margin,
        top_y + scale(24, s),
        left_width,
        tree_height,
    );

    // Row 1: + Click | + Repeat | + If      Row 2: + Wait | Delete | ▲ | ▼
    let third = (left_width - small_gap * 2) / 3;
    let x = |i: i32| margin + (third + small_gap) * i;
    move_control(state.logic_add_click_btn, x(0), row1_y, third, row_h);
    move_control(state.logic_add_repeat_btn, x(1), row1_y, third, row_h);
    move_control(
        state.logic_add_ifelse_btn,
        x(2),
        row1_y,
        left_width - (third + small_gap) * 2,
        row_h,
    );
    move_control(state.logic_add_wait_btn, x(0), row2_y, third, row_h);
    move_control(state.logic_delete_btn, x(1), row2_y, third, row_h);
    let arrows_w = left_width - (third + small_gap) * 2;
    let arrow_w = (arrows_w - small_gap) / 2;
    move_control(state.logic_move_up_btn, x(2), row2_y, arrow_w, row_h);
    move_control(
        state.logic_move_down_btn,
        x(2) + arrow_w + small_gap,
        row2_y,
        arrows_w - arrow_w - small_gap,
        row_h,
    );

    move_control(
        state.logic_props_title,
        right_x,
        top_y,
        right_width,
        scale(20, s),
    );
    move_control(
        state.logic_node_type_label,
        right_x,
        top_y + scale(24, s),
        right_width,
        scale(20, s),
    );
    let mut py = top_y + scale(48, s);
    for (label, edit) in [
        (state.logic_prop1_label, state.logic_prop1_edit),
        (state.logic_prop2_label, state.logic_prop2_edit),
        (state.logic_prop3_label, state.logic_prop3_edit),
        (state.logic_prop4_label, state.logic_prop4_edit),
    ] {
        move_control(label, right_x, py, right_width, scale(18, s));
        move_control(edit, right_x, py + scale(19, s), right_width, scale(24, s));
        py += scale(48, s);
    }

    // Right rows: Export | Import, then Apply | Run.
    let half = (right_width - small_gap) / 2;
    let rest = right_width - half - small_gap;
    move_control(state.logic_save_btn, right_x, row1_y, half, row_h);
    move_control(
        state.logic_load_btn,
        right_x + half + small_gap,
        row1_y,
        rest,
        row_h,
    );
    move_control(state.logic_apply_btn, right_x, row2_y, half, row_h);
    move_control(
        state.logic_run_btn,
        right_x + half + small_gap,
        row2_y,
        rest,
        row_h,
    );

    move_control(
        state.logic_status_label,
        margin,
        height - scale(28, s),
        content_width,
        scale(20, s),
    );
}

fn read_edit_text(edit: HWND) -> String {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetWindowTextW(edit, &mut buffer) };
    String::from_utf16_lossy(&buffer[..usize::try_from(len).unwrap_or(0)])
        .trim()
        .to_owned()
}

impl AppState {
    /// Colors the tree control with the current theme (it ignores WM_CTLCOLOR*).
    pub(crate) fn apply_logic_theme(&self) {
        let theme = self.config.general.theme;
        let (_, text) = theme.colors();
        unsafe {
            for (message, color) in [
                (TVM_SETBKCOLOR, theme.surface_color()),
                (TVM_SETTEXTCOLOR, text.0),
                (TVM_SETLINECOLOR, theme.accent()),
            ] {
                let _ = SendMessageW(
                    self.logic_tree_view,
                    message,
                    Some(WPARAM(0)),
                    Some(LPARAM(color as isize)),
                );
            }
        }
    }

    pub(crate) fn logic_running(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(|run| run.handle.kind() == JobKind::Logic && run.handle.is_running())
    }

    /// Shows the property fields for the selected item (`None` = nothing selected).
    pub(crate) fn show_logic_props(&self, id: Option<usize>) {
        let fields = [
            (self.logic_prop1_label, self.logic_prop1_edit),
            (self.logic_prop2_label, self.logic_prop2_edit),
            (self.logic_prop3_label, self.logic_prop3_edit),
            (self.logic_prop4_label, self.logic_prop4_edit),
        ];
        let item = id
            .and_then(|id| self.logic_editor.get(id))
            .map(|item| &item.item);
        let (title, props): (&str, Vec<(&str, String)>) = match item {
            None => ("Select a step to edit it.", vec![]),
            Some(Item::Branch(Branch::Then)) => ("Then: runs when the If holds", vec![]),
            Some(Item::Branch(Branch::Else)) => ("Else: runs otherwise", vec![]),
            Some(Item::Node(node)) => match node {
                Node::Sequence { name, .. } => {
                    ("Sequence: steps in order", vec![("Name:", name.clone())])
                }
                Node::Repeat { times, .. } => (
                    "Loop: repeats its steps",
                    vec![("Times (0 = until stopped):", times.to_string())],
                ),
                Node::IfElse {
                    condition: Condition::ImageVisible { slot, confidence },
                    ..
                } => (
                    "If: image slot is visible",
                    vec![
                        ("Image slot (1-99):", slot.to_string()),
                        ("Confidence (0.1-1.0):", format!("{confidence:.2}")),
                    ],
                ),
                Node::ClickImage {
                    slot,
                    confidence,
                    delay_ms,
                    timeout_ms,
                } => (
                    "Click Image: wait for it, click",
                    vec![
                        ("Image slot (1-99):", slot.to_string()),
                        ("Confidence (0.1-1.0):", format!("{confidence:.2}")),
                        ("Pause after click (ms):", delay_ms.to_string()),
                        ("Give up after (ms, 0 = never):", timeout_ms.to_string()),
                    ],
                ),
                Node::Wait { ms } => ("Wait: pause", vec![("Duration (ms):", ms.to_string())]),
            },
        };
        set_text(self.logic_node_type_label, title);
        let visible = self.active_panel == super::state::ActivePanel::Logic;
        for (index, (label, edit)) in fields.into_iter().enumerate() {
            let shown = props.get(index);
            if let Some((text, value)) = shown {
                set_text(label, text);
                set_text(edit, value);
            }
            let show = if shown.is_some() && visible {
                SW_SHOW
            } else {
                SW_HIDE
            };
            unsafe {
                let _ = ShowWindow(label, show);
                let _ = ShowWindow(edit, show);
            }
        }
        let has_props = !props.is_empty() && visible;
        unsafe {
            let _ = ShowWindow(
                self.logic_apply_btn,
                if has_props { SW_SHOW } else { SW_HIDE },
            );
        }
    }

    pub(crate) fn handle_logic_tree_selchanged(&mut self, node_id: usize) {
        self.logic_selected_node_id = Some(node_id);
        self.show_logic_props(Some(node_id));
    }

    /// After any edit: refresh the tree, keep `select` selected, save the program.
    fn logic_edited(&mut self, select: Option<usize>, status: &str) {
        self.logic_selected_node_id = select;
        populate_treeview(self.logic_tree_view, &self.logic_editor, select);
        self.show_logic_props(select);
        self.config.logic = self.logic_editor.to_program();
        self.save_preferences();
        set_text(self.logic_status_label, status);
    }

    pub(crate) fn handle_logic_command(&mut self, window: HWND, id: usize) {
        let selected = self.logic_selected_node_id;
        let added = match id {
            ID_LOGIC_ADD_CLICK_BTN => Some(Node::click(1)),
            ID_LOGIC_ADD_REPEAT_BTN => Some(Node::Repeat {
                times: 3,
                children: Vec::new(),
            }),
            ID_LOGIC_ADD_IFELSE_BTN => Some(Node::IfElse {
                condition: Condition::default(),
                then_branch: Vec::new(),
                else_branch: Vec::new(),
            }),
            ID_LOGIC_ADD_WAIT_BTN => Some(Node::Wait { ms: 1000 }),
            _ => None,
        };
        if let Some(node) = added {
            let status = format!("Added {}.", node.label());
            let new_id = self.logic_editor.insert(selected, node);
            self.logic_edited(Some(new_id), &status);
            return;
        }
        match id {
            ID_LOGIC_DELETE_BTN => match selected.map(|id| self.logic_editor.delete(id)) {
                Some(Ok(())) => self.logic_edited(None, "Deleted the step and everything in it."),
                Some(Err(reason)) => set_text(self.logic_status_label, reason),
                None => set_text(self.logic_status_label, "Select a step first."),
            },
            ID_LOGIC_MOVE_UP_BTN | ID_LOGIC_MOVE_DOWN_BTN => {
                let up = id == ID_LOGIC_MOVE_UP_BTN;
                if let Some(selected) = selected
                    && self.logic_editor.move_item(selected, up)
                {
                    self.logic_edited(Some(selected), if up { "Moved up." } else { "Moved down." });
                }
            }
            ID_LOGIC_APPLY_BTN => self.apply_node_property_edits(),
            ID_LOGIC_RUN_BTN => {
                if self.logic_running() {
                    self.stop(window);
                } else {
                    self.start_logic(window);
                }
            }
            _ => {}
        }
    }

    fn apply_node_property_edits(&mut self) {
        let Some(selected) = self.logic_selected_node_id else {
            set_text(self.logic_status_label, "Select a step first.");
            return;
        };
        let values = [
            read_edit_text(self.logic_prop1_edit),
            read_edit_text(self.logic_prop2_edit),
            read_edit_text(self.logic_prop3_edit),
            read_edit_text(self.logic_prop4_edit),
        ];
        let Some(node) = self.logic_editor.node_mut(selected) else {
            return;
        };
        fn set<T: std::str::FromStr>(target: &mut T, text: &str) {
            if let Ok(value) = text.parse() {
                *target = value;
            }
        }
        match node {
            Node::Sequence { name, .. } => values[0].clone_into(name),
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
        self.logic_edited(Some(selected), "Applied.");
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
            set_text(self.logic_run_btn, "■ Stop");
            set_text(self.logic_status_label, "Running...");
            self.update_menu_summary();
        }
    }

    /// Resets the panel after a run ends (the outcome text is set by the caller).
    pub(crate) fn logic_run_ended(&self) {
        set_text(self.logic_run_btn, "▶ Run");
    }

    pub(crate) fn logic_ready_text(&self) -> String {
        format!(
            "Ready | Press {} or Run to start.",
            vk_to_string(self.config.general.start_hotkey)
        )
    }

    /// Serializes the current program.
    pub(crate) fn logic_json(&self) -> Option<String> {
        Some(self.logic_editor.to_program().to_json())
    }

    /// Writes an already serialized program to `path` (chosen by the caller's dialog).
    pub(crate) fn export_logic_to(&mut self, path: &std::path::Path, json: &str) {
        if let Err(e) = fs::write(path, json) {
            self.show_message(&format!("Could not save the program: {e}"), MB_ICONERROR);
        } else {
            set_text(
                self.logic_status_label,
                &format!(
                    "Exported to {}",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ),
            );
        }
    }

    /// Loads a program from `path` (chosen by the caller's dialog).
    pub(crate) fn import_logic_from(&mut self, path: &std::path::Path) {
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
        self.logic_edited(None, &format!("Loaded '{}'.", program.name));
    }
}
