//! Settings schema: defaults, validation, migration, and reading Slippi Launcher's settings.
//! Pure: file I/O lives in the app's settings service (`crates/app/src/services/settings.rs`).

use crate::types::SourceKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Bump when the stored shape changes, and add a step to [`migrate`].
pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub schema_version: u32,
    /// Folders scanned for replays (1.1, 1.2).
    pub replay_dirs: Vec<ReplayDir>,
    /// Slippi playback Dolphin executable; `None` = auto-detect (6.1).
    pub dolphin_path: Option<PathBuf>,
    /// Melee NTSC 1.02 ISO; `None` = auto-detect (6.1).
    pub iso_path: Option<PathBuf>,
    /// Command id → key chord, overriding the defaults (2.4), e.g. `"viewer.togglePlay": "Space"`.
    pub keybind_overrides: BTreeMap<String, String>,
    /// Where HQ renders go; `None` = the platform cache dir (6.2).
    pub render_cache_dir: Option<PathBuf>,
    pub events: EventThresholds,
    /// Event type ids (5.1 registry) a new viewer tab shows in its timeline (5.2); `None` = the
    /// registry's defaults.
    pub default_event_types: Option<Vec<String>>,
    /// Event type ids a new viewer tab pops up in the view as they happen (I.1); `None` = the
    /// app's defaults.
    pub default_popup_event_types: Option<Vec<String>>,
    /// Players the browser offers as one-click filters (1.3): connect codes (`ABCD#123`) or names.
    pub pinned_players: Vec<String>,
    /// The first-run setup window (8.2) was finished or closed; it isn't shown again. Missing in
    /// files from before 8.2, so those users see it once too.
    pub setup_done: bool,
    /// The HQ video's sound (I.1): volume in percent (0–100; more is read as 100) and whether
    /// it's muted. Files from before have neither: full volume, not muted.
    pub video_volume: u8,
    pub video_muted: bool,
    /// The view last switched to, which new tabs start in (11.2); `None` = 3D when there is a disc.
    pub viewer_view: Option<SourceKind>,
    /// The side panel's page last used (11.2).
    pub viewer_page: SidePage,
    /// The viewer's line of first tips was put away (11.2).
    pub viewer_tips_done: bool,
}

/// The pages of the viewer's side panel (11.2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SidePage {
    #[default]
    Mistakes,
    Events,
    Notes,
    Replay,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            replay_dirs: Vec::new(),
            dolphin_path: None,
            iso_path: None,
            keybind_overrides: BTreeMap::new(),
            render_cache_dir: None,
            events: EventThresholds::default(),
            default_event_types: None,
            default_popup_event_types: None,
            pinned_players: Vec::new(),
            setup_done: false,
            video_volume: 100,
            video_muted: false,
            viewer_view: None,
            viewer_page: SidePage::default(),
            viewer_tips_done: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayDir {
    pub path: PathBuf,
    #[serde(default = "default_true")]
    pub recursive: bool,
}

fn default_true() -> bool {
    true
}

impl ReplayDir {
    /// Whether replays in `path` are already found through this folder: the same folder, or a
    /// subfolder when this one is recursive. Compares path components, so trailing separators
    /// don't matter.
    pub fn covers(&self, path: &Path) -> bool {
        path == self.path || (self.recursive && path.starts_with(&self.path))
    }
}

/// What checking a replay folder on disk found (shown next to the folder in 1.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplayDirStatus {
    /// `replays` `.slp` files; `unreadable_subdirs` subfolders couldn't be listed and were skipped.
    Ok { replays: u64, unreadable_subdirs: u32 },
    /// The folder doesn't exist (deleted, renamed, or on a drive that isn't plugged in).
    Missing,
    /// The path exists but is a file.
    NotAFolder,
    /// The folder exists but can't be listed (e.g. no permission).
    Unreadable(String),
}

/// Why [`Settings::add_replay_dir`] refused a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddReplayDirError {
    Empty,
    /// Relative paths would depend on the working directory.
    NotAbsolute,
    /// Already listed, or inside a listed recursive folder (which one).
    AlreadyCovered(PathBuf),
}

impl std::fmt::Display for AddReplayDirError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "enter a folder path"),
            Self::NotAbsolute => write!(f, "enter a full path (starting at the drive or /)"),
            Self::AlreadyCovered(p) => write!(f, "already included through {}", p.display()),
        }
    }
}

