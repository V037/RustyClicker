//! The whole user configuration, in one place, independent of the GUI.
//!
//! `Config` is the single source of truth: the GUI reads and edits it directly and it
//! is saved as-is. Adding a setting means adding one field (with a default) to one
//! section here. Profiles, import/export and per-job settings can build on the same
//! type later.
//!
//! The file carries a `version`. Files from before versioning (a flat list of fields,
//! RustyClicker ≤ 1.3.x) are recognized and migrated automatically.

use crate::engine::ClassicSettings;
use crate::input::{ClickButton, ClickType};
use crate::matching::{
    DEFAULT_MATCH_THREADS, default_click_delay_ms, normalize_click_delay_ms,
    normalize_match_threads,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Current file format version.
pub const CONFIG_VERSION: u32 = 2;
/// Number of image slots available.
pub const MAX_IMAGE_COUNT: usize = 99;
/// Image slots shown by default.
pub const DEFAULT_IMAGE_COUNT: usize = 3;
/// Longest allowed classic-clicker interval (24 h), so a typo cannot hang a run forever.
pub const MAX_CLASSIC_INTERVAL_MS: u64 = 24 * 3_600_000;

pub const DEFAULT_START_HOTKEY: u32 = 0x70; // VK_F1
pub const DEFAULT_STOP_HOTKEY: u32 = 0x71; // VK_F2
pub const DEFAULT_CLOSE_HOTKEY: u32 = 0x72; // VK_F3

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Light,
    #[default]
    Dark,
    Blue,
    Green,
    Purple,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassicalRepeatMode {
    #[default]
    UntilStopped,
    Count,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassicalLocationMode {
    #[default]
    Current,
    Pick,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub general: GeneralConfig,
    pub classic: ClassicConfig,
    pub image: ImageConfig,
    /// The Logic Builder program, saved after every edit.
    pub logic: crate::logic::Program,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub theme: Theme,
    pub always_on_top: bool,
    /// Hide the window while a clicker runs.
    pub hide_when_active: bool,
    pub start_hotkey: u32,
    pub stop_hotkey: u32,
    pub close_hotkey: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClassicConfig {
    pub hours: u32,
    pub mins: u32,
    pub secs: u32,
    pub millis: u32,
    pub random_offset_enabled: bool,
    pub random_offset_ms: u32,
    pub button: ClickButton,
    pub click_type: ClickType,
    pub repeat_mode: ClassicalRepeatMode,
    pub repeat_count: u64,
    pub location_mode: ClassicalLocationMode,
    pub pick_x: i32,
    pub pick_y: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageConfig {
    /// One entry per slot (always `MAX_IMAGE_COUNT` long after `normalize`).
    pub image_paths: Vec<Option<PathBuf>>,
    /// How many slots are in use.
    pub slot_count: usize,
    /// Pause after each successful click.
    pub click_delay_ms: u64,
    pub match_threads: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            general: GeneralConfig::default(),
            classic: ClassicConfig::default(),
            image: ImageConfig::default(),
            logic: crate::logic::Program::default(),
        }
    }
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            always_on_top: false,
            hide_when_active: false,
            start_hotkey: DEFAULT_START_HOTKEY,
            stop_hotkey: DEFAULT_STOP_HOTKEY,
            close_hotkey: DEFAULT_CLOSE_HOTKEY,
        }
    }
}

impl Default for ClassicConfig {
    fn default() -> Self {
        Self {
            hours: 0,
            mins: 0,
            secs: 0,
            millis: 100,
            random_offset_enabled: false,
            random_offset_ms: 40,
            button: ClickButton::default(),
            click_type: ClickType::default(),
            repeat_mode: ClassicalRepeatMode::default(),
            repeat_count: 1,
            location_mode: ClassicalLocationMode::default(),
            pick_x: 0,
            pick_y: 0,
        }
    }
}

impl Default for ImageConfig {
    fn default() -> Self {
        Self {
            image_paths: vec![None; MAX_IMAGE_COUNT],
            slot_count: DEFAULT_IMAGE_COUNT,
            click_delay_ms: default_click_delay_ms(),
            match_threads: DEFAULT_MATCH_THREADS,
        }
    }
}

