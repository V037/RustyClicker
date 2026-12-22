//! Settings and flows on disk.
//!
//! Everything lives in one folder: `settings.json` and one file per flow in `flows`. That
//! folder is `RustyClicker Data` next to the program if it exists (portable use), else
//! `%APPDATA%\RustyClicker\v2`. `RUSTYCLICKER_HOME` overrides both.

use crate::{
    flow::{Flow, import_v1},
    keys::Combo,
    run::{ClickWhat, ClickerConfig},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::Duration,
};

pub const FLOW_EXTENSION: &str = "rustyflow";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Rust,
    Blue,
    Green,
    Violet,
    Gold,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub dark: bool,
    pub accent: Accent,
    pub always_on_top: bool,
    /// Closing the window keeps the program in the tray, so triggers still work.
    pub close_to_tray: bool,
    /// Get the window out of the way while a flow runs.
    pub hide_while_running: bool,
    /// The pill at the top of the screen.
    pub show_status: bool,
    pub corner_stop: bool,
    pub match_threads: usize,
    pub stop_key: Combo,
    pub record_key: Combo,
    pub clicker: ClickerConfig,
    pub record_pictures: bool,
    pub record_timing: bool,
    /// Id of the flow that was open last; empty = the quick clicker.
    pub open_flow: String,
    pub sidebar_order: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: true,
            accent: Accent::default(),
            always_on_top: false,
            close_to_tray: true,
            hide_while_running: true,
            show_status: true,
            corner_stop: true,
            match_threads: std::thread::available_parallelism().map_or(2, |n| match n.get() {
                0..=2 => 1,
                3..=5 => 2,
                6..=11 => 4,
                _ => 8,
            }),
            stop_key: Combo::key(0x77),   // F8
            record_key: Combo::key(0x78), // F9
            clicker: ClickerConfig::default(),
            record_pictures: false,
            record_timing: true,
            open_flow: String::new(),
            sidebar_order: Vec::new(),
        }
    }
}

impl Settings {
    fn normalize(&mut self) {
        self.clicker.normalize();
        if ![1, 2, 4, 8].contains(&self.match_threads) {
            self.match_threads = Self::default().match_threads;
        }
    }

    /// Takes over what a 1.x settings file says.
    fn adopt_v1(&mut self, old: &serde_json::Value) {
        use crate::flow::Button;
        let general = &old["general"];
        self.dark = general["theme"] != "light";
        self.accent = match general["theme"].as_str() {
            Some("blue") => Accent::Blue,
            Some("green") => Accent::Green,
            Some("purple") => Accent::Violet,
            _ => Accent::Rust,
        };
        self.always_on_top = general["always_on_top"] == true;
        let key = |name: &str| general[name].as_u64().map(|vk| Combo::key(vk as u16));
        if let Some(start) = key("start_hotkey") {
            self.clicker.hotkey = start;
        }
        if let Some(stop) = key("stop_hotkey") {
            self.stop_key = stop;
        }
        let classic = &old["classic"];
        let part = |name: &str| classic[name].as_f64().unwrap_or(0.0);
        if classic.is_object() {
            self.clicker.interval_ms =
                part("hours") * 3.6e6 + part("mins") * 6e4 + part("secs") * 1e3 + part("millis");
            if classic["random_offset_enabled"] == true {
                self.clicker.jitter_ms = part("random_offset_ms");
            }
            self.clicker.what = ClickWhat::Mouse {
                button: match classic["button"].as_str() {
                    Some("right") => Button::Right,
                    Some("middle") => Button::Middle,
                    _ => Button::Left,
                },
                double: classic["click_type"] == "double",
            };
            if classic["repeat_mode"] == "count" {
                self.clicker.limit = part("repeat_count") as u64;
            }
            if classic["location_mode"] == "pick" {
                self.clicker.at = Some((part("pick_x") as i32, part("pick_y") as i32));
            }
        }
        self.normalize();
    }
}

#[derive(Clone)]
pub struct Store {
    pub folder: PathBuf,
}

pub struct Loaded {
    pub settings: Settings,
    pub flows: Vec<Flow>,
    /// Things the user should know.
    pub notes: Vec<String>,
}