/// Tunable thresholds for the event detectors (5.1) and event navigation (5.2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventThresholds {
    /// A punish is "long" with at least this many hits …
    pub long_punish_min_hits: u32,
    /// … or at least this much damage.
    pub long_punish_min_percent: f32,
    /// Clicking an event seeks this many frames before it.
    pub event_lead_in_frames: i32,
    /// A tech or missed tech is a tech chase when the opponent hits or grabs the player within
    /// this many frames of it.
    pub tech_chase_frames: i32,
    /// Hits on a shield in a row (each within half a second of the last) that count as shield pressure.
    pub shield_pressure_min_hits: u32,
    /// Frames before a hit in which a mistake can be what caused it (9.2).
    pub attribution_frames: i32,
}

impl Default for EventThresholds {
    fn default() -> Self {
        Self {
            long_punish_min_hits: 4,
            long_punish_min_percent: 40.0,
            event_lead_in_frames: 60,
            tech_chase_frames: 60,
            shield_pressure_min_hits: 3,
            attribution_frames: 30,
        }
    }
}

/// Something wrong with a settings value. `sanitize` fixes what it can; the rest is shown to the user.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsIssue {
    DuplicateReplayDir(PathBuf),
    EmptyReplayDirPath,
    ThresholdOutOfRange { field: &'static str },
    EmptyKeybind { command: String },
}

impl std::fmt::Display for SettingsIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DuplicateReplayDir(p) => write!(f, "replay folder listed twice: {}", p.display()),
            Self::EmptyReplayDirPath => write!(f, "a replay folder has an empty path"),
            Self::ThresholdOutOfRange { field } => write!(f, "event setting {field} is out of range"),
            Self::EmptyKeybind { command } => write!(f, "empty key for {command}"),
        }
    }
}

impl Settings {
    /// Problems in these settings. Missing folders/files are not issues here: they can come back
    /// (unplugged drive), so the UI shows them as a state instead.
    pub fn validate(&self) -> Vec<SettingsIssue> {
        let mut issues = Vec::new();
        let mut seen = Vec::<&Path>::new();
        for d in &self.replay_dirs {
            if d.path.as_os_str().is_empty() {
                issues.push(SettingsIssue::EmptyReplayDirPath);
            } else if seen.contains(&d.path.as_path()) {
                issues.push(SettingsIssue::DuplicateReplayDir(d.path.clone()));
            } else {
                seen.push(&d.path);
            }
        }
        let e = &self.events;
        if !(1..=100).contains(&e.long_punish_min_hits) {
            issues.push(SettingsIssue::ThresholdOutOfRange {
                field: "long_punish_min_hits",
            });
        }
        if !(e.long_punish_min_percent.is_finite() && (1.0..=999.0).contains(&e.long_punish_min_percent)) {
            issues.push(SettingsIssue::ThresholdOutOfRange {
                field: "long_punish_min_percent",
            });
        }
        if !(0..=600).contains(&e.event_lead_in_frames) {
            issues.push(SettingsIssue::ThresholdOutOfRange {
                field: "event_lead_in_frames",
            });
        }
        if !(1..=600).contains(&e.tech_chase_frames) {
            issues.push(SettingsIssue::ThresholdOutOfRange {
                field: "tech_chase_frames",
            });
        }
        if !(5..=300).contains(&e.attribution_frames) {
            issues.push(SettingsIssue::ThresholdOutOfRange {
                field: "attribution_frames",
            });
        }
        if !(1..=100).contains(&e.shield_pressure_min_hits) {
            issues.push(SettingsIssue::ThresholdOutOfRange {
                field: "shield_pressure_min_hits",
            });
        }
        for (command, key) in &self.keybind_overrides {
            if key.trim().is_empty() {
                issues.push(SettingsIssue::EmptyKeybind {
                    command: command.clone(),
                });
            }
        }
        issues
    }

