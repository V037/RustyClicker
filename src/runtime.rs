//! What is running, and what starts it: shared by the interface and the background service.
//! Keeps working while the window is hidden.

use crate::{
    expr::{Value, format_now, local_clock},
    flow::{Flow, StepId, When, problems},
    keys::Combo,
    run::{Ask, ClickMode, Launch, Level, LogLine, Outcome, RunState, run_clicker, run_flow},
    store::Settings,
    win::{self, host::SystemHost, overlay, service},
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::Ordering, mpsc},
    time::Instant,
};

/// Log lines kept.
const LOG_LINES: usize = 1000;

/// What a global hotkey does.
#[derive(Clone, Debug, PartialEq)]
enum HotkeyFor {
    StopAll,
    Record,
    Clicker,
    Flow(String),
}

/// Things the interface has to do.
#[derive(Debug)]
pub enum Request {
    Show,
    Exit,
    ToggleRecording,
    /// Start this flow; it wants some values from the user first.
    AskAndRun(String),
    Import(Vec<std::path::PathBuf>),
}

#[derive(Default)]
struct Inner {
    flows: Vec<Arc<Flow>>,
    settings: Settings,
    /// The latest run of every flow, running or not.
    runs: HashMap<String, Arc<RunState>>,
    clicker: Option<Arc<RunState>>,
    log: VecDeque<LogLine>,
    log_count: usize,
    log_file: Option<mpsc::SyncSender<String>>,
    asks: VecDeque<Ask>,
    requests: Vec<Request>,
    hotkeys: Vec<HotkeyFor>,
    /// Per flow and trigger: when it last fired.
    fired: HashMap<(String, usize), Instant>,
    /// "Daily" triggers that already fired this minute.
    #[expect(clippy::type_complexity)]
    fired_minute: Option<(u16, u16, HashSet<(String, usize)>)>,
    windows: Option<HashSet<isize>>,
    last_clipboard: Option<String>,
    started: bool,
    recording: bool,
    /// Set by a run that hid the main window; it shows it again.
    hidden_by_run: bool,
}