fn choose_folder() -> PathBuf {
    if let Some(home) = std::env::var_os("RUSTYCLICKER_HOME") {
        return home.into();
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(portable) = exe.parent().map(|dir| dir.join("RustyClicker Data"))
        && portable.is_dir()
    {
        return portable;
    }
    let base = std::env::var_os("APPDATA").map_or_else(std::env::temp_dir, PathBuf::from);
    base.join("RustyClicker").join("v2")
}

/// Writes next to the file first, so a crash never leaves half a file.
fn write_safely(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let explain = |e: std::io::Error| format!("Could not save {}: {e}", path.display());
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(explain)?;
    }
    let temporary = path.with_extension("tmp");
    let mut file = fs::File::create(&temporary).map_err(explain)?;
    file.write_all(bytes).map_err(explain)?;
    file.sync_all().map_err(explain)?;
    drop(file);
    fs::rename(&temporary, path).map_err(explain)
}

impl Store {
    pub fn open() -> Self {
        Self {
            folder: choose_folder(),
        }
    }

    /// Distinguishes instances working on different folders.
    pub fn instance(&self) -> String {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for byte in self.folder.to_string_lossy().to_lowercase().bytes() {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
        format!("{hash:016x}")
    }

    fn settings_path(&self) -> PathBuf {
        self.folder.join("settings.json")
    }

    fn flow_path(&self, id: &str) -> PathBuf {
        // Ids come from files too; keep them from pointing elsewhere.
        let safe: String = id
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(40)
            .collect();
        self.folder
            .join("flows")
            .join(format!("{safe}.{FLOW_EXTENSION}"))
    }

    pub fn load(&self, v1_settings: Option<&Path>) -> Loaded {
        let mut loaded = Loaded {
            settings: Settings::default(),
            flows: Vec::new(),
            notes: Vec::new(),
        };
        let path = self.settings_path();
        match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Settings>(&bytes) {
                Ok(mut settings) => {
                    settings.normalize();
                    loaded.settings = settings;
                }
                Err(_) => {
                    let backup = path.with_extension("damaged.json");
                    let _ = fs::rename(&path, &backup);
                    loaded.notes.push(format!(
                        "The settings file was damaged. It was kept as {} and the settings start fresh.",
                        backup.display()
                    ));
                }
            },
            Err(_) => self.first_start(v1_settings, &mut loaded),
        }

        for entry in fs::read_dir(self.folder.join("flows"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != FLOW_EXTENSION) {
                continue;
            }
            let flow = fs::read(&path)
                .map_err(|e| e.to_string())
                .and_then(|b| Flow::from_json(&b));
            match flow {
                Ok(flow) if loaded.flows.iter().any(|f| f.id == flow.id) => {}
                Ok(flow) => loaded.flows.push(flow),
                Err(e) => loaded
                    .notes
                    .push(format!("{} was skipped. {e}", path.display())),
            }
        }
        let order = &loaded.settings.sidebar_order;
        loaded.flows.sort_by_key(|flow| {
            (
                order
                    .iter()
                    .position(|id| *id == flow.id)
                    .unwrap_or(usize::MAX),
                flow.name.to_lowercase(),
            )
        });
        loaded
    }

    /// Brings settings and programs of 1.x along. Its own file is left untouched.
    fn first_start(&self, v1_settings: Option<&Path>, loaded: &mut Loaded) {
        let Some(old) = v1_settings
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        else {
            return;
        };
        loaded.settings.adopt_v1(&old);
        let load_png = |path: &str| {
            let image = image::open(path).ok()?;
            let mut png = std::io::Cursor::new(Vec::new());
            image.write_to(&mut png, image::ImageFormat::Png).ok()?;
            Some(png.into_inner())
        };
        let flows = import_v1(&old, &load_png);
        loaded.notes.push(match flows.len() {
            0 => "Your settings from version 1 were taken over.".to_owned(),
            n => format!(
                "Your settings and {n} automation{} from version 1 were taken over.",
                if n == 1 { "" } else { "s" }
            ),
        });
        for flow in &flows {
            if let Err(e) = self.save_flow(flow) {
                loaded.notes.push(e);
                loaded.flows.push(flow.clone());
            }
        }
        if let Err(e) = self.save_settings(&loaded.settings) {
            loaded.notes.push(e);
        }
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(settings).expect("settings always serialize");
        write_safely(&self.settings_path(), &json)
    }