    /// Fix every issue that has an obvious fix: drop empty and duplicate folders, empty
    /// keybinds and empty or duplicate pinned players, reset out-of-range thresholds to their defaults.
    pub fn sanitize(mut self) -> Self {
        let mut seen = Vec::<PathBuf>::new();
        self.replay_dirs.retain(|d| {
            let keep = !d.path.as_os_str().is_empty() && !seen.contains(&d.path);
            if keep {
                seen.push(d.path.clone());
            }
            keep
        });
        self.keybind_overrides.retain(|_, k| !k.trim().is_empty());
        let mut pinned = Vec::<String>::new();
        for p in std::mem::take(&mut self.pinned_players) {
            let p = p.trim();
            if !p.is_empty() && !pinned.iter().any(|q| q.eq_ignore_ascii_case(p)) {
                pinned.push(p.to_string());
            }
        }
        self.pinned_players = pinned;
        let def = EventThresholds::default();
        for issue in self.validate() {
            if let SettingsIssue::ThresholdOutOfRange { field } = issue {
                match field {
                    "long_punish_min_hits" => self.events.long_punish_min_hits = def.long_punish_min_hits,
                    "long_punish_min_percent" => {
                        self.events.long_punish_min_percent = def.long_punish_min_percent;
                    }
                    "tech_chase_frames" => self.events.tech_chase_frames = def.tech_chase_frames,
                    "attribution_frames" => self.events.attribution_frames = def.attribution_frames,
                    "shield_pressure_min_hits" => {
                        self.events.shield_pressure_min_hits = def.shield_pressure_min_hits;
                    }
                    _ => self.events.event_lead_in_frames = def.event_lead_in_frames,
                }
            }
        }
        self.schema_version = SETTINGS_SCHEMA_VERSION;
        self
    }

    /// Add a replay folder (recursive by default, like Slippi's monthly subfolders need).
    pub fn add_replay_dir(&mut self, path: PathBuf) -> Result<(), AddReplayDirError> {
        if path.as_os_str().is_empty() {
            return Err(AddReplayDirError::Empty);
        }
        if !path.is_absolute() {
            return Err(AddReplayDirError::NotAbsolute);
        }
        if let Some(d) = self.replay_dirs.iter().find(|d| d.covers(&path)) {
            return Err(AddReplayDirError::AlreadyCovered(d.path.clone()));
        }
        self.replay_dirs.push(ReplayDir {
            path,
            recursive: true,
        });
        Ok(())
    }

    /// Fill empty fields from Slippi Launcher's settings (first run): replay folders and the ISO.
    pub fn prefill_from_launcher(&mut self, launcher: &LauncherSettings) {
        if self.replay_dirs.is_empty() {
            for p in launcher.root_slp_path.iter().chain(&launcher.extra_slp_paths) {
                if !p.as_os_str().is_empty() && !self.replay_dirs.iter().any(|d| &d.path == p) {
                    self.replay_dirs.push(ReplayDir {
                        path: p.clone(),
                        recursive: true,
                    });
                }
            }
        }
        if self.iso_path.is_none() {
            self.iso_path = launcher.iso_path.clone().filter(|p| !p.as_os_str().is_empty());
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum MigrateError {
    NotAnObject,
    /// Written by a newer version of the app: don't overwrite it.
    TooNew(u32),
    Invalid(String),
}

impl std::fmt::Display for MigrateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAnObject => write!(f, "settings file is not a JSON object"),
            Self::TooNew(v) => write!(
                f,
                "settings file has schema version {v}, newer than this app understands ({SETTINGS_SCHEMA_VERSION})"
            ),
            Self::Invalid(e) => write!(f, "settings file is invalid: {e}"),
        }
    }
}

/// Bring stored settings JSON of any older schema version up to the current one, then sanitize.
/// Unknown fields are ignored and missing ones take their defaults.
pub fn migrate(mut value: serde_json::Value) -> Result<Settings, MigrateError> {
    let obj = value.as_object_mut().ok_or(MigrateError::NotAnObject)?;
    // Files without a version are treated as version 1 (the first release wrote it explicitly,
    // so this only covers hand-written files).
    let version = match obj.get("schema_version") {
        None => 1,
        Some(v) => v
            .as_u64()
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| MigrateError::Invalid("schema_version is not a number".into()))?,
    };
    if version > SETTINGS_SCHEMA_VERSION {
        return Err(MigrateError::TooNew(version));
    }
    // Future migrations go here, one block per version:
    // if version < 2 { /* rename or reshape fields in `obj` */ }
    obj.insert("schema_version".into(), SETTINGS_SCHEMA_VERSION.into());
    let settings: Settings =
        serde_json::from_value(value).map_err(|e| MigrateError::Invalid(e.to_string()))?;
    Ok(settings.sanitize())
}

/// The parts of Slippi Launcher's `Settings` file we use. Its location is
/// `<config dir>/Slippi Launcher/Settings` (`~/.config` on Linux, `%APPDATA%` on Windows).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LauncherSettings {
    pub root_slp_path: Option<PathBuf>,
    pub extra_slp_paths: Vec<PathBuf>,
    pub iso_path: Option<PathBuf>,
}

