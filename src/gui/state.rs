use super::{
    gdi::OwnedGdiObject,
    paint::Fonts,
    ui::{Action, Hit},
};
use crate::core::CoreError;
use crate::engine::{ClassicJob, ImageJob, ImageLiveSettings, Job, JobKind, RunHandle, StopReason};
use crate::gui::preferences::vk_to_string;
use crate::input::ClickButton;
use crate::matching::{
    MATCH_CONFIDENCE, MATCH_THREAD_OPTIONS, MAX_CLICK_DELAY_MS, MIN_CLICK_DELAY_MS,
    PreparedTemplate,
};
use image::ImageReader;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateDIBSection, CreateSolidBrush,
            DIB_RGB_COLORS, GetDC, HBITMAP, HBRUSH, InvalidateRect, RDW_ALLCHILDREN, RDW_ERASE,
            RDW_FRAME, RDW_INVALIDATE, RedrawWindow, ReleaseDC,
        },
        UI::{
            Controls::HTREEITEM,
            WindowsAndMessaging::{
                HWND_NOTOPMOST, HWND_TOPMOST, MB_ICONERROR, MB_ICONWARNING, MESSAGEBOX_STYLE,
                SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
                SetWindowTextW, ShowWindow,
            },
        },
    },
    core::PCWSTR,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ActivePanel {
    Classical,
    Clicker,
    Logic,
    Settings,
}

impl ActivePanel {
    /// The job this panel starts, if any.
    pub(crate) fn job(self) -> Option<JobKind> {
        match self {
            Self::Classical => Some(JobKind::Classic),
            Self::Clicker => Some(JobKind::Image),
            Self::Logic => Some(JobKind::Logic),
            Self::Settings => None,
        }
    }
}

/// A job started from the GUI.
pub(crate) struct ActiveRun {
    pub(crate) handle: Arc<RunHandle>,
    /// Image-clicker settings that may change mid-run.
    pub(crate) image_live: Option<Arc<ImageLiveSettings>>,
    pub(crate) started: Instant,
}

/// Details kept while showing the "Windows blocked the click" notice banner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct InputErrorNotice {
    pub(crate) os_error: Option<u32>,
}

/// Statistics of a run, live or final.
#[derive(Clone, Debug)]
pub(crate) struct RunStats {
    pub(crate) kind: JobKind,
    pub(crate) clicks: u64,
    pub(crate) cps: u64,
    pub(crate) scan_ms: f64,
    pub(crate) activity: String,
    pub(crate) elapsed: Duration,
    pub(crate) running: bool,
}

/// A scaled-down copy of a target image for the Images panel.
pub(crate) struct Thumbnail {
    pub(crate) bitmap: OwnedGdiObject<HBITMAP>,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

pub(crate) struct AppState {
    pub(crate) active_panel: ActivePanel,

    // Native controls.
    pub(crate) hours_input: HWND,
    pub(crate) mins_input: HWND,
    pub(crate) secs_input: HWND,
    pub(crate) millis_input: HWND,
    pub(crate) random_input: HWND,
    pub(crate) repeat_count_input: HWND,
    pub(crate) pick_x_input: HWND,
    pub(crate) pick_y_input: HWND,
    pub(crate) image_delay_input: HWND,
    pub(crate) start_hotkey_input: HWND,
    pub(crate) stop_hotkey_input: HWND,
    pub(crate) close_hotkey_input: HWND,
    pub(crate) logic_tree: HWND,
    pub(crate) logic_props: [HWND; 4],
    /// Every native control; the views show the ones they place and hide the rest.
    pub(crate) native_controls: Vec<HWND>,