#[derive(Clone)]
pub struct Runtime {
    inner: Arc<Mutex<Inner>>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Runtime {
    /// `wake` makes the interface redraw.
    pub fn new(settings: Settings, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let inner = Inner {
            settings,
            ..Inner::default()
        };
        Self {
            inner: Arc::new(Mutex::new(inner)),
            wake: Arc::new(wake),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // ------------------------------------------------------------ interface side

    pub fn set_flows(&self, flows: Vec<Arc<Flow>>) {
        self.lock().flows = flows;
        self.update_hotkeys();
    }

    pub fn update_flow(&self, flow: Arc<Flow>) {
        {
            let mut inner = self.lock();
            match inner.flows.iter_mut().find(|f| f.id == flow.id) {
                Some(slot) => *slot = flow,
                None => inner.flows.push(flow),
            }
        }
        self.update_hotkeys();
    }

    pub fn set_settings(&self, settings: Settings) {
        win::host::MATCH_THREADS.store(settings.match_threads, Ordering::Relaxed);
        self.lock().settings = settings;
        self.update_hotkeys();
    }

    pub fn flow(&self, id: &str) -> Option<Arc<Flow>> {
        self.lock().flows.iter().find(|f| f.id == id).cloned()
    }

    /// The latest run of a flow.
    pub fn run_of(&self, id: &str) -> Option<Arc<RunState>> {
        self.lock().runs.get(id).cloned()
    }

    pub fn clicker(&self) -> Option<Arc<RunState>> {
        self.lock().clicker.clone()
    }

    pub fn running(&self) -> Vec<Arc<RunState>> {
        let inner = self.lock();
        inner
            .runs
            .values()
            .chain(&inner.clicker)
            .filter(|run| run.running())
            .cloned()
            .collect()
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.run_of(id).is_some_and(|run| run.running())
    }

    /// Calls `f` with the log and how many lines were ever written.
    pub fn with_log<R>(&self, f: impl FnOnce(&VecDeque<LogLine>, usize) -> R) -> R {
        let inner = self.lock();
        f(&inner.log, inner.log_count)
    }

    pub fn clear_log(&self) {
        self.lock().log.clear();
    }

    pub fn take_ask(&self) -> Option<Ask> {
        self.lock().asks.pop_front()
    }

    pub fn take_requests(&self) -> Vec<Request> {
        std::mem::take(&mut self.lock().requests)
    }

    pub fn request(&self, request: Request) {
        self.lock().requests.push(request);
        (self.wake)();
    }

    pub fn log(
        &self,
        flow: Option<&Flow>,
        step: Option<StepId>,
        level: Level,
        text: impl Into<String>,
    ) {
        self.push_log(LogLine {
            time: format_now("HH:mm:ss"),
            flow: flow.map(|f| f.id.clone()).unwrap_or_default(),
            flow_name: flow.map_or_else(|| "RustyClicker".to_owned(), |f| f.name.clone()),
            step,
            level,
            text: text.into(),
        });
    }

    /// Also keeps the log in this file, for runs nobody watched.
    pub fn set_log_file(&self, path: std::path::PathBuf) {
        // Written by its own thread: a busy disk must not hold up a run or the window.
        let (send, lines) = mpsc::sync_channel::<String>(10_000);
        std::thread::Builder::new()
            .name("log file".to_owned())
            .spawn(move || {
                while let Ok(mut text) = lines.recv() {
                    lines.try_iter().take(5000).for_each(|more| text += &more);
                    // One old file is kept, so the log cannot grow forever.
                    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 1_000_000) {
                        let _ = std::fs::rename(&path, path.with_extension("old.txt"));
                    }
                    if let Ok(mut file) = std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(&path)
                    {
                        let _ = std::io::Write::write_all(&mut file, text.as_bytes());
                    }
                }
            })
            .expect("a thread for the log file");
        self.lock().log_file = Some(send);
    }

    fn push_log(&self, line: LogLine) {
        {
            let mut inner = self.lock();
            if let Some(file) = &inner.log_file {
                let day = format_now("yyyy-MM-dd");
                // If the disk is hopelessly behind, the file misses a line.
                let _ = file.try_send(format!(
                    "{day} {}  {}: {}\n",
                    line.time, line.flow_name, line.text
                ));
            }
            if inner.log.len() >= LOG_LINES {
                inner.log.pop_front();
            }
            inner.log.push_back(line);
            inner.log_count += 1;
        }
        (self.wake)();
    }

    // ------------------------------------------------------------ running

    /// Starts a flow. `by_hand`: ask for the variables marked "ask" first.
    pub fn start_flow(&self, id: &str, by_hand: bool) {
        let Some(flow) = self.flow(id) else { return };
        if by_hand && flow.vars.iter().any(|v| v.ask) && problems(&flow).is_empty() {
            self.request(Request::AskAndRun(id.to_owned()));
            return;
        }
        self.launch(flow, None, Vec::new());
    }

    /// Starts exactly this flow (it may be a part of a saved one).
    pub fn launch(&self, flow: Arc<Flow>, from: Option<StepId>, vars: Vec<(String, Value)>) {
        if let Some((step, problem)) = problems(&flow).into_iter().next() {
            self.log(
                Some(&flow),
                Some(step),
                Level::Problem,
                format!("Cannot start: {problem}"),
            );
            let state = RunState::new(flow.id.clone(), flow.name.clone());
            let state = Arc::new(state);
            state.fail_before_start(step, problem);
            self.lock().runs.insert(flow.id.clone(), state);
            (self.wake)();
            return;
        }
        let state = Arc::new(RunState::new(flow.id.clone(), flow.name.clone()));
        let (corner_stop, hide) = {
            let mut inner = self.lock();
            if inner.runs.get(&flow.id).is_some_and(|run| run.running()) {
                return;
            }
            inner.runs.insert(flow.id.clone(), state.clone());
            (
                inner.settings.corner_stop,
                inner.settings.hide_while_running,
            )
        };
        if hide {
            self.hide_window();
        }
        self.update_status();
        let runtime = self.clone();
        std::thread::Builder::new()
            .name(format!("flow {}", flow.name))
            .spawn(move || {
                let mut host = SystemHost::default();
                let launch = Launch {
                    flow: flow.clone(),
                    from,
                    vars,
                    corner_stop,
                    flows: &|id| runtime.flow(id),
                    log: &|line| runtime.push_log(line),
                    ask: &|ask| {
                        runtime.lock().asks.push_back(ask);
                        runtime.request(Request::Show);
                    },
                };
                run_flow(launch, &state, &mut host);
                runtime.finished(&state);
            })
            .expect("a thread for the flow");
        (self.wake)();
    }

    pub fn start_clicker(&self) {
        let state = Arc::new(RunState::new("", "Quick clicker"));
        let (config, corner_stop) = {
            let mut inner = self.lock();
            if inner.clicker.as_ref().is_some_and(|run| run.running()) {
                return;
            }
            inner.clicker = Some(state.clone());
            (inner.settings.clicker, inner.settings.corner_stop)
        };
        self.update_status();
        let runtime = self.clone();
        std::thread::Builder::new()
            .name("quick clicker".to_owned())
            .spawn(move || {
                // Lets short sleeps be short; Windows rounds them up to 16 ms otherwise.
                unsafe { windows::Win32::Media::timeBeginPeriod(1) };
                run_clicker(&config, &state, &mut SystemHost::default(), corner_stop);
                unsafe { windows::Win32::Media::timeEndPeriod(1) };
                if let Some(Outcome::Failed { message, .. }) = state.outcome() {
                    runtime.log(None, None, Level::Problem, message);
                }
                runtime.finished(&state);
            })
            .expect("a thread for the clicker");
        (self.wake)();
    }

    /// Starts the clicker after a moment, so the user can move the mouse away from the button.
    pub fn start_clicker_soon(&self) {
        let runtime = self.clone();
        std::thread::spawn(move || {
            for left in (1..=3).rev() {
                overlay::set_hud(Some((format!("Clicking starts in {left}"), 0x00E0_B040)));
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
            runtime.start_clicker();
        });
    }

    fn finished(&self, state: &RunState) {
        self.update_status();
        let failed = matches!(state.outcome(), Some(Outcome::Failed { .. }));
        let show = {
            let mut inner = self.lock();
            let busy = inner.runs.values().any(|run| run.running());
            !busy && std::mem::take(&mut inner.hidden_by_run)
        };
        if show {
            win::show_main_window(false);
        } else if failed && !win::main_window_visible() {
            // Nobody sees the message in the window.
            if let Some(outcome) = state.outcome() {
                service::notify(&format!("{} stopped", state.name), &outcome.describe());
            }
        }
        (self.wake)();
    }

    fn hide_window(&self) {
        if win::main_window_visible() {
            win::minimize_main_window();
            self.lock().hidden_by_run = true;
        }
    }

    /// The user brought the window back; leave it alone from now on.
    pub fn window_shown(&self) {
        self.lock().hidden_by_run = false;
    }

    pub fn stop_all(&self) {
        for run in self.running() {
            run.request_stop();
            run.set_paused(false);
        }
        (self.wake)();
    }

    pub fn toggle_clicker(&self) {
        match self.clicker().filter(|run| run.running()) {
            Some(run) => run.request_stop(),
            None => self.start_clicker(),
        }
    }

    pub fn toggle_flow(&self, id: &str) {
        match self.run_of(id).filter(|run| run.running()) {
            Some(run) => run.request_stop(),
            None => self.start_flow(id, true),
        }
    }

    pub fn set_recording(&self, on: bool) {
        self.lock().recording = on;
        self.update_status();
    }

    /// Refreshes the tray tip and the pill at the top of the screen.
    pub fn update_status(&self) {
        let running = self.running();
        let (show, stop_key, record_key, recording) = {
            let inner = self.lock();
            let s = &inner.settings;
            (s.show_status, s.stop_key, s.record_key, inner.recording)
        };
        if recording {
            let end = if record_key.is_set() {
                format!("     {record_key} ends it")
            } else {
                String::new()
            };
            overlay::set_hud(Some((format!("Recording{end}"), 0x00F0_6A6A)));
            return;
        }
        let names: Vec<&str> = running.iter().map(|run| run.name.as_str()).collect();
        service::set_tip(&if names.is_empty() {
            "RustyClicker".to_owned()
        } else {
            format!("RustyClicker: {}", names.join(", "))
        });
        let paused = running.iter().all(|run| run.paused());
        overlay::set_hud((show && !running.is_empty()).then(|| {
            let what = if names.len() > 2 {
                format!("{} flows", names.len())
            } else {
                names.join(" + ")
            };
            let stop = if stop_key.is_set() {
                format!("     {stop_key} stops")
            } else {
                String::new()
            };
            if paused {
                (format!("{what}, paused{stop}"), 0x00E0_B040)
            } else {
                (format!("{what}{stop}"), 0x0054_C98A)
            }
        }));
    }

    // ------------------------------------------------------------ triggers

    fn update_hotkeys(&self) {
        let keys = {
            let mut inner = self.lock();
            let mut list: Vec<(Combo, HotkeyFor)> = vec![
                (inner.settings.stop_key, HotkeyFor::StopAll),
                (inner.settings.record_key, HotkeyFor::Record),
                (inner.settings.clicker.hotkey, HotkeyFor::Clicker),
            ];
            for flow in &inner.flows {
                for trigger in flow.triggers.iter().filter(|t| t.on) {
                    if let When::Hotkey { keys } = trigger.when {
                        list.push((keys, HotkeyFor::Flow(flow.id.clone())));
                    }
                }
            }
            list.retain(|(keys, _)| keys.is_set());
            let (keys, purposes): (Vec<Combo>, Vec<HotkeyFor>) = list.into_iter().unzip();
            inner.hotkeys = purposes;
            keys
        };
        service::set_hotkeys(keys);
    }

    /// Called on the service thread.
    pub fn on_event(&self, event: service::Event) {
        match event {
            service::Event::Hotkey(index) => {
                let purpose = self.lock().hotkeys.get(index).cloned();
                match purpose {
                    Some(HotkeyFor::StopAll) => self.stop_all(),
                    Some(HotkeyFor::Record) => self.request(Request::ToggleRecording),
                    Some(HotkeyFor::Clicker) => {
                        let hold = self.lock().settings.clicker.mode == ClickMode::Hold;
                        if hold {
                            self.start_clicker()
                        } else {
                            self.toggle_clicker()
                        }
                    }
                    Some(HotkeyFor::Flow(id)) => self.toggle_flow(&id),
                    None => {}
                }
            }
            service::Event::StopAll => self.stop_all(),
            service::Event::OpenApp => {
                win::show_main_window(true);
                self.request(Request::Show);
            }
            service::Event::Exit => self.request(Request::Exit),
            service::Event::Args(args) => self.on_args(&args),
            service::Event::ClipboardChanged => self.on_clipboard(),
            service::Event::Tick => self.on_tick(),
        }
    }

    /// Command line: `--run "Flow name"`, flow files to import, or nothing (show the window).
    pub fn on_args(&self, args: &[String]) {
        let mut files = Vec::new();
        let mut handled = false;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--run" => {
                    handled = true;
                    let name = args.next().cloned().unwrap_or_default();
                    let id = {
                        let inner = self.lock();
                        inner
                            .flows
                            .iter()
                            .find(|f| f.id == name || f.name.eq_ignore_ascii_case(&name))
                            .map(|f| f.id.clone())
                    };
                    match id {
                        Some(id) => self.start_flow(&id, false),
                        None => self.log(
                            None,
                            None,
                            Level::Problem,
                            format!("There is no flow called \"{name}\""),
                        ),
                    }
                }
                "--stop" => {
                    handled = true;
                    self.stop_all();
                }
                "--minimized" | "--takeover" => handled = true,
                file if file.to_lowercase().ends_with(".rustyflow") => files.push(file.into()),
                _ => {}
            }
        }
        if !files.is_empty() {
            self.request(Request::Import(files));
        } else if handled {
            return;
        }
        win::show_main_window(true);
        self.request(Request::Show);
    }