impl ClassicConfig {
    /// The click interval in milliseconds (hours + minutes + seconds + milliseconds).
    pub fn interval_ms(&self) -> u64 {
        (u64::from(self.hours) * 3_600_000
            + u64::from(self.mins) * 60_000
            + u64::from(self.secs) * 1_000
            + u64::from(self.millis))
        .min(MAX_CLASSIC_INTERVAL_MS)
    }

    /// Splits a millisecond interval into the four fields.
    pub fn set_interval_ms(&mut self, interval: u64) {
        let interval = interval.min(MAX_CLASSIC_INTERVAL_MS);
        self.hours = (interval / 3_600_000) as u32;
        self.mins = (interval / 60_000 % 60) as u32;
        self.secs = (interval / 1_000 % 60) as u32;
        self.millis = (interval % 1_000) as u32;
    }

    /// What the classic clicker job needs to run.
    pub fn to_settings(&self) -> ClassicSettings {
        ClassicSettings {
            delay_ms: self.interval_ms(),
            random_offset_ms: if self.random_offset_enabled {
                u64::from(self.random_offset_ms)
            } else {
                0
            },
            button: self.button,
            click_type: self.click_type,
            repeat_limit: match self.repeat_mode {
                ClassicalRepeatMode::UntilStopped => 0,
                ClassicalRepeatMode::Count => self.repeat_count.max(1),
            },
            target_pos: match self.location_mode {
                ClassicalLocationMode::Current => None,
                ClassicalLocationMode::Pick => Some((self.pick_x, self.pick_y)),
            },
        }
    }
}

impl ImageConfig {
    /// Paths of the slots in use, in order, without empty slots or duplicates.
    pub fn active_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = Vec::new();
        for path in self.image_paths[..self.slot_count].iter().flatten() {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        paths
    }

    pub fn loaded_count(&self) -> usize {
        self.image_paths[..self.slot_count]
            .iter()
            .filter(|path| path.is_some())
            .count()
    }
}

impl Config {
    /// Brings every value into its valid range. Run after loading or editing by hand.
    pub fn normalize(&mut self) {
        self.version = CONFIG_VERSION;
        self.logic.normalize();
        let image = &mut self.image;
        image.image_paths.resize(MAX_IMAGE_COUNT, None);
        image.slot_count = image.slot_count.clamp(1, MAX_IMAGE_COUNT);
        image.click_delay_ms = normalize_click_delay_ms(image.click_delay_ms);
        image.match_threads = normalize_match_threads(image.match_threads);
        let general = &mut self.general;
        for (key, default) in [
            (&mut general.start_hotkey, DEFAULT_START_HOTKEY),
            (&mut general.stop_hotkey, DEFAULT_STOP_HOTKEY),
            (&mut general.close_hotkey, DEFAULT_CLOSE_HOTKEY),
        ] {
            if *key == 0 || *key > 0xFE {
                *key = default;
            }
        }
        let interval = self.classic.interval_ms();
        self.classic.set_interval_ms(interval);
    }

    /// Forgets image paths whose file no longer exists. Returns true if any were cleared.
    pub fn clear_missing_images(&mut self) -> bool {
        let mut cleared = false;
        for slot in &mut self.image.image_paths {
            if slot.as_ref().is_some_and(|path| !path.is_file()) {
                *slot = None;
                cleared = true;
            }
        }
        cleared
    }

    /// Parses a config file, migrating the pre-versioning format.
    /// Returns the config and whether it was migrated (and should be re-saved).
    pub fn from_json(bytes: &[u8]) -> Result<(Self, bool), String> {
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|e| format!("not valid JSON: {e}"))?;
        let versioned = value.get("version").is_some();
        let mut config = if versioned {
            serde_json::from_value::<Config>(value).map_err(|e| e.to_string())?
        } else {
            let has_split_interval = value.get("classical_millis").is_some();
            let legacy: LegacyPreferences =
                serde_json::from_value(value).map_err(|e| e.to_string())?;
            legacy.into_config(has_split_interval)
        };
        config.normalize();
        Ok((config, !versioned))
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).expect("config always serializes")
    }
}