    // Painting and interaction.
    pub(crate) fonts: Fonts,
    /// The app icon at sidebar size (owned; destroyed when replaced).
    pub(crate) brand_icon: windows::Win32::UI::WindowsAndMessaging::HICON,
    pub(crate) field_brush: OwnedGdiObject<HBRUSH>,
    pub(crate) card_brush: OwnedGdiObject<HBRUSH>,
    pub(crate) dpi_scale: f32,
    /// Clickable areas from the last layout or paint.
    pub(crate) hits: Vec<Hit>,
    pub(crate) mouse: Option<(i32, i32)>,
    pub(crate) tracking_mouse: bool,
    pub(crate) pressed: Option<Action>,
    pub(crate) thumbnails: HashMap<(PathBuf, i32), Option<Thumbnail>>,
    /// First visible row of the image grid.
    pub(crate) slot_scroll: i32,
    pub(crate) slot_rows_hidden: i32,

    // Runs.
    pub(crate) run: Option<ActiveRun>,
    pub(crate) last_run: Option<RunStats>,
    /// Latest message per job (Classic, Image, Logic), shown under the panel title.
    pub(crate) status: [String; 3],
    pub(crate) is_picking_location: bool,
    pub(crate) pick_released: bool,

    // Logic Builder.
    pub(crate) logic_selected_node_id: Option<usize>,
    pub(crate) logic_editor: crate::logic::Editor,
    pub(crate) logic_tree_items: Vec<(usize, HTREEITEM)>,

    /// All user settings. The single source of truth: edit it, then `save_preferences`.
    pub(crate) config: crate::config::Config,
    pub(crate) config_path: Option<PathBuf>,
    /// Message boxes requested while handling a window message. They are shown by the
    /// window procedure after the handler returns, never while `AppState` is borrowed:
    /// a message box runs a nested message loop that re-enters the window procedure.
    pub(crate) pending_messages: std::cell::RefCell<Vec<(String, MESSAGEBOX_STYLE)>>,
    /// Whether this process already has administrator privileges.
    pub(crate) is_elevated: bool,
    /// Shown as an inline banner when Windows rejects simulated mouse clicks.
    pub(crate) input_error: Option<InputErrorNotice>,
}

fn status_index(kind: JobKind) -> usize {
    match kind {
        JobKind::Classic => 0,
        JobKind::Image => 1,
        JobKind::Logic => 2,
    }
}

impl AppState {
    /// Loads saved preferences and initializes native-window state before controls are created.
    pub(crate) fn new() -> Self {
        let mut state = Self {
            active_panel: ActivePanel::Classical,
            hours_input: HWND::default(),
            mins_input: HWND::default(),
            secs_input: HWND::default(),
            millis_input: HWND::default(),
            random_input: HWND::default(),
            repeat_count_input: HWND::default(),
            pick_x_input: HWND::default(),
            pick_y_input: HWND::default(),
            image_delay_input: HWND::default(),
            start_hotkey_input: HWND::default(),
            stop_hotkey_input: HWND::default(),
            close_hotkey_input: HWND::default(),
            logic_tree: HWND::default(),
            logic_props: [HWND::default(); 4],
            native_controls: Vec::new(),
            fonts: Fonts::default(),
            brand_icon: Default::default(),
            field_brush: OwnedGdiObject::default(),
            card_brush: OwnedGdiObject::default(),
            dpi_scale: 1.0,
            hits: Vec::new(),
            mouse: None,
            tracking_mouse: false,
            pressed: None,
            thumbnails: HashMap::new(),
            slot_scroll: 0,
            slot_rows_hidden: 0,
            run: None,
            last_run: None,
            status: Default::default(),
            is_picking_location: false,
            pick_released: false,
            logic_selected_node_id: None,
            logic_editor: crate::logic::Editor::default(),
            logic_tree_items: Vec::new(),
            config: crate::config::Config::default(),
            config_path: crate::config::default_config_path(),
            pending_messages: Default::default(),
            is_elevated: super::elevation::is_elevated(),
            input_error: None,
        };
        state.load_preferences();
        state.logic_editor = crate::logic::Editor::from_program(&state.config.logic);
        state
    }

    pub(crate) fn show_message(&self, text: &str, icon: MESSAGEBOX_STYLE) {
        self.pending_messages
            .borrow_mut()
            .push((text.to_owned(), icon));
    }

    pub(crate) fn palette(&self) -> super::theme::Palette {
        self.config.general.theme.palette()
    }