    fn on_clipboard(&self) {
        let ids = self.triggered(|when| matches!(when, When::ClipboardChanges));
        if ids.is_empty() {
            return;
        }
        // Programs often announce the same copy several times.
        let text = win::clipboard::get().unwrap_or_default();
        {
            let mut inner = self.lock();
            if text.is_empty() || inner.last_clipboard.as_ref() == Some(&text) {
                return;
            }
            // A flow that copies something itself must not trigger the next one in a loop.
            let busy = inner.runs.values().any(|run| run.running());
            inner.last_clipboard = Some(text);
            if busy {
                return;
            }
        }
        for (id, _) in ids {
            self.start_flow(&id, false);
        }
    }

    /// Flows with an active trigger of this kind, and the trigger's index.
    fn triggered(&self, wanted: impl Fn(&When) -> bool) -> Vec<(String, usize)> {
        let inner = self.lock();
        inner
            .flows
            .iter()
            .flat_map(|flow| {
                flow.triggers
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| t.on && wanted(&t.when))
                    .map(|(i, _)| (flow.id.clone(), i))
            })
            .collect()
    }

    fn on_tick(&self) {
        let first = !std::mem::replace(&mut self.lock().started, true);
        let mut start: Vec<String> = Vec::new();
        if first {
            start.extend(
                self.triggered(|w| matches!(w, When::AppStarts))
                    .into_iter()
                    .map(|t| t.0),
            );
        }

        let (weekday, hour, minute, _) = local_clock();
        let daily = self.triggered(|w| match w {
            When::Daily {
                hour: h,
                minute: m,
                days,
            } => {
                (u16::from(*h), u16::from(*m)) == (hour, minute) && days & (1 << (weekday - 1)) != 0
            }
            _ => false,
        });
        let every = self.triggered(|w| matches!(w, When::Every { .. }));
        let wants_windows = !self
            .triggered(|w| matches!(w, When::WindowOpens { .. }))
            .is_empty();
        let windows = wants_windows.then(win::host::list_windows);
        {
            let mut inner = self.lock();
            if inner
                .fired_minute
                .as_ref()
                .is_none_or(|(h, m, _)| (*h, *m) != (hour, minute))
            {
                // Starting the program within that very minute does not count as "on time".
                let already = if first {
                    daily.iter().cloned().collect()
                } else {
                    HashSet::new()
                };
                inner.fired_minute = Some((hour, minute, already));
            }
            let (_, _, fired) = inner.fired_minute.as_mut().expect("just set");
            start.extend(
                daily
                    .into_iter()
                    .filter(|key| fired.insert(key.clone()))
                    .map(|t| t.0),
            );

            for key in every {
                let Some(When::Every { minutes }) = inner
                    .flows
                    .iter()
                    .find(|f| f.id == key.0)
                    .and_then(|f| f.triggers.get(key.1))
                    .map(|t| t.when.clone())
                else {
                    continue;
                };
                // The first run comes after the first interval, not right away.
                let last = *inner.fired.entry(key.clone()).or_insert_with(Instant::now);
                if last.elapsed().as_secs_f64() >= (minutes * 60.0).max(1.0) {
                    inner.fired.insert(key.clone(), Instant::now());
                    start.push(key.0);
                }
            }

            if let Some(windows) = windows {
                let now: HashSet<isize> = windows.iter().map(|w| w.id).collect();
                let before = inner.windows.replace(now);
                if let Some(before) = before {
                    for window in windows.iter().filter(|w| !before.contains(&w.id)) {
                        for flow in &inner.flows {
                            if flow.triggers.iter().any(|t| {
                                t.on && matches!(&t.when, When::WindowOpens { title } if window.matches(title))
                            }) {
                                start.push(flow.id.clone());
                            }
                        }
                    }
                }
            } else {
                inner.windows = None;
            }
        }
        for id in start {
            self.start_flow(&id, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{Action, Step, Trigger};

    #[test]
    fn interval_and_command_line_triggers() {
        let settings = Settings {
            hide_while_running: false,
            show_status: false,
            ..Settings::default()
        };
        let runtime = Runtime::new(settings, || {});
        let mut flow = Flow::new("Tick");
        flow.steps = vec![Step::new(Action::Set {
            var: "x".into(),
            value: "1".into(),
            calc: true,
        })];
        flow.triggers = vec![
            Trigger {
                on: true,
                when: When::Every {
                    minutes: 1.0 / 60.0,
                },
            },
            Trigger {
                on: false,
                when: When::AppStarts,
            },
        ];
        let id = flow.id.clone();
        runtime.set_flows(vec![Arc::new(flow.clone())]);
        runtime.on_tick();
        assert!(
            runtime.run_of(&id).is_none(),
            "not right away, and not from a disabled trigger"
        );
        std::thread::sleep(std::time::Duration::from_millis(1050));
        runtime.on_tick();
        let first = runtime.run_of(&id).expect("the interval passed");

        let wait = |run: &RunState| {
            for _ in 0..200 {
                if !run.running() {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("still running");
        };
        wait(&first);
        assert_eq!(first.outcome(), Some(Outcome::Finished(String::new())));
        runtime.on_args(&["--run".into(), "tick".into()]);
        let second = runtime.run_of(&id).unwrap();
        assert!(!Arc::ptr_eq(&first, &second));
        wait(&second);

        // A flow with a mistake is refused with an explanation.
        flow.steps.push(Step::new(Action::Break));
        runtime.update_flow(Arc::new(flow));
        runtime.start_flow(&id, true);
        let Some(Outcome::Failed {
            step: Some(_),
            message,
        }) = runtime.run_of(&id).unwrap().outcome()
        else {
            panic!()
        };
        assert!(message.contains("inside a loop"));
        assert!(runtime.with_log(|log, _| log.back().unwrap().text.contains("Cannot start")));
    }
}