/// Parse Slippi Launcher's settings JSON (`{"settings": {"rootSlpPath": …, "isoPath": …}}`).
/// Only reads the fields above; never the `accounts` section.
pub fn parse_launcher_settings(json: &str) -> Option<LauncherSettings> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let s = v.get("settings")?;
    let path = |key: &str| {
        s.get(key)
            .and_then(|x| x.as_str())
            .filter(|x| !x.is_empty())
            .map(PathBuf::from)
    };
    let extra = s
        .get("extraSlpPaths")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str())
                .filter(|x| !x.is_empty())
                .map(PathBuf::from)
                .collect()
        })
        .unwrap_or_default();
    Some(LauncherSettings {
        root_slp_path: path("rootSlpPath"),
        extra_slp_paths: extra,
        iso_path: path("isoPath"),
    })
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)] // tests build settings step by step
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_are_valid_and_current() {
        let s = Settings::default();
        assert_eq!(s.schema_version, SETTINGS_SCHEMA_VERSION);
        assert!(s.validate().is_empty());
        assert_eq!(s.events.long_punish_min_hits, 4);
        assert_eq!(s.events.long_punish_min_percent, 40.0);
    }

    #[test]
    fn round_trip() {
        let mut s = Settings::default();
        s.replay_dirs.push(ReplayDir {
            path: "/r".into(),
            recursive: false,
        });
        s.keybind_overrides.insert("viewer.togglePlay".into(), "K".into());
        s.setup_done = true;
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(migrate(json).unwrap(), s);
    }

    #[test]
    fn files_from_before_setup_done_show_the_setup_once() {
        let json = serde_json::json!({"schema_version": 1, "replay_dirs": [{"path": "/r"}]});
        let s = migrate(json).unwrap();
        assert!(!s.setup_done);
        assert_eq!(s.replay_dirs.len(), 1);
        // Nor the HQ video's sound: full volume, not muted.
        assert_eq!((s.video_volume, s.video_muted), (100, false));
    }

    #[test]
    fn validation_finds_and_sanitize_fixes_problems() {
        let mut s = Settings::default();
        s.replay_dirs = vec![
            ReplayDir {
                path: "/a".into(),
                recursive: true,
            },
            ReplayDir {
                path: "".into(),
                recursive: true,
            },
            ReplayDir {
                path: "/a".into(),
                recursive: false,
            },
        ];
        s.events.long_punish_min_hits = 0;
        s.events.long_punish_min_percent = f32::NAN;
        s.events.event_lead_in_frames = -5;
        s.events.tech_chase_frames = 0;
        s.events.shield_pressure_min_hits = 0;
        s.keybind_overrides.insert("x".into(), " ".into());
        let issues = s.validate();
        assert!(issues.contains(&SettingsIssue::DuplicateReplayDir("/a".into())));
        assert!(issues.contains(&SettingsIssue::EmptyReplayDirPath));
        assert_eq!(
            issues
                .iter()
                .filter(|i| matches!(i, SettingsIssue::ThresholdOutOfRange { .. }))
                .count(),
            5
        );
        assert!(issues.contains(&SettingsIssue::EmptyKeybind { command: "x".into() }));

        let fixed = s.sanitize();
        assert!(fixed.validate().is_empty(), "{:?}", fixed.validate());
        assert_eq!(
            fixed.replay_dirs,
            vec![ReplayDir {
                path: "/a".into(),
                recursive: true
            }]
        );
        assert_eq!(fixed.events, EventThresholds::default());
    }

    #[test]
    fn migrate_fills_missing_fields_and_ignores_unknown_ones() {
        let s = migrate(json!({
            "replay_dirs": [{"path": "/r"}],
            "events": {"long_punish_min_hits": 6},
            "some_future_field": true
        }))
        .unwrap();
        assert_eq!(s.schema_version, SETTINGS_SCHEMA_VERSION);
        assert_eq!(
            s.replay_dirs,
            vec![ReplayDir {
                path: "/r".into(),
                recursive: true
            }]
        );
        assert_eq!(s.events.long_punish_min_hits, 6);
        assert_eq!(
            s.default_event_types, None,
            "settings from before 5.2 use the registry's defaults"
        );
        assert_eq!(s.events.long_punish_min_percent, 40.0);
    }

    #[test]
    fn migrate_rejects_newer_and_broken_files() {
        assert_eq!(
            migrate(json!({"schema_version": 99})),
            Err(MigrateError::TooNew(99))
        );
        assert_eq!(migrate(json!([1, 2])), Err(MigrateError::NotAnObject));
        assert!(matches!(
            migrate(json!({"schema_version": "one"})),
            Err(MigrateError::Invalid(_))
        ));
        assert!(matches!(
            migrate(json!({"replay_dirs": 5})),
            Err(MigrateError::Invalid(_))
        ));
    }

    #[test]
    fn migrate_sanitizes() {
        let s =
            migrate(json!({"schema_version": 1, "replay_dirs": [{"path": "/a"}, {"path": "/a"}]})).unwrap();
        assert_eq!(s.replay_dirs.len(), 1);
    }

    #[test]
    fn pinned_players_are_trimmed_and_deduped() {
        let s = migrate(json!({"schema_version": 1,
            "pinned_players": [" ABC#1 ", "abc#1", "", "Coach", "  "]}))
        .unwrap();
        assert_eq!(s.pinned_players, vec!["ABC#1".to_string(), "Coach".to_string()]);
        // Files from before 1.3 have none.
        assert!(
            migrate(json!({"schema_version": 1}))
                .unwrap()
                .pinned_players
                .is_empty()
        );
    }

    #[test]
    fn launcher_settings_prefill() {
        let l = parse_launcher_settings(
            r#"{"settings": {"rootSlpPath": "/home/u/Slippi", "isoPath": "/isos/melee.iso",
                "extraSlpPaths": ["/more", ""], "launchMeleeOnPlay": true},
                "accounts": {"activeId": "x", "list": []}}"#,
        )
        .unwrap();
        assert_eq!(l.root_slp_path, Some("/home/u/Slippi".into()));
        assert_eq!(l.extra_slp_paths, vec![PathBuf::from("/more")]);

        let mut s = Settings::default();
        s.prefill_from_launcher(&l);
        assert_eq!(
            s.replay_dirs.iter().map(|d| d.path.clone()).collect::<Vec<_>>(),
            vec![PathBuf::from("/home/u/Slippi"), PathBuf::from("/more")]
        );
        assert_eq!(s.iso_path, Some("/isos/melee.iso".into()));

        // Never overwrites what the user already set.
        let mut s2 = Settings {
            iso_path: Some("/mine.iso".into()),
            ..Default::default()
        };
        s2.replay_dirs.push(ReplayDir {
            path: "/mine".into(),
            recursive: false,
        });
        s2.prefill_from_launcher(&l);
        assert_eq!(s2.iso_path, Some("/mine.iso".into()));
        assert_eq!(s2.replay_dirs.len(), 1);
    }

    #[test]
    fn launcher_settings_tolerates_garbage() {
        assert_eq!(parse_launcher_settings("not json"), None);
        assert_eq!(parse_launcher_settings("{}"), None);
        assert_eq!(
            parse_launcher_settings(r#"{"settings": {}}"#),
            Some(LauncherSettings::default())
        );
        assert_eq!(
            parse_launcher_settings(r#"{"settings": {"rootSlpPath": 5, "isoPath": ""}}"#),
            Some(LauncherSettings::default())
        );
    }

    /// An absolute path on this platform (`/a/b` or `C:\a\b`).
    fn abs(p: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:{}", p.replace('/', "\\")))
        } else {
            PathBuf::from(p)
        }
    }

    #[test]
    fn add_replay_dir_rejects_duplicates_and_covered_folders() {
        let mut s = Settings::default();
        assert_eq!(s.add_replay_dir(abs("/slp")), Ok(()));
        assert!(s.replay_dirs[0].recursive);
        // Same folder, also with a trailing separator.
        let trailing = PathBuf::from(format!("{}{}", abs("/slp").display(), std::path::MAIN_SEPARATOR));
        assert_eq!(
            s.add_replay_dir(trailing),
            Err(AddReplayDirError::AlreadyCovered(abs("/slp")))
        );
        // A subfolder of a recursive folder is already covered …
        assert_eq!(
            s.add_replay_dir(abs("/slp/2026-12")),
            Err(AddReplayDirError::AlreadyCovered(abs("/slp")))
        );
        // … but not of a non-recursive one, and not a sibling with a common prefix.
        s.replay_dirs[0].recursive = false;
        assert_eq!(s.add_replay_dir(abs("/slp/2026-12")), Ok(()));
        assert_eq!(s.add_replay_dir(abs("/slp2")), Ok(()));
        assert_eq!(s.replay_dirs.len(), 3);
        assert_eq!(s.add_replay_dir(PathBuf::new()), Err(AddReplayDirError::Empty));
        assert_eq!(
            s.add_replay_dir("relative/dir".into()),
            Err(AddReplayDirError::NotAbsolute)
        );
        assert!(s.validate().is_empty());
    }
}