    pub(crate) fn set_status(&mut self, kind: JobKind, text: impl Into<String>) {
        self.status[status_index(kind)] = text.into();
    }

    pub(crate) fn status(&self, kind: JobKind) -> &str {
        &self.status[status_index(kind)]
    }

    /// Repaints the whole window (not the child controls).
    pub(crate) fn invalidate(window: HWND) {
        unsafe {
            let _ = InvalidateRect(Some(window), None, false);
        }
    }

    /// Re-runs the layout pass (moves, shows and hides the native controls) and repaints.
    pub(crate) fn relayout(&mut self, window: HWND) {
        super::views::layout(window, self);
        Self::invalidate(window);
    }

    pub(crate) fn set_panel(&mut self, window: HWND, panel: ActivePanel) {
        // Commit the field being edited before its panel disappears.
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(window));
        }
        self.active_panel = panel;
        if panel == ActivePanel::Logic {
            super::logic_gui::populate_treeview(self, self.logic_selected_node_id);
            self.show_logic_props(self.logic_selected_node_id);
        }
        self.relayout(window);
    }

    // ------------------------------------------------------------------ runs

    pub(crate) fn running_kind(&self) -> Option<JobKind> {
        self.run
            .as_ref()
            .filter(|run| run.handle.is_running())
            .map(|run| run.handle.kind())
    }

    pub(crate) fn is_running(&self, kind: JobKind) -> bool {
        self.running_kind() == Some(kind)
    }

    pub(crate) fn image_running(&self) -> bool {
        self.is_running(JobKind::Image)
    }

    pub(crate) fn classical_running(&self) -> bool {
        self.is_running(JobKind::Classic)
    }

    pub(crate) fn logic_running(&self) -> bool {
        self.is_running(JobKind::Logic)
    }

    pub(crate) fn stop_requested(&self) -> bool {
        self.run
            .as_ref()
            .is_some_and(|run| run.handle.is_running() && run.handle.stop_requested())
    }

    /// Live statistics of the running job of `kind`, else those of its last run.
    pub(crate) fn stats(&self, kind: JobKind) -> Option<RunStats> {
        if let Some(run) = self.run.as_ref().filter(|run| run.handle.kind() == kind) {
            return Some(Self::stats_of(&run.handle, run.started.elapsed()));
        }
        self.last_run.clone().filter(|stats| stats.kind == kind)
    }

    fn stats_of(handle: &RunHandle, elapsed: Duration) -> RunStats {
        RunStats {
            kind: handle.kind(),
            clicks: handle.clicks(),
            cps: handle.cps(),
            scan_ms: handle.scan_ms(),
            activity: handle.activity(),
            elapsed,
            running: handle.is_running(),
        }
    }

    /// Starts the job of the active panel (the start hotkey).
    pub(crate) fn start_active(&mut self, window: HWND) {
        match self.active_panel {
            ActivePanel::Classical => self.start_classical(window),
            ActivePanel::Clicker => self.start(window),
            ActivePanel::Logic => self.start_logic(window),
            ActivePanel::Settings => {}
        }
    }

    pub(crate) fn start_classical(&mut self, window: HWND) {
        if self.classical_running() {
            return;
        }
        let settings = self.config.classic.to_settings();
        if self.begin_run(window, Box::new(ClassicJob::new(settings)), None) {
            self.set_status(JobKind::Classic, "Clicking…");
            Self::invalidate(window);
        }
    }

    /// Starts `job`, replacing (and stopping) any run in progress. The runner posts
    /// `WM_RUN_FINISHED` to `window` when the job ends. Returns `false` if it could not start.
    pub(crate) fn begin_run(
        &mut self,
        window: HWND,
        job: Box<dyn Job>,
        image_live: Option<Arc<ImageLiveSettings>>,
    ) -> bool {
        // Only one job may drive the mouse at a time.
        if let Some(previous) = self.run.take() {
            previous.handle.request_stop();
            self.record_finished(&previous, &StopReason::Requested);
        }
        let notify_window = window.0 as isize;
        let spawned = crate::engine::spawn(job, move || unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(notify_window as *mut _)),
                super::WM_RUN_FINISHED,
                WPARAM(0),
                LPARAM(0),
            );
        });
        match spawned {
            Ok(handle) => {
                if self.input_error.take().is_some() {
                    self.relayout(window);
                }
                self.run = Some(ActiveRun {
                    handle,
                    image_live,
                    started: Instant::now(),
                });
                self.apply_topmost(window, true);
                if self.config.general.hide_when_active {
                    unsafe {
                        let _ = ShowWindow(window, SW_HIDE);
                    }
                }
                true
            }
            Err(error) => {
                self.show_message(&format!("Could not start: {error}"), MB_ICONERROR);
                false
            }
        }
    }

    /// Called when the runner reports that a job ended (and as a fallback from the
    /// status timer). Shows why it stopped and restores the window.
    pub(crate) fn finish_run(&mut self, window: HWND) {
        let Some(run) = self.run.take_if(|run| !run.handle.is_running()) else {
            return;
        };
        let reason = run.handle.outcome().unwrap_or(StopReason::Requested);
        self.restore_window(window);
        let had_banner = self.input_error.is_some();
        self.record_finished(&run, &reason);
        if self.input_error.is_some() != had_banner {
            self.relayout(window);
        } else {
            Self::invalidate(window);
        }
    }

    /// Keeps the final statistics and sets the outcome message.
    fn record_finished(&mut self, run: &ActiveRun, reason: &StopReason) {
        let kind = run.handle.kind();
        let mut stats = Self::stats_of(&run.handle, run.started.elapsed());
        stats.running = false;
        self.last_run = Some(stats);
        if let StopReason::Error(CoreError::InputDelivery { os_error, .. }) = reason {
            self.input_error = Some(InputErrorNotice {
                os_error: *os_error,
            });
        }
        let start_str = vk_to_string(self.config.general.start_hotkey);
        let message = match reason {
            StopReason::Requested => format!("Stopped. Press {start_str} to start again."),
            StopReason::Completed if kind == JobKind::Classic => {
                "Finished: click limit reached.".to_owned()
            }
            StopReason::Completed if kind == JobKind::Logic => {
                "Finished: the program completed.".to_owned()
            }
            other => other.describe(),
        };
        self.set_status(kind, message);
    }

    /// Loads one target image and prepares it for matching.
    pub(crate) fn load_template(&self, path: &Path) -> Result<PreparedTemplate, String> {
        let image = ImageReader::open(path)
            .and_then(|reader| reader.decode().map_err(std::io::Error::other))
            .map_err(|error| format!("Could not load image {}: {error}", path.display()))?;
        let template = PreparedTemplate::new(image.to_rgba8())
            .map_err(|error| format!("Could not prepare image {}: {error}", path.display()))?;
        if !template.is_valid() {
            return Err(format!("Image {} is empty.", path.display()));
        }
        Ok(template)
    }

    /// Loads the target images and launches the image clicker.
    pub(crate) fn start(&mut self, window: HWND) {
        if self.image_running() {
            self.apply_topmost(window, true);
            return;
        }
        let paths = self.config.image.active_paths();
        if paths.is_empty() {
            self.show_message("Choose at least one target image first.", MB_ICONWARNING);
            return;
        }
        let mut templates = Vec::with_capacity(paths.len());
        for path in paths {
            match self.load_template(&path) {
                Ok(template) => templates.push(template),
                Err(error) => {
                    self.show_message(&error, MB_ICONERROR);
                    return;
                }
            }
        }
        let live = Arc::new(ImageLiveSettings::new(
            self.config.image.click_delay_ms,
            self.config.image.match_threads,
        ));
        let job = ImageJob {
            templates,
            confidence: MATCH_CONFIDENCE,
            button: ClickButton::Left,
            live: Arc::clone(&live),
        };
        if self.begin_run(window, Box::new(job), Some(live)) {
            self.set_status(JobKind::Image, "Scanning the screen…");
            Self::invalidate(window);
        }
    }

    pub(crate) fn dismiss_input_error(&mut self, window: HWND) {
        if self.input_error.take().is_some() {
            self.relayout(window);
        }
    }

    /// Stops whatever is running.
    pub(crate) fn stop(&mut self, window: HWND) {
        if let Some(run) = self.run.as_ref().filter(|run| run.handle.is_running()) {
            run.handle.request_stop();
            let kind = run.handle.kind();
            self.set_status(kind, "Stopping…");
        }
        self.restore_window(window);
        Self::invalidate(window);
    }

    /// Puts the window above (or back among) other windows without touching the saved
    /// "Always on top" preference. Used while a clicker runs.
    pub(crate) fn apply_topmost(&self, window: HWND, topmost: bool) {
        if window.0.is_null() {
            return;
        }
        unsafe {
            let _ = SetWindowPos(
                window,
                Some(if topmost {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                }),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    pub(crate) fn restore_window(&self, window: HWND) {
        // A run temporarily forces the window on top; go back to the user's choice.
        self.apply_topmost(window, self.config.general.always_on_top);
        if !window.0.is_null() {
            unsafe {
                let _ = ShowWindow(window, SW_SHOW);
                let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(window);
            }
        }
    }

    // -------------------------------------------------------------- settings

    pub(crate) fn set_hide_when_active(&mut self, enabled: bool) {
        self.config.general.hide_when_active = enabled;
        self.save_preferences();
    }

    pub(crate) fn set_always_on_top(&mut self, window: HWND, enabled: bool) {
        self.config.general.always_on_top = enabled;
        self.apply_topmost(window, enabled || self.running_kind().is_some());
        self.save_preferences();
    }

    pub(crate) fn update_hotkey_labels(&self) {
        set_text(
            self.start_hotkey_input,
            &vk_to_string(self.config.general.start_hotkey),
        );
        set_text(
            self.stop_hotkey_input,
            &vk_to_string(self.config.general.stop_hotkey),
        );
        set_text(
            self.close_hotkey_input,
            &vk_to_string(self.config.general.close_hotkey),
        );
    }

    pub(crate) fn set_hotkey(&mut self, window: HWND, id: i32, vk: u32) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
        };
        let _ = unsafe { UnregisterHotKey(Some(window), id) };
        let registered = unsafe { RegisterHotKey(Some(window), id, MOD_NOREPEAT, vk) };
        match id {
            1 => self.config.general.start_hotkey = vk,
            2 => self.config.general.stop_hotkey = vk,
            3 => self.config.general.close_hotkey = vk,
            _ => {}
        }
        self.update_hotkey_labels();
        self.save_preferences();
        Self::invalidate(window);
        if registered.is_err() {
            self.show_message(
                &format!(
                    "Could not register {} as a global hotkey (another app may use it). It works only while RustyClicker is focused.",
                    vk_to_string(vk)
                ),
                MB_ICONWARNING,
            );
        }
    }

    pub(crate) fn set_click_delay(&mut self, delay: u64) {
        if !(MIN_CLICK_DELAY_MS..=MAX_CLICK_DELAY_MS).contains(&delay) {
            set_text(
                self.image_delay_input,
                &self.config.image.click_delay_ms.to_string(),
            );
            self.show_message(
                &format!(
                    "Enter a click interval between {MIN_CLICK_DELAY_MS} and {MAX_CLICK_DELAY_MS} milliseconds."
                ),
                MB_ICONWARNING,
            );
            return;
        }
        self.config.image.click_delay_ms = delay;
        if let Some(live) = self.run.as_ref().and_then(|run| run.image_live.as_ref()) {
            live.click_delay_ms.store(delay, Ordering::Release);
        }
        set_text(self.image_delay_input, &delay.to_string());
        self.save_preferences();
    }

    pub(crate) fn set_match_threads(&mut self, threads: usize) {
        if !MATCH_THREAD_OPTIONS.contains(&threads) {
            return;
        }
        self.config.image.match_threads = threads;
        if let Some(live) = self.run.as_ref().and_then(|run| run.image_live.as_ref()) {
            live.match_threads.store(threads, Ordering::Release);
        }
        self.save_preferences();
    }

    /// (Re)creates the brushes the native controls paint with.
    pub(crate) fn create_brushes(&mut self) {
        let palette = self.palette();
        self.field_brush = OwnedGdiObject::new(unsafe {
            CreateSolidBrush(windows::Win32::Foundation::COLORREF(palette.field))
        });
        self.card_brush = OwnedGdiObject::new(unsafe {
            CreateSolidBrush(windows::Win32::Foundation::COLORREF(palette.card))
        });
    }

    pub(crate) fn set_theme(&mut self, window: HWND, theme: crate::config::Theme) {
        self.config.general.theme = theme;
        self.create_brushes();
        self.apply_logic_theme();
        super::wndproc::apply_window_theme(window, theme);
        unsafe {
            let _ = RedrawWindow(
                Some(window),
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
            );
        }
        self.save_preferences();
    }

    // ---------------------------------------------------------------- images

    /// Stores the image chosen for `slot` (the file dialog runs in the window procedure,
    /// outside any `AppState` borrow; see `dialogs`). `slot == slot_count` adds a slot.
    pub(crate) fn set_image_path(&mut self, window: HWND, slot: usize, path: PathBuf) {
        if slot >= super::MAX_IMAGE_COUNT {
            return;
        }
        if slot >= self.config.image.slot_count {
            self.config.image.slot_count = slot + 1;
        }
        self.config.image.image_paths[slot] = Some(path);
        self.set_status(JobKind::Image, format!("Slot {} updated.", slot + 1));
        self.save_preferences();
        self.relayout(window);
    }

    /// Removes the image from `slot`. An empty last slot is removed altogether (other
    /// slots keep their numbers, which Logic programs refer to).
    pub(crate) fn clear_image(&mut self, window: HWND, slot: usize) {
        let count = self.config.image.slot_count;
        if slot >= count {
            return;
        }
        if self.config.image.image_paths[slot].take().is_some() {
            self.set_status(JobKind::Image, format!("Slot {} cleared.", slot + 1));
        } else if slot + 1 == count && count > 1 {
            self.config.image.slot_count -= 1;
        }
        self.save_preferences();
        self.relayout(window);
    }

    /// A cached thumbnail of `path` that fits a `box_size`² square (device pixels).
    pub(crate) fn thumbnail(&mut self, path: &Path, box_size: i32) -> Option<&Thumbnail> {
        let key = (path.to_path_buf(), box_size);
        if !self.thumbnails.contains_key(&key) {
            let thumb = make_thumbnail(path, box_size);
            self.thumbnails.insert(key.clone(), thumb);
        }
        self.thumbnails.get(&key).and_then(Option::as_ref)
    }
}