    pub fn save_flow(&self, flow: &Flow) -> Result<(), String> {
        write_safely(&self.flow_path(&flow.id), &flow.to_json())
    }

    /// Moves the file to `flows\deleted`, so a mistake can be undone by hand.
    pub fn delete_flow(&self, id: &str) -> Result<(), String> {
        let path = self.flow_path(id);
        if !path.exists() {
            return Ok(());
        }
        let bin = self.folder.join("flows").join("deleted");
        let explain = |e: std::io::Error| format!("Could not delete the flow: {e}");
        fs::create_dir_all(&bin).map_err(explain)?;
        fs::rename(&path, bin.join(path.file_name().unwrap_or_default())).map_err(explain)
    }
}

enum Job {
    Settings(Box<Settings>),
    Flow(Arc<Flow>),
    Delete(String),
    /// Answers once everything before it is done.
    Flush(mpsc::Sender<()>),
}

/// Something that could not be saved: which flow (if it was one) and why.
pub type SaveProblem = (Option<String>, String);

/// Saves on its own thread. A busy disk can take seconds for the smallest file, and the
/// window must not stand still meanwhile.
pub struct Saver {
    jobs: mpsc::Sender<Job>,
    problems: mpsc::Receiver<SaveProblem>,
}

impl Saver {
    /// `wake` is called when there is a problem to show.
    pub fn new(store: Store, wake: impl Fn() + Send + 'static) -> Self {
        let (jobs, inbox) = mpsc::channel();
        let (report, problems) = mpsc::channel();
        std::thread::Builder::new()
            .name("saving".to_owned())
            .spawn(move || {
                for job in inbox {
                    let (flow, result) = match job {
                        Job::Settings(settings) => (None, store.save_settings(&settings)),
                        Job::Flow(flow) => (Some(flow.id.clone()), store.save_flow(&flow)),
                        Job::Delete(id) => (None, store.delete_flow(&id)),
                        Job::Flush(done) => {
                            let _ = done.send(());
                            continue;
                        }
                    };
                    if let Err(problem) = result {
                        let _ = report.send((flow, problem));
                        wake();
                    }
                }
            })
            .expect("a thread for saving");
        Self { jobs, problems }
    }

    pub fn settings(&self, settings: Settings) {
        let _ = self.jobs.send(Job::Settings(Box::new(settings)));
    }

    pub fn flow(&self, flow: Arc<Flow>) {
        let _ = self.jobs.send(Job::Flow(flow));
    }

    pub fn delete_flow(&self, id: &str) {
        let _ = self.jobs.send(Job::Delete(id.to_owned()));
    }

    pub fn problem(&self) -> Option<SaveProblem> {
        self.problems.try_recv().ok()
    }

    /// Waits until everything is on the disk; for the moment before the program ends.
    pub fn flush(&self) {
        let (done, wait) = mpsc::channel();
        if self.jobs.send(Job::Flush(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(20));
        }
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        self.flush();
    }
}

