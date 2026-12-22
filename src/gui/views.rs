//! The screens. Each view runs twice per change: once without a canvas to place the
//! native controls (`layout`), once with one to draw (`paint`). See `ui`.

use super::{
    logic_gui::step_info,
    paint::{Align, Canvas, Font, Rect, icon},
    preferences::{ClassicalLocationMode, ClassicalRepeatMode, vk_to_string},
    state::{ActivePanel, AppState, RunStats},
    theme::{THEMES, mix},
    ui::{Action, ButtonStyle, LogicStep, Ui},
};
use crate::engine::JobKind;
use crate::input::{ClickButton, ClickType};
use crate::matching::MATCH_THREAD_OPTIONS;
use std::time::Duration;
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{BeginPaint, EndPaint, HDC, PAINTSTRUCT},
    UI::{
        Input::KeyboardAndMouse::GetFocus,
        WindowsAndMessaging::{
            GetClientRect, SW_HIDE, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowPos,
            ShowWindow,
        },
    },
};

const RAIL_W: i32 = 76;
const HEADER_H: i32 = 68;
const PAD: i32 = 20;
const GAP: i32 = 12;
const CARD_PAD: i32 = 14;
const CONTROL_H: i32 = 34;
const BOTTOM_H: i32 = 54;
const THUMB_BOX: i32 = 64;
const TILE_H: i32 = 104;

fn client_rect(window: HWND) -> Rect {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(window, &mut r);
    }
    Rect::new(0, 0, r.right, r.bottom)
}