fn make_thumbnail(path: &Path, box_size: i32) -> Option<Thumbnail> {
    let image = ImageReader::open(path).ok()?.decode().ok()?;
    if image.width() == 0 || image.height() == 0 {
        return None;
    }
    let side = box_size.max(1) as u32;
    // Never enlarge small targets past 2x: they turn to blur.
    let limit = side.min(image.width().max(image.height()) * 2);
    let small = image
        .resize(limit, limit, image::imageops::FilterType::Triangle)
        .to_rgba8();
    let (width, height) = (small.width() as i32, small.height() as i32);
    let mut pixels = Vec::with_capacity(small.as_raw().len());
    for pixel in small.pixels() {
        pixels.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let dc = GetDC(None);
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0);
        ReleaseDC(None, dc);
        let bitmap = OwnedGdiObject::new(bitmap.ok()?);
        if bits.is_null() {
            return None;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
        Some(Thumbnail {
            bitmap,
            width,
            height,
        })
    }
}

pub(crate) fn set_text(window: HWND, text: &str) {
    if window.0.is_null() {
        return;
    }
    let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let _ = SetWindowTextW(window, PCWSTR(text.as_ptr()));
    }
}

/// Text of a native control, trimmed.
pub(crate) fn get_text(window: HWND) -> String {
    let mut buffer = [0u16; 256];
    let len =
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..usize::try_from(len).unwrap_or(0)])
        .trim()
        .to_owned()
}