/// Where 1.x keeps its settings.
pub fn v1_settings_path() -> Option<PathBuf> {
    // A folder chosen by hand starts clean.
    if std::env::var_os("RUSTYCLICKER_HOME").is_some() {
        return std::env::var_os("RUSTYCLICKER_V1").map(PathBuf::from);
    }
    ["APPDATA", "LOCALAPPDATA"].iter().find_map(|base| {
        let path = PathBuf::from(std::env::var_os(base)?)
            .join("RustyClicker")
            .join("rusty_clicker.json");
        path.is_file().then_some(path)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::{Action, TEMPLATES};

    #[test]
    fn saving_in_the_background_keeps_its_order_and_reports_problems() {
        let folder = std::env::temp_dir().join(format!("rusty-saver-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let store = Store {
            folder: folder.clone(),
        };
        let flow = |name: &str| {
            let mut flow = Flow::new(name);
            flow.id = "abc".to_owned();
            Arc::new(flow)
        };
        let saver = Saver::new(store.clone(), || {});
        saver.settings(Settings::default());
        for i in 0..5 {
            saver.flow(flow(&format!("version {i}")));
        }
        saver.flush();
        let saved = fs::read(store.flow_path("abc")).unwrap();
        assert_eq!(Flow::from_json(&saved).unwrap().name, "version 4");
        assert!(store.settings_path().is_file());
        saver.delete_flow("abc");
        saver.flush();
        assert!(!store.flow_path("abc").exists());
        assert!(saver.problem().is_none());

        // A file where the folder should be: nothing can be saved there.
        let blocked = Saver::new(
            Store {
                folder: store.settings_path(),
            },
            || {},
        );
        blocked.flow(flow("lost"));
        blocked.flush();
        assert_eq!(blocked.problem().unwrap().0.as_deref(), Some("abc"));
        fs::remove_dir_all(&folder).unwrap();
    }

    struct Temp(Store);
    impl Temp {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("rusty_store_{name}_{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            Self(Store { folder })
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.folder);
        }
    }

    #[test]
    fn everything_survives_a_restart() {
        let temp = Temp::new("restart");
        let store = &temp.0;
        let mut settings = Settings {
            accent: Accent::Gold,
            ..Settings::default()
        };
        settings.clicker.what = ClickWhat::Key(Combo::parse("Ctrl+E").unwrap());
        let flows: Vec<Flow> = TEMPLATES.iter().map(|t| (t.build)()).collect();
        settings.sidebar_order = flows.iter().rev().map(|f| f.id.clone()).collect();
        store.save_settings(&settings).unwrap();
        flows.iter().for_each(|f| store.save_flow(f).unwrap());

        let loaded = store.load(None);
        assert_eq!(loaded.settings, settings);
        assert_eq!(loaded.notes, Vec::<String>::new());
        let names: Vec<_> = loaded.flows.iter().map(|f| &f.name).collect();
        let expected: Vec<_> = flows.iter().rev().map(|f| &f.name).collect();
        assert_eq!(names, expected);

        store.delete_flow(&flows[0].id).unwrap();
        assert_eq!(store.load(None).flows.len(), flows.len() - 1);
        assert!(
            store
                .folder
                .join("flows/deleted")
                .read_dir()
                .unwrap()
                .count()
                == 1
        );
    }

    #[test]
    fn damaged_files_are_reported_not_fatal() {
        let temp = Temp::new("damaged");
        let store = &temp.0;
        fs::create_dir_all(store.folder.join("flows")).unwrap();
        fs::write(store.settings_path(), "{ nope").unwrap();
        fs::write(store.folder.join("flows/x.rustyflow"), "[]").unwrap();
        let loaded = store.load(None);
        assert_eq!(loaded.settings, Settings::default());
        assert_eq!(loaded.notes.len(), 2);
        assert!(store.folder.join("settings.damaged.json").exists());
    }

    #[test]
    fn first_start_takes_over_version_1() {
        let temp = Temp::new("v1");
        fs::create_dir_all(&temp.0.folder).unwrap();
        let old = temp.0.folder.join("old.json");
        let picture = temp.0.folder.join("p.bmp");
        image::RgbaImage::from_pixel(9, 9, image::Rgba([1, 2, 3, 255]))
            .save(&picture)
            .unwrap();
        let json = serde_json::json!({
            "version": 2,
            "general": {"theme": "blue", "start_hotkey": 112, "stop_hotkey": 113},
            "classic": {"secs": 1, "millis": 5, "button": "right", "click_type": "double",
                "repeat_mode": "count", "repeat_count": 7, "location_mode": "current"},
            "image": {"image_paths": [picture, null], "click_delay_ms": 100}
        });
        fs::write(&old, json.to_string()).unwrap();
        let loaded = temp.0.load(Some(&old));
        let c = &loaded.settings.clicker;
        assert_eq!((c.interval_ms, c.limit, c.at), (1005.0, 7, None));
        assert_eq!(
            c.what,
            ClickWhat::Mouse {
                button: crate::flow::Button::Right,
                double: true
            }
        );
        assert_eq!(
            (c.hotkey.to_string(), loaded.settings.stop_key.to_string()),
            ("F1".into(), "F2".into())
        );
        assert_eq!(loaded.settings.accent, Accent::Blue);
        assert_eq!(loaded.flows.len(), 1);
        let Action::Repeat { body, .. } = &loaded.flows[0].steps[0].action else {
            panic!()
        };
        assert_eq!(body.len(), 2);
        // Only once: the second start uses the new files.
        assert_eq!(temp.0.load(Some(&old)).flows.len(), 1);
    }
}