/// Places, shows and hides the native controls for the current panel.
pub(crate) fn layout(window: HWND, state: &mut AppState) {
    let client = client_rect(window);
    let (hits, placements, max_scroll) = {
        let mut ui = Ui::new(
            None,
            state.palette(),
            state.dpi_scale,
            state.mouse,
            state.pressed,
            HWND::default(),
        );
        view(&mut ui, state, client);
        (ui.hits, ui.placements, ui.max_scroll)
    };
    state.hits = hits;
    state.slot_rows_hidden = max_scroll;
    state.slot_scroll = state.slot_scroll.clamp(0, max_scroll);
    for control in &state.native_controls {
        let placed = placements.iter().find(|p| p.control == *control);
        unsafe {
            match placed {
                Some(p) => {
                    let _ = SetWindowPos(
                        *control,
                        None,
                        p.rect.x,
                        p.rect.y,
                        p.rect.w.max(1),
                        p.rect.h.max(1),
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
                None => {
                    let _ = ShowWindow(*control, SW_HIDE);
                }
            }
        }
    }
}

/// WM_PAINT: draws the whole window into a back buffer.
pub(crate) fn paint(window: HWND, state: &mut AppState) {
    let mut ps = PAINTSTRUCT::default();
    let dc = unsafe { BeginPaint(window, &mut ps) };
    paint_into(window, state, dc);
    unsafe {
        let _ = EndPaint(window, &ps);
    }
}

/// Draws the whole window into `dc` (WM_PAINT, or WM_PRINTCLIENT for window capture).
pub(crate) fn paint_into(window: HWND, state: &mut AppState, dc: HDC) {
    let client = client_rect(window);
    let thumb_box = super::scale(THUMB_BOX, state.dpi_scale);
    if state.active_panel == ActivePanel::Clicker {
        let paths: Vec<_> = state.config.image.image_paths[..state.config.image.slot_count]
            .iter()
            .flatten()
            .cloned()
            .collect();
        for path in paths {
            let _ = state.thumbnail(&path, thumb_box);
        }
    }
    let canvas = Canvas::new(dc, client.w, client.h, &state.fonts, state.dpi_scale);
    let focused = unsafe { GetFocus() };
    let hits = {
        let mut ui = Ui::new(
            Some(&canvas),
            state.palette(),
            state.dpi_scale,
            state.mouse,
            state.pressed,
            focused,
        );
        view(&mut ui, state, client);
        ui.hits
    };
    canvas.present();
    state.hits = hits;
}

fn view(ui: &mut Ui, s: &AppState, client: Rect) {
    let p = ui.p;
    ui.fill(client, p.bg);
    sidebar(ui, s, client);
    let x0 = ui.px(RAIL_W) + ui.px(PAD);
    let header = Rect::new(x0, 0, client.w - x0, ui.px(HEADER_H));
    header_bar(ui, s, header, client);
    let mut content = Rect::new(
        x0,
        ui.px(HEADER_H),
        client.w - x0 - ui.px(PAD),
        client.h - ui.px(HEADER_H) - ui.px(PAD),
    );
    if let Some(notice) = s.input_error
        && s.active_panel != ActivePanel::Settings
    {
        let tight = s.active_panel == ActivePanel::Classical && content.h < ui.px(464);
        content = input_error_banner(ui, s, content, notice.os_error, tight);
    }
    match s.active_panel {
        ActivePanel::Classical => classic_panel(ui, s, content),
        ActivePanel::Clicker => images_panel(ui, s, content),
        ActivePanel::Logic => logic_panel(ui, s, content),
        ActivePanel::Settings => settings_panel(ui, s, content),
    }
}

/// Inline banner shown when Windows rejects `SendInput` mouse events. Explains why
/// administrator rights are needed and offers a one-click UAC relaunch button when
/// the app is not already elevated.
fn input_error_banner(
    ui: &mut Ui,
    s: &AppState,
    content: Rect,
    os_error: Option<u32>,
    tight: bool,
) -> Rect {
    let p = ui.p;
    let banner_h = ui.px(if tight { 68 } else { 78 });
    let gap = ui.px(if tight { 8 } else { GAP });
    let (banner, rest) = content.take_top(banner_h, gap);

    let tint = if s.is_elevated { p.danger } else { p.warning };
    if let Some(c) = ui.painting() {
        c.round_rect(
            banner,
            ui.px(10),
            Some(mix(p.card, tint, if p.is_light { 10 } else { 14 })),
            Some(mix(p.border, tint, 45)),
        );
    }
    let inner = banner.inset(ui.px(12), ui.px(if tight { 8 } else { 10 }));
    let (icon_box, body) = inner.take_left(ui.px(24), ui.px(10));
    if let Some(c) = ui.painting() {
        c.icon(
            Rect::new(icon_box.x, icon_box.y, icon_box.w, ui.px(22)),
            if s.is_elevated {
                icon::WARNING
            } else {
                icon::SHIELD
            },
            true,
            tint,
        );
    }

    let (dismiss_rect, body) = body.take_right(ui.px(26), ui.px(8));
    ui.icon_button(
        Rect::new(dismiss_rect.x, dismiss_rect.y, ui.px(24), ui.px(24)),
        icon::CLOSE,
        Action::DismissInputError,
        false,
        false,
    );

    let text_area = if !s.is_elevated {
        let (btn_area, left) = body.take_right(ui.px(158), ui.px(12));
        let btn_h = ui.px(32);
        let btn_rect = Rect::new(
            btn_area.x,
            btn_area.y + (btn_area.h - btn_h) / 2,
            btn_area.w,
            btn_h,
        );
        ui.button(
            btn_rect,
            "Restart as admin",
            Some(icon::SHIELD),
            None,
            ButtonStyle::Primary,
            Action::RelaunchAdmin,
        );
        left
    } else {
        body
    };

    let code_suffix = match os_error {
        Some(5) => " (error 5: access denied)".to_owned(),
        Some(code) => format!(" (error {code})"),
        None => String::new(),
    };
    let (heading, message) = if s.is_elevated {
        (
            format!("Windows blocked the click{code_suffix}"),
            "RustyClicker is already running as Administrator, so missing admin rights isn't the cause. Check that no UAC prompt or lock screen is active, and verify anti-cheat or security software isn't blocking simulated clicks.",
        )
    } else {
        (
            format!("Admin rights needed to click this window{code_suffix}"),
            "Windows security (UIPI) blocks simulated clicks from a standard app into apps or games running as Administrator. Restarting RustyClicker as admin lets Windows accept the clicks.",
        )
    };
    let (title_rect, msg_rect) = text_area.take_top(ui.px(18), ui.px(2));
    ui.text(title_rect, &heading, Font::BodyStrong, p.text, Align::Left);
    ui.paragraph(msg_rect, message, Font::Small, p.text_secondary);
    rest
}

// --------------------------------------------------------------------- frame

fn sidebar(ui: &mut Ui, s: &AppState, client: Rect) {
    let p = ui.p;
    let rail = Rect::new(0, 0, ui.px(RAIL_W), client.h);
    ui.fill(rail, p.rail);
    ui.fill(Rect::new(rail.right() - 1, 0, 1, client.h), p.border);

    if let Some(c) = ui.painting() {
        let size = ui.px(30);
        c.draw_icon(
            s.brand_icon,
            Rect::new((rail.w - size) / 2, ui.px(18), size, size),
        );
    }

    let item_w = rail.w - ui.px(16);
    let item_h = ui.px(56);
    let items = [
        (ActivePanel::Classical, icon::MOUSE, "Clicker"),
        (ActivePanel::Clicker, icon::PHOTO, "Images"),
        (ActivePanel::Logic, icon::FLOW, "Logic"),
    ];
    let mut y = ui.px(68);
    for (panel, glyph, label) in items {
        nav_item(
            ui,
            s,
            Rect::new(ui.px(8), y, item_w, item_h),
            panel,
            glyph,
            label,
        );
        y += item_h + ui.px(6);
    }
    let settings = Rect::new(ui.px(8), client.h - ui.px(14) - item_h, item_w, item_h);
    nav_item(
        ui,
        s,
        settings,
        ActivePanel::Settings,
        icon::SETTINGS,
        "Settings",
    );
}

fn nav_item(ui: &mut Ui, s: &AppState, rect: Rect, panel: ActivePanel, glyph: char, label: &str) {
    let action = Action::Nav(panel);
    ui.hit(rect, action);
    let Some(c) = ui.painting() else {
        return;
    };
    let p = ui.p;
    let active = s.active_panel == panel;
    let hovered = ui.hovered(rect);
    if active {
        c.round_rect(rect, ui.px(10), Some(p.accent_soft), None);
        let bar_h = ui.px(22);
        c.round_rect(
            Rect::new(0, rect.y + (rect.h - bar_h) / 2, ui.px(3), bar_h),
            ui.px(2),
            Some(p.accent),
            None,
        );
    } else if hovered {
        c.round_rect(rect, ui.px(10), Some(mix(p.rail, p.text, 7)), None);
    }
    let color = if active {
        p.accent
    } else if hovered {
        p.text
    } else {
        p.muted
    };
    let icon_rect = Rect::new(rect.x, rect.y + ui.px(7), rect.w, ui.px(26));
    c.icon(icon_rect, glyph, true, color);
    let text_color = if active {
        p.accent
    } else if hovered {
        p.text
    } else {
        p.text_secondary
    };
    c.text(
        Rect::new(rect.x, rect.y + ui.px(33), rect.w, ui.px(17)),
        label,
        if active {
            Font::SmallStrong
        } else {
            Font::Small
        },
        text_color,
        Align::Center,
    );
    // A dot on the item whose job is running.
    if panel.job().is_some_and(|kind| s.is_running(kind)) {
        let dot = ui.px(8);
        c.circle(
            Rect::new(rect.x + rect.w / 2 + ui.px(10), rect.y + ui.px(6), dot, dot),
            p.success,
        );
    }
}

fn header_bar(ui: &mut Ui, s: &AppState, header: Rect, client: Rect) {
    let p = ui.p;
    let start = vk_to_string(s.config.general.start_hotkey);
    let stop = vk_to_string(s.config.general.stop_hotkey);
    let (title, about) = match s.active_panel {
        ActivePanel::Classical => (
            "Auto clicker",
            format!("Clicks at a steady pace. {start} starts, {stop} stops."),
        ),
        ActivePanel::Clicker => (
            "Image clicker",
            format!("Finds your target images on screen and clicks them. {start} starts."),
        ),
        ActivePanel::Logic => ("Logic builder", s.logic_ready_text()),
        ActivePanel::Settings => (
            "Settings",
            "Appearance, hotkeys and window behaviour.".to_owned(),
        ),
    };

    // Window buttons, top right.
    let bw = ui.px(36);
    let bh = ui.px(30);
    let by = ui.px(10);
    let close = Rect::new(client.w - ui.px(10) - bw, by, bw, bh);
    let minimize = Rect::new(close.x - bw - ui.px(2), by, bw, bh);
    let pin = Rect::new(minimize.x - bw - ui.px(2), by, bw, bh);
    ui.icon_button(close, icon::CLOSE, Action::Close, false, true);
    ui.icon_button(minimize, icon::MINIMIZE, Action::Minimize, false, false);
    let pinned = s.config.general.always_on_top;
    ui.icon_button(
        pin,
        if pinned { icon::PINNED } else { icon::PIN },
        Action::TogglePin,
        pinned,
        false,
    );

    let (pill_text, pill_color) = status_pill(s);
    let pill = if pill_text.is_empty() {
        Rect::new(pin.x, 0, 0, 0)
    } else {
        ui.pill(
            pin.x - ui.px(12),
            ui.px(16),
            ui.px(26),
            &pill_text,
            pill_color,
        )
    };

    let text_w = (pill.x - header.x - ui.px(12)).max(0);
    ui.text(
        Rect::new(header.x, ui.px(13), text_w, ui.px(28)),
        title,
        Font::Title,
        p.text,
        Align::Left,
    );
    let status = s
        .active_panel
        .job()
        .map(|kind| s.status(kind))
        .unwrap_or("");
    let (subtitle, color) = if status.is_empty() {
        (about.as_str(), p.muted)
    } else if status.starts_with("Stopped by error:") {
        (status, p.danger)
    } else {
        (status, p.text_secondary)
    };
    ui.text(
        Rect::new(header.x, ui.px(41), text_w, ui.px(18)),
        subtitle,
        Font::Small,
        color,
        Align::Left,
    );
}

fn job_name(kind: JobKind) -> &'static str {
    match kind {
        JobKind::Classic => "Clicker",
        JobKind::Image => "Images",
        JobKind::Logic => "Logic",
    }
}

fn status_pill(s: &AppState) -> (String, u32) {
    let p = s.palette();
    if let Some(kind) = s.running_kind() {
        if s.stop_requested() {
            return ("Stopping".into(), p.warning);
        }
        if s.active_panel.job() == Some(kind) {
            return ("Running".into(), p.accent);
        }
        return (format!("{} running", job_name(kind)), p.accent);
    }
    match s.active_panel {
        ActivePanel::Classical if s.is_picking_location => ("Picking".into(), p.warning),
        ActivePanel::Clicker if s.config.image.loaded_count() == 0 => {
            ("No images".into(), p.warning)
        }
        ActivePanel::Settings => (String::new(), p.muted),
        _ => ("Ready".into(), p.success),
    }
}

// ------------------------------------------------------------- shared parts

fn group_digits(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn format_elapsed(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    }
}

/// Statistics tiles and the start/stop button along the bottom of a job panel.
/// Returns the space above it.
fn bottom_bar(ui: &mut Ui, s: &AppState, content: Rect, kind: JobKind, start_label: &str) -> Rect {
    let (bar, rest) = content.take_bottom(ui.px(BOTTOM_H), ui.px(GAP));
    bottom_bar_in(ui, s, bar, kind, start_label);
    rest
}

fn bottom_bar_in(ui: &mut Ui, s: &AppState, bar: Rect, kind: JobKind, start_label: &str) {
    let (button, tiles) = bar.take_right(ui.px(196).min(bar.w / 3), ui.px(GAP));
    let running = s.is_running(kind);
    if running {
        let hint = vk_to_string(s.config.general.stop_hotkey);
        ui.button(
            button,
            "Stop",
            Some(icon::STOP),
            Some(&hint),
            ButtonStyle::Danger,
            Action::Stop,
        );
    } else {
        let hint = vk_to_string(s.config.general.start_hotkey);
        ui.button(
            button,
            start_label,
            Some(icon::PLAY),
            Some(&hint),
            ButtonStyle::Primary,
            Action::Start,
        );
    }

    let stats: Option<RunStats> = s.stats(kind);
    let clicks = stats
        .as_ref()
        .map_or("0".into(), |st| group_digits(st.clicks));
    let time = stats
        .as_ref()
        .map_or("00:00".into(), |st| format_elapsed(st.elapsed));
    let cols = tiles.columns(3, ui.px(10));
    ui.stat(cols[0], "Clicks", &clicks, "", Font::Stat);
    match kind {
        JobKind::Classic => {
            let cps = stats
                .as_ref()
                .filter(|st| st.running)
                .map_or("—".into(), |st| st.cps.to_string());
            ui.stat(cols[1], "Speed", &cps, "CPS", Font::Stat);
        }
        JobKind::Image => {
            let scan = stats
                .as_ref()
                .filter(|st| st.scan_ms > 0.0)
                .map_or("—".into(), |st| format!("{:.0}", st.scan_ms));
            ui.stat(cols[1], "Last scan", &scan, "ms", Font::Stat);
        }
        JobKind::Logic => {
            let step = stats
                .as_ref()
                .filter(|st| st.running && !st.activity.is_empty())
                .map_or("—".into(), |st| st.activity.clone());
            ui.stat(cols[1], "Step", &step, "", Font::BodyStrong);
        }
    }
    ui.stat(cols[2], "Running time", &time, "", Font::Stat);
}

/// A card with a section heading; returns the area under the heading.
fn card(ui: &mut Ui, rect: Rect, title: &str) -> Rect {
    card_styled(ui, rect, title, CARD_PAD, 16, 8)
}

fn card_styled(
    ui: &mut Ui,
    rect: Rect,
    title: &str,
    pad: i32,
    head_h: i32,
    head_gap: i32,
) -> Rect {
    ui.card(rect);
    let inner = rect.inset(ui.px(pad), ui.px(pad));
    let (head, body) = inner.take_top(ui.px(head_h), ui.px(head_gap));
    ui.section(head, title);
    body
}

// ----------------------------------------------------------------- clicker

fn classic_panel(ui: &mut Ui, s: &AppState, content: Rect) {
    let compact = content.h < ui.px(388);
    let pad = if compact { 10 } else { CARD_PAD };
    let gap = if compact { 8 } else { GAP };
    let ch = ui.px(if compact { 30 } else { CONTROL_H });
    let head_h = if compact { 14 } else { 16 };
    let head_gap = if compact { 4 } else { 8 };
    let card_h = ui.px(pad * 2 + head_h + head_gap) + ch;
    let bottom_h = if compact { 48 } else { BOTTOM_H };

    let (bar, rest) = content.take_bottom(ui.px(bottom_h), ui.px(gap));
    bottom_bar_in(ui, s, bar, JobKind::Classic, "Start clicking");
    let c = &s.config.classic;

    // Interval and random offset.
    let (interval, rest) = rest.take_top(card_h, ui.px(gap));
    ui.card(interval);
    let inner = interval.inset(ui.px(pad), ui.px(pad));
    let (random_area, time_area) =
        inner.take_right((inner.w * 34 / 100).min(ui.px(230)), ui.px(24));
    let (head, row) = time_area.take_top(ui.px(head_h), ui.px(head_gap));
    ui.section(head, "Click interval");
    let fields = Rect::new(row.x, row.y, row.w, ch).columns(4, ui.px(8));
    ui.field(fields[0], s.hours_input, None, Some("h"));
    ui.field(fields[1], s.mins_input, None, Some("min"));
    ui.field(fields[2], s.secs_input, None, Some("s"));
    ui.field(fields[3], s.millis_input, None, Some("ms"));
    // Divider between the two halves.
    ui.fill(
        Rect::new(random_area.x - ui.px(12), inner.y, 1, inner.h),
        ui.p.border,
    );
    let (head, row) = random_area.take_top(ui.px(head_h), ui.px(head_gap));
    ui.section(head, "Random offset");
    let row = Rect::new(row.x, row.y, row.w, ch);
    let (toggle_area, field_area) = row.take_left(ui.px(46), ui.px(10));
    ui.toggle(toggle_area, c.random_offset_enabled, Action::ToggleRandom);
    ui.field(field_area, s.random_input, Some("±"), Some("ms"));

    // Button / type.
    let (row1, rest) = rest.take_top(card_h, ui.px(gap));
    let cols = row1.columns(2, ui.px(gap));
    let body = card_styled(ui, cols[0], "Mouse button", pad, head_h, head_gap);
    let selected = match c.button {
        ClickButton::Left => 0,
        ClickButton::Right => 1,
        ClickButton::Middle => 2,
    };
    ui.segmented(
        Rect::new(body.x, body.y, body.w, ch),
        &["Left", "Right", "Middle"],
        selected,
        |i| {
            Action::ClassicButton(match i {
                1 => ClickButton::Right,
                2 => ClickButton::Middle,
                _ => ClickButton::Left,
            })
        },
    );
    let body = card_styled(ui, cols[1], "Click type", pad, head_h, head_gap);
    ui.segmented(
        Rect::new(body.x, body.y, body.w, ch),
        &["Single", "Double"],
        usize::from(c.click_type == ClickType::Double),
        |i| {
            Action::ClassicType(if i == 1 {
                ClickType::Double
            } else {
                ClickType::Single
            })
        },
    );

    // Repeat / position, each with a detail row.
    let detail_h = ui.px(if compact { 28 } else { 32 });
    let detail_gap = ui.px(if compact { 6 } else { 8 });
    let row2_h = card_h + detail_gap + detail_h;
    let (row2, _) = rest.take_top(row2_h, 0);
    let cols = row2.columns(2, ui.px(gap));
    let stop_key = vk_to_string(s.config.general.stop_hotkey);

    let body = card_styled(ui, cols[0], "Repeat", pad, head_h, head_gap);
    let (seg, detail) =
        Rect::new(body.x, body.y, body.w, ch + detail_gap + detail_h).take_top(ch, detail_gap);
    let counted = c.repeat_mode == ClassicalRepeatMode::Count;
    ui.segmented(
        seg,
        &["Until stopped", "Fixed count"],
        usize::from(counted),
        |i| {
            Action::RepeatMode(if i == 1 {
                ClassicalRepeatMode::Count
            } else {
                ClassicalRepeatMode::UntilStopped
            })
        },
    );
    if counted {
        ui.field(detail, s.repeat_count_input, None, Some("clicks"));
    } else {
        ui.text(
            detail,
            &format!("Clicks until you press {stop_key}."),
            Font::Small,
            ui.p.muted,
            Align::Left,
        );
    }

    let body = card_styled(ui, cols[1], "Position", pad, head_h, head_gap);
    let (seg, detail) =
        Rect::new(body.x, body.y, body.w, ch + detail_gap + detail_h).take_top(ch, detail_gap);
    let fixed = c.location_mode == ClassicalLocationMode::Pick;
    ui.segmented(seg, &["Cursor", "Fixed point"], usize::from(fixed), |i| {
        Action::LocationMode(if i == 1 {
            ClassicalLocationMode::Pick
        } else {
            ClassicalLocationMode::Current
        })
    });
    if fixed {
        let (pick, coords) = detail.take_right(ui.px(76), ui.px(8));
        let xy = coords.columns(2, ui.px(8));
        ui.field(xy[0], s.pick_x_input, Some("X"), None);
        ui.field(xy[1], s.pick_y_input, Some("Y"), None);
        let label = if s.is_picking_location { "…" } else { "Pick" };
        ui.button(
            pick,
            label,
            Some(icon::TARGET),
            None,
            ButtonStyle::Secondary,
            Action::PickLocation,
        );
    } else {
        ui.text(
            detail,
            "Clicks wherever the mouse is.",
            Font::Small,
            ui.p.muted,
            Align::Left,
        );
    }
}

// ------------------------------------------------------------------ images

fn images_panel(ui: &mut Ui, s: &AppState, content: Rect) {
    let rest = bottom_bar(ui, s, content, JobKind::Image, "Start scanning");
    let ch = ui.px(CONTROL_H);
    let card_h = ui.px(CARD_PAD * 2 + 16 + 8 + CONTROL_H);
    let (settings, grid_card) = rest.take_bottom(card_h, ui.px(GAP));

    // Scan settings.
    let cols = settings.columns(2, ui.px(GAP));
    let body = card(ui, cols[0], "Click interval");
    ui.field(
        Rect::new(body.x, body.y, body.w, ch),
        s.image_delay_input,
        None,
        Some("ms between clicks"),
    );
    let body = card(ui, cols[1], "Matching threads");
    let labels: Vec<String> = MATCH_THREAD_OPTIONS.iter().map(|n| n.to_string()).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let selected = MATCH_THREAD_OPTIONS
        .iter()
        .position(|n| *n == s.config.image.match_threads)
        .unwrap_or(0);
    ui.segmented(
        Rect::new(body.x, body.y, body.w, ch),
        &labels,
        selected,
        |i| Action::Threads(MATCH_THREAD_OPTIONS[i]),
    );

    // Slot grid.
    ui.card(grid_card);
    let inner = grid_card.inset(ui.px(CARD_PAD), ui.px(CARD_PAD));
    let (head, grid) = inner.take_top(ui.px(16), ui.px(10));
    ui.section(head, "Target images");
    let count = s.config.image.slot_count;
    let ready = s.config.image.loaded_count();
    ui.text(
        head,
        &format!("{ready} of {count} slots ready"),
        Font::Small,
        ui.p.muted,
        Align::Right,
    );

    let gap = ui.px(10);
    let min_tile_w = ui.px(108);
    let tile_h = ui.px(TILE_H);
    let cols_n = ((grid.w + gap) / (min_tile_w + gap)).max(1);
    let tile_w = (grid.w - gap * (cols_n - 1)) / cols_n;
    let tiles = count + usize::from(count < super::MAX_IMAGE_COUNT);
    let rows = (tiles as i32 + cols_n - 1) / cols_n;
    let visible_rows = ((grid.h + gap) / (tile_h + gap)).max(1);
    let max_scroll = (rows - visible_rows).max(0);
    ui.max_scroll = max_scroll;
    let scroll = s.slot_scroll.clamp(0, max_scroll);

    let thumb_box = ui.px(THUMB_BOX);
    for index in 0..tiles {
        let row = index as i32 / cols_n - scroll;
        if row < 0 || row >= visible_rows {
            continue;
        }
        let col = index as i32 % cols_n;
        let tile = Rect::new(
            grid.x + col * (tile_w + gap),
            grid.y + row * (tile_h + gap),
            tile_w,
            tile_h,
        );
        if index == count {
            add_tile(ui, tile);
        } else {
            slot_tile(ui, s, tile, index, thumb_box);
        }
    }
    if max_scroll > 0 {
        // A slim scroll indicator at the right edge of the grid.
        let track = Rect::new(grid_card.right() - ui.px(7), grid.y, ui.px(3), grid.h);
        ui.fill(track, ui.p.border);
        let thumb_h = (grid.h * visible_rows / rows).max(ui.px(20));
        let thumb_y = grid.y + (grid.h - thumb_h) * scroll / max_scroll;
        if let Some(c) = ui.painting() {
            c.round_rect(
                Rect::new(track.x, thumb_y, track.w, thumb_h),
                ui.px(2),
                Some(ui.p.muted),
                None,
            );
        }
    }
}

fn add_tile(ui: &mut Ui, tile: Rect) {
    ui.hit(tile, Action::AddSlot);
    let Some(c) = ui.painting() else {
        return;
    };
    let p = ui.p;
    let hovered = ui.hovered(tile);
    c.round_rect(
        tile,
        ui.px(9),
        Some(if hovered { p.hover } else { p.card }),
        Some(if hovered { p.accent } else { p.field_border }),
    );
    let color = if hovered { p.accent } else { p.muted };
    c.icon(
        Rect::new(tile.x, tile.y + tile.h / 2 - ui.px(26), tile.w, ui.px(26)),
        icon::ADD,
        true,
        color,
    );
    c.text(
        Rect::new(tile.x, tile.y + tile.h / 2 + ui.px(4), tile.w, ui.px(18)),
        "Add image",
        Font::Small,
        color,
        Align::Center,
    );
}

fn slot_tile(ui: &mut Ui, s: &AppState, tile: Rect, index: usize, thumb_box: i32) {
    let path = s.config.image.image_paths[index].as_ref();
    let p = ui.p;
    ui.hit(tile, Action::ChooseImage(index));
    let hovered = ui.hovered(tile);
    let count = s.config.image.slot_count;
    // The remove button: clears a filled slot; removes an empty last slot.
    let removable = path.is_some() || (index + 1 == count && count > 1);
    let remove = Rect::new(
        tile.right() - ui.px(28),
        tile.y + ui.px(4),
        ui.px(24),
        ui.px(24),
    );
    if let Some(c) = ui.painting() {
        c.round_rect(
            tile,
            ui.px(9),
            Some(if hovered { p.hover } else { p.field }),
            Some(if hovered { p.accent } else { p.border }),
        );
        let footer = Rect::new(
            tile.x + ui.px(8),
            tile.bottom() - ui.px(24),
            tile.w - ui.px(16),
            ui.px(18),
        );
        let image_area = Rect::new(
            tile.x + ui.px(6),
            tile.y + ui.px(6),
            tile.w - ui.px(12),
            footer.y - tile.y - ui.px(8),
        );
        match path {
            Some(path) => {
                let thumb = s
                    .thumbnails
                    .get(&(path.clone(), thumb_box))
                    .and_then(Option::as_ref);
                if let Some(thumb) = thumb {
                    let w = thumb.width.min(image_area.w);
                    let h = thumb.height.min(image_area.h);
                    c.clip(image_area);
                    c.bitmap(thumb.bitmap.get(), image_area.centered(w, h));
                    c.unclip();
                } else {
                    c.icon(image_area, icon::WARNING, true, p.warning);
                }
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let tag = format!("{}", index + 1);
                let tag_w = c.measure(&tag, Font::SmallStrong) + ui.px(6);
                c.text(footer, &tag, Font::SmallStrong, p.accent, Align::Left);
                c.text(
                    Rect::new(footer.x + tag_w, footer.y, footer.w - tag_w, footer.h),
                    &name,
                    Font::Small,
                    p.text_secondary,
                    Align::Left,
                );
            }
            None => {
                let color = if hovered { p.accent } else { p.muted };
                c.icon(image_area, icon::PHOTO, true, color);
                c.text(
                    footer,
                    &format!("Slot {} · Choose", index + 1),
                    Font::Small,
                    color,
                    Align::Center,
                );
            }
        }
    }
    if removable && hovered {
        ui.icon_button(remove, icon::CLOSE, Action::ClearImage(index), false, true);
    }
}

// ------------------------------------------------------------------- logic

fn logic_panel(ui: &mut Ui, s: &AppState, content: Rect) {
    let rest = bottom_bar(ui, s, content, JobKind::Logic, "Run program");
    let (tree_card, props_card) = rest.take_left(rest.w * 53 / 100, ui.px(GAP));

    // Program tree with its toolbar.
    ui.card(tree_card);
    let inner = tree_card.inset(ui.px(CARD_PAD), ui.px(CARD_PAD));
    let (head, body) = inner.take_top(ui.px(28), ui.px(6));
    ui.section(Rect::new(head.x, head.y, head.w / 2, head.h), "Program");
    let ib = ui.px(28);
    let mut x = head.right() - ib;
    for (glyph, action) in [
        (icon::SAVE, Action::LogicExport),
        (icon::OPEN, Action::LogicImport),
    ] {
        ui.icon_button(Rect::new(x, head.y, ib, ib), glyph, action, false, false);
        x -= ib + ui.px(2);
    }
    x -= ui.px(8);
    ui.fill(
        Rect::new(x + ib + ui.px(3), head.y + ui.px(6), 1, ib - ui.px(12)),
        ui.p.border,
    );
    for (glyph, action, danger) in [
        (icon::DELETE, Action::LogicDelete, true),
        (icon::DOWN, Action::LogicMove(false), false),
        (icon::UP, Action::LogicMove(true), false),
    ] {
        ui.icon_button(Rect::new(x, head.y, ib, ib), glyph, action, false, danger);
        x -= ib + ui.px(2);
    }
    let (add_row, tree_area) = body.take_bottom(ui.px(32), ui.px(10));
    ui.placements.push(super::ui::Placement {
        control: s.logic_tree,
        rect: tree_area,
    });
    let adds = add_row.columns(4, ui.px(6));
    for (rect, (label, step)) in adds.into_iter().zip([
        ("Click", LogicStep::Click),
        ("Wait", LogicStep::Wait),
        ("Loop", LogicStep::Loop),
        ("If", LogicStep::If),
    ]) {
        ui.button(
            rect,
            label,
            Some(icon::ADD),
            None,
            ButtonStyle::Secondary,
            Action::LogicAdd(step),
        );
    }

    // Properties of the selected step.
    let body = card(ui, props_card, "Step");
    let info = step_info(&s.logic_editor, s.logic_selected_node_id);
    let (title, body) = body.take_top(ui.px(22), ui.px(2));
    ui.text(title, info.title, Font::BodyStrong, ui.p.text, Align::Left);
    let (about, body) = body.take_top(ui.px(34), ui.px(10));
    ui.paragraph(about, info.description, Font::Small, ui.p.muted);
    let ch = ui.px(32);
    let cell_h = ui.px(16 + 4) + ch;
    let columns: i32 = if info.fields.len() > 1 { 2 } else { 1 };
    let mut y = body.y;
    for (row_fields, controls) in info
        .fields
        .chunks(columns as usize)
        .zip(s.logic_props.chunks(columns as usize))
    {
        let cells = Rect::new(body.x, y, body.w, cell_h).columns(columns, ui.px(10));
        for ((cell, (label, _)), control) in cells.into_iter().zip(row_fields).zip(controls) {
            let (label_rect, field_rect) = cell.take_top(ui.px(16), ui.px(4));
            ui.text(
                label_rect,
                label,
                Font::Small,
                ui.p.text_secondary,
                Align::Left,
            );
            ui.field(field_rect, *control, None, None);
        }
        y += cell_h + ui.px(10);
    }
}

// ---------------------------------------------------------------- settings

fn settings_panel(ui: &mut Ui, s: &AppState, content: Rect) {
    let p = ui.p;
    let ch = ui.px(CONTROL_H);

    // Theme swatches.
    let swatch_h = ui.px(64);
    let (appearance, rest) = content.take_top(ui.px(CARD_PAD * 2 + 16 + 8) + swatch_h, ui.px(GAP));
    let body = card(ui, appearance, "Appearance");
    let swatches =
        Rect::new(body.x, body.y, body.w, swatch_h).columns(THEMES.len() as i32, ui.px(10));
    for (rect, theme) in swatches.into_iter().zip(THEMES) {
        let action = Action::Theme(theme);
        ui.hit(rect, action);
        let Some(c) = ui.painting() else {
            continue;
        };
        let tp = theme.palette();
        let selected = s.config.general.theme == theme;
        let hovered = ui.hovered(rect);
        c.round_rect(
            rect,
            ui.px(9),
            Some(tp.bg),
            Some(if selected {
                p.accent
            } else if hovered {
                p.muted
            } else {
                p.border
            }),
        );
        if selected {
            c.round_rect(rect.inset(1, 1), ui.px(8), None, Some(p.accent));
        }
        // A tiny preview: a card with an accent bar.
        let preview = Rect::new(
            rect.x + ui.px(10),
            rect.y + ui.px(10),
            rect.w - ui.px(20),
            ui.px(22),
        );
        c.round_rect(preview, ui.px(5), Some(tp.card), Some(tp.border));
        c.round_rect(
            Rect::new(
                preview.x + ui.px(6),
                preview.y + ui.px(8),
                (preview.w / 2).max(ui.px(10)),
                ui.px(6),
            ),
            ui.px(3),
            Some(tp.accent),
            None,
        );
        c.text(
            Rect::new(rect.x, rect.bottom() - ui.px(26), rect.w, ui.px(20)),
            theme.name(),
            if selected {
                Font::SmallStrong
            } else {
                Font::Small
            },
            tp.text,
            Align::Center,
        );
    }

    // Hotkeys and behaviour.
    let rows_h = ch * 3 + ui.px(8) * 2;
    let (row, rest) = rest.take_top(ui.px(CARD_PAD * 2 + 16 + 8) + rows_h, ui.px(GAP));
    let cols = row.columns(2, ui.px(GAP));
    let body = card(ui, cols[0], "Hotkeys");
    ui.text(
        Rect::new(body.x, body.y - ui.px(24), body.w, ui.px(16)),
        "Click a box, then press a key",
        Font::Small,
        p.muted,
        Align::Right,
    );
    for (i, (label, control)) in [
        ("Start", s.start_hotkey_input),
        ("Stop", s.stop_hotkey_input),
        ("Close app", s.close_hotkey_input),
    ]
    .into_iter()
    .enumerate()
    {
        let line = Rect::new(body.x, body.y + i as i32 * (ch + ui.px(8)), body.w, ch);
        let (field, text) = line.take_right(ui.px(120).min(line.w / 2), ui.px(10));
        ui.text(text, label, Font::Body, p.text, Align::Left);
        ui.field(field, control, None, None);
    }

    let body = card(ui, cols[1], "Behaviour");
    let toggles = [
        (
            "Always on top",
            "Keep the window above others",
            s.config.general.always_on_top,
            Action::TogglePin,
        ),
        (
            "Hide while running",
            "Get out of the way during a run",
            s.config.general.hide_when_active,
            Action::ToggleHide,
        ),
    ];
    for (i, (title, about, on, action)) in toggles.into_iter().enumerate() {
        let line = Rect::new(
            body.x,
            body.y + i as i32 * (ch + ui.px(14)),
            body.w,
            ch + ui.px(6),
        );
        let text = ui.toggle(line, on, action);
        let (t1, t2) = text.take_top(ui.px(19), 0);
        ui.text(t1, title, Font::Body, p.text, Align::Left);
        ui.text(t2, about, Font::Small, p.muted, Align::Left);
    }
    // About.
    ui.text(
        Rect::new(rest.x, rest.bottom() - ui.px(18), rest.w, ui.px(18)),
        concat!("RustyClicker v", env!("CARGO_PKG_VERSION"), "  ·  by V037_"),
        Font::Small,
        p.muted,
        Align::Left,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_times_read_well() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1_000), "1,000");
        assert_eq!(group_digits(12_345_678), "12,345,678");
        assert_eq!(format_elapsed(Duration::from_secs(0)), "00:00");
        assert_eq!(format_elapsed(Duration::from_secs(75)), "01:15");
        assert_eq!(format_elapsed(Duration::from_secs(3_725)), "1:02:05");
    }

    #[test]
    fn rects_split_without_losing_pixels() {
        let r = Rect::new(10, 20, 101, 50);
        let cols = r.columns(3, 4);
        assert_eq!(cols.len(), 3);
        assert_eq!(cols[0].x, 10);
        assert_eq!(
            cols[2].right(),
            r.right(),
            "the last column takes the remainder"
        );
        let (top, rest) = r.take_top(10, 5);
        assert_eq!((top.h, rest.y, rest.bottom()), (10, 35, r.bottom()));
        let (right, rest) = r.take_right(30, 6);
        assert_eq!((right.x, right.right(), rest.right()), (81, 111, 75));
        assert!(r.contains(10, 20) && !r.contains(111, 20) && !r.contains(10, 70));
    }

    #[test]
    fn every_theme_has_readable_contrast() {
        fn luma(c: u32) -> u32 {
            ((c & 0xff) * 3 + ((c >> 8) & 0xff) * 6 + ((c >> 16) & 0xff)) / 10
        }
        for theme in THEMES {
            let p = theme.palette();
            let gap = luma(p.text).abs_diff(luma(p.card));
            assert!(gap > 150, "{theme:?}: text on card is too faint ({gap})");
            let gap = luma(p.on_accent).abs_diff(luma(p.accent));
            assert!(
                gap > 70,
                "{theme:?}: text on the accent is too faint ({gap})"
            );
        }
        assert_eq!(mix(0x000000, 0xffffff, 50), 0x7f7f7f);
        assert_eq!(mix(0x123456, 0xabcdef, 0), 0x123456);
    }
}