/// Where the config lives: `%APPDATA%\RustyClicker\rusty_clicker.json`
/// (falling back to `%LOCALAPPDATA%`).
pub fn default_config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(|dir| {
            PathBuf::from(dir)
                .join("RustyClicker")
                .join("rusty_clicker.json")
        })
}

/// Result of loading the config from disk.
#[derive(Debug, Default)]
pub struct LoadOutcome {
    pub config: Config,
    /// Problems worth telling the user about (the app still starts with defaults).
    pub warnings: Vec<String>,
    /// The file should be written back (migrated or cleaned up).
    pub needs_save: bool,
}

/// Loads the config from `path`. Falls back to the oldest location
/// (`image_clicker_preferences.json` next to the executable) and to defaults.
pub fn load(path: Option<&Path>) -> LoadOutcome {
    let mut outcome = LoadOutcome::default();
    outcome.config.normalize();
    let Some(path) = path else {
        outcome
            .warnings
            .push("Could not find a Windows app-data folder for saving preferences.".to_owned());
        return outcome;
    };
    let (bytes, from_legacy_location) = match fs::read(path) {
        Ok(bytes) => (bytes, false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let legacy = std::env::current_exe()
                .ok()
                .and_then(|exe| Some(exe.parent()?.join("image_clicker_preferences.json")));
            match legacy.map(fs::read) {
                Some(Ok(bytes)) => (bytes, true),
                _ => return outcome,
            }
        }
        Err(error) => {
            outcome
                .warnings
                .push(format!("Could not read saved preferences: {error}"));
            return outcome;
        }
    };
    match Config::from_json(&bytes) {
        Ok((config, migrated)) => {
            outcome.config = config;
            outcome.needs_save = migrated || from_legacy_location;
        }
        Err(error) => {
            outcome.warnings.push(format!(
                "Could not load saved preferences ({error}); using defaults."
            ));
            return outcome;
        }
    }
    if outcome.config.clear_missing_images() {
        outcome
            .warnings
            .push("Some saved image files could not be found and were cleared.".to_owned());
        outcome.needs_save = true;
    }
    outcome
}

/// Saves the config, replacing the file atomically so a crash mid-write cannot
/// leave a truncated file behind.
pub fn save(config: &Config, path: &Path) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|e| format!("Could not create preferences folder {}: {e}", dir.display()))?;
    }
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, config.to_json())
        .and_then(|()| fs::rename(&temp, path))
        .map_err(|e| format!("Could not save preferences to {}: {e}", path.display()))
}

/// The flat, unversioned format used by RustyClicker ≤ 1.3.x. Only read, never written.
#[derive(Deserialize)]
#[serde(default)]
pub(crate) struct LegacyPreferences {
    pub(crate) image_paths: Vec<Option<String>>,
    pub(crate) always_on_top: bool,
    pub(crate) click_delay_ms: u64,
    pub(crate) match_threads: usize,
    pub(crate) theme: Theme,
    pub(crate) image_count: usize,
    pub(crate) classical_delay_ms: u64,
    pub(crate) classical_button: ClickButton,
    pub(crate) classical_hours: u32,
    pub(crate) classical_mins: u32,
    pub(crate) classical_secs: u32,
    pub(crate) classical_millis: u32,
    pub(crate) classical_random_offset_enabled: bool,
    pub(crate) classical_random_offset_ms: u32,
    pub(crate) classical_click_type: ClickType,
    pub(crate) classical_repeat_mode: ClassicalRepeatMode,
    pub(crate) classical_repeat_count: u64,
    pub(crate) classical_location_mode: ClassicalLocationMode,
    pub(crate) classical_pick_x: i32,
    pub(crate) classical_pick_y: i32,
    pub(crate) start_hotkey: u32,
    pub(crate) stop_hotkey: u32,
    pub(crate) close_hotkey: u32,
    pub(crate) hide_when_active: bool,
}

impl Default for LegacyPreferences {
    fn default() -> Self {
        let config = Config::default();
        Self {
            image_paths: Vec::new(),
            always_on_top: false,
            click_delay_ms: config.image.click_delay_ms,
            match_threads: config.image.match_threads,
            theme: Theme::default(),
            image_count: DEFAULT_IMAGE_COUNT,
            classical_delay_ms: 100,
            classical_button: ClickButton::default(),
            classical_hours: 0,
            classical_mins: 0,
            classical_secs: 0,
            classical_millis: config.classic.millis,
            classical_random_offset_enabled: false,
            classical_random_offset_ms: config.classic.random_offset_ms,
            classical_click_type: ClickType::default(),
            classical_repeat_mode: ClassicalRepeatMode::default(),
            classical_repeat_count: config.classic.repeat_count,
            classical_location_mode: ClassicalLocationMode::default(),
            classical_pick_x: 0,
            classical_pick_y: 0,
            start_hotkey: DEFAULT_START_HOTKEY,
            stop_hotkey: DEFAULT_STOP_HOTKEY,
            close_hotkey: DEFAULT_CLOSE_HOTKEY,
            hide_when_active: false,
        }
    }
}

impl LegacyPreferences {
    /// `has_split_interval`: the file had the hours/mins/secs/millis fields. Older files
    /// only stored `classical_delay_ms`; rebuild the split fields from it instead of
    /// silently falling back to the default interval.
    fn into_config(self, has_split_interval: bool) -> Config {
        let mut classic = ClassicConfig {
            hours: self.classical_hours,
            mins: self.classical_mins,
            secs: self.classical_secs,
            millis: self.classical_millis,
            random_offset_enabled: self.classical_random_offset_enabled,
            random_offset_ms: self.classical_random_offset_ms,
            button: self.classical_button,
            click_type: self.classical_click_type,
            repeat_mode: self.classical_repeat_mode,
            repeat_count: self.classical_repeat_count,
            location_mode: self.classical_location_mode,
            pick_x: self.classical_pick_x,
            pick_y: self.classical_pick_y,
        };
        if !has_split_interval {
            classic.set_interval_ms(self.classical_delay_ms);
        }
        Config {
            version: CONFIG_VERSION,
            general: GeneralConfig {
                theme: self.theme,
                always_on_top: self.always_on_top,
                hide_when_active: self.hide_when_active,
                start_hotkey: self.start_hotkey,
                stop_hotkey: self.stop_hotkey,
                close_hotkey: self.close_hotkey,
            },
            classic,
            logic: crate::logic::Program::default(),
            image: ImageConfig {
                image_paths: self
                    .image_paths
                    .into_iter()
                    .map(|path| path.map(PathBuf::from))
                    .collect(),
                slot_count: self.image_count,
                click_delay_ms: self.click_delay_ms,
                match_threads: self.match_threads,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip() {
        let config = Config::default();
        let (decoded, migrated) = Config::from_json(&config.to_json()).unwrap();
        assert!(!migrated);
        let mut expected = config;
        expected.normalize();
        assert_eq!(decoded, expected);
    }

    #[test]
    fn edited_config_round_trips() {
        let mut config = Config::default();
        config.general.theme = Theme::Purple;
        config.general.start_hotkey = 0x75;
        config.classic.set_interval_ms(3_723_004);
        config.classic.button = ClickButton::Middle;
        config.classic.location_mode = ClassicalLocationMode::Pick;
        config.classic.pick_x = -1200;
        config.image.slot_count = 7;
        config.image.image_paths[6] = Some(PathBuf::from(r"C:\targets\ok.png"));
        let (decoded, _) = Config::from_json(&config.to_json()).unwrap();
        assert_eq!(decoded, config);
        assert_eq!(decoded.classic.interval_ms(), 3_723_004);
        assert_eq!(
            (
                decoded.classic.hours,
                decoded.classic.mins,
                decoded.classic.secs,
                decoded.classic.millis
            ),
            (1, 2, 3, 4)
        );
    }

    #[test]
    fn migrates_flat_v1_3_file() {
        let legacy = br#"{
            "image_paths": ["C:\\a.png", null, "C:\\b.png"],
            "always_on_top": true,
            "click_delay_ms": 250,
            "match_threads": 4,
            "theme": "green",
            "image_count": 5,
            "classical_button": "right",
            "classical_hours": 0, "classical_mins": 1, "classical_secs": 2, "classical_millis": 3,
            "classical_repeat_mode": "count",
            "classical_repeat_count": 9,
            "start_hotkey": 117,
            "hide_when_active": true
        }"#;
        let (config, migrated) = Config::from_json(legacy).unwrap();
        assert!(migrated);
        assert_eq!(config.version, CONFIG_VERSION);
        assert!(config.general.always_on_top && config.general.hide_when_active);
        assert_eq!(config.general.theme, Theme::Green);
        assert_eq!(config.general.start_hotkey, 117);
        assert_eq!(config.general.stop_hotkey, DEFAULT_STOP_HOTKEY);
        assert_eq!(config.image.click_delay_ms, 250);
        assert_eq!(config.image.match_threads, 4);
        assert_eq!(config.image.slot_count, 5);
        assert_eq!(config.image.image_paths.len(), MAX_IMAGE_COUNT);
        assert_eq!(
            config.image.image_paths[2],
            Some(PathBuf::from(r"C:\b.png"))
        );
        assert_eq!(config.classic.button, ClickButton::Right);
        assert_eq!(config.classic.interval_ms(), 62_003);
        assert_eq!(config.classic.to_settings().repeat_limit, 9);
    }

    #[test]
    fn migration_rebuilds_interval_from_old_delay_field() {
        // Files older than the h/m/s/ms fields only had classical_delay_ms; it used to
        // be ignored on load, silently resetting the interval to the default.
        let (config, _) = Config::from_json(br#"{"classical_delay_ms": 1500}"#).unwrap();
        assert_eq!(config.classic.interval_ms(), 1500);
        assert_eq!((config.classic.secs, config.classic.millis), (1, 500));
    }

    #[test]
    fn normalize_clamps_out_of_range_values() {
        let (config, _) = Config::from_json(
            br#"{"version": 2, "image": {"slot_count": 500, "click_delay_ms": 0, "match_threads": 3},
                 "general": {"start_hotkey": 0}, "classic": {"hours": 99999}}"#,
        )
        .unwrap();
        assert_eq!(config.image.slot_count, MAX_IMAGE_COUNT);
        assert_eq!(config.image.click_delay_ms, default_click_delay_ms());
        assert_eq!(config.image.match_threads, DEFAULT_MATCH_THREADS);
        assert_eq!(config.general.start_hotkey, DEFAULT_START_HOTKEY);
        assert_eq!(config.classic.interval_ms(), MAX_CLASSIC_INTERVAL_MS);
    }

    #[test]
    fn unknown_fields_and_sections_are_ignored() {
        // A newer app version may add settings; an older one must still load the file.
        let (config, _) = Config::from_json(
            br#"{"version": 3, "profiles": [], "general": {"theme": "blue", "future": 1}}"#,
        )
        .unwrap();
        assert_eq!(config.general.theme, Theme::Blue);
    }

    #[test]
    fn rejects_garbage() {
        assert!(Config::from_json(b"not json").is_err());
    }

    #[test]
    fn save_and_load_through_the_file_system() {
        let dir = std::env::temp_dir().join(format!("rusty-clicker-config-{}", std::process::id()));
        let path = dir.join("rusty_clicker.json");
        let mut config = Config::default();
        config.general.theme = Theme::Light;
        config.image.image_paths[0] = Some(dir.join("missing.png"));
        save(&config, &path).unwrap();
        let outcome = load(Some(&path));
        assert_eq!(outcome.config.general.theme, Theme::Light);
        assert_eq!(
            outcome.config.image.image_paths[0], None,
            "missing file cleared"
        );
        assert!(outcome.needs_save);
        assert_eq!(outcome.warnings.len(), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn active_paths_skips_empty_and_duplicate_slots() {
        let mut image = ImageConfig {
            slot_count: 4,
            ..ImageConfig::default()
        };
        image.image_paths[0] = Some("a.png".into());
        image.image_paths[1] = Some("a.png".into());
        image.image_paths[3] = Some("b.png".into());
        image.image_paths[5] = Some("unused.png".into());
        assert_eq!(
            image.active_paths(),
            vec![PathBuf::from("a.png"), PathBuf::from("b.png")]
        );
        assert_eq!(image.loaded_count(), 3);
    }
}
