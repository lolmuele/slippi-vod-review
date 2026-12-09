//! The UI ⇄ service message contract. The UI thread never blocks: it sends a [`Command`] to the
//! background services and receives [`Event`]s, then repaints. One enum pair per service; add a
//! variant to [`Command`] / [`Event`] when a step adds a service (indexer 1.2, analysis 5.x,
//! Dolphin 6.x, take-over 7.x).

use crate::settings::{ReplayDir, ReplayDirStatus, Settings};
use crate::types::{Frame, LibraryEntry};
use std::path::PathBuf;

/// UI → services.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Settings(SettingsCommand),
    Index(IndexCommand),
    Dolphin(DolphinCommand),
    /// Stop all services (sent when the app closes).
    Shutdown,
}

/// Services → UI.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Settings(SettingsEvent),
    Index(IndexEvent),
    Dolphin(DolphinEvent),
}

// Sent once per settings change, so the size of `Update` doesn't matter (and boxing would change the API).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsCommand {
    /// Ask for the current settings; answered with [`SettingsEvent::Loaded`].
    Get,
    /// Replace the settings. They are sanitized, saved atomically, and echoed back with
    /// [`SettingsEvent::Loaded`] so every view shows what was actually stored.
    Update(Settings),
    /// Count the replays in every configured folder again; answered with one
    /// [`SettingsEvent::ReplayDirChecked`] per folder. The service also does this by itself after
    /// every [`SettingsEvent::Loaded`].
    CheckReplayDirs,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SettingsEvent {
    Loaded {
        settings: Settings,
        /// Problems found while loading or saving that the user should know about (e.g. the file
        /// was corrupt and has been backed up and reset). Empty when all is well.
        warnings: Vec<String>,
    },
    /// Saving failed; the settings in memory are unchanged.
    SaveFailed(String),
    /// What's on disk for one replay folder. Counting runs off the settings thread, so these
    /// arrive after `Loaded`, one per folder.
    ReplayDirChecked { dir: ReplayDir, status: ReplayDirStatus },
}

#[derive(Clone, Debug, PartialEq)]
pub enum IndexCommand {
    /// Index these folders. The settings service sends this whenever the folder list changes,
    /// so the UI never needs to.
    SetDirs(Vec<ReplayDir>),
    /// Look at every folder again (e.g. after a drive was plugged back in).
    Rescan,
}

/// The library as the indexer sees it. The UI keeps a map path → [`LibraryEntry`]: `Reset`
/// replaces it, `Upserted` and `Removed` change it.
#[derive(Clone, Debug, PartialEq)]
pub enum IndexEvent {
    /// Every replay in the configured folders that is already known (from the cache). Sent at
    /// the start of each scan; files that still need reading follow as `Upserted`.
    Reset(Vec<LibraryEntry>),
    /// New or changed files.
    Upserted(Vec<LibraryEntry>),
    /// Files that are gone.
    Removed(Vec<PathBuf>),
    /// `done` of `total` files read in the current scan; `done == total` means idle.
    Progress { done: usize, total: usize },
    /// Something the user should know (e.g. the cache can't be written); indexing goes on.
    Warning(String),
}

/// Slippi playback Dolphin (6.1). The paths are the settings' overrides; `None` means
/// auto-detect (Slippi Launcher's install and its `Settings` file).
#[derive(Clone, Debug, PartialEq)]
pub enum DolphinCommand {
    /// Find Dolphin and check the ISO; answered with [`DolphinEvent::Status`] (twice for a plain
    /// ISO: once after its header was read, again once its hash is known).
    Check {
        dolphin: Option<PathBuf>,
        iso: Option<PathBuf>,
    },
    /// Show `replay` in playback Dolphin from `frame` on. A Dolphin this app started that is still
    /// open is reused (it jumps in about a second). Answered with `Opened` or `OpenFailed`.
    Open {
        replay: PathBuf,
        frame: Frame,
        dolphin: Option<PathBuf>,
        iso: Option<PathBuf>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum DolphinEvent {
    Status(DolphinStatus),
    Opened {
        replay: PathBuf,
        frame: Frame,
        /// A running Dolphin was told to jump instead of starting a new one.
        reused: bool,
    },
    OpenFailed(OpenProblem),
}

/// What the app found for Dolphin and the ISO.
#[derive(Clone, Debug, PartialEq)]
pub struct DolphinStatus {
    pub dolphin: DolphinFound,
    pub iso: IsoStatus,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DolphinFound {
    Found {
        path: PathBuf,
        /// Found in Slippi Launcher's install rather than set by the user.
        auto: bool,
    },
    /// Nothing set and nothing in these folders.
    NotFound { searched: Vec<PathBuf> },
    /// Set by the user but not usable.
    Invalid { path: PathBuf, reason: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum IsoStatus {
    /// No ISO set, and Slippi Launcher's settings name none.
    NotSet,
    /// The file can't be read (missing, no permission, too short).
    Unreadable { path: PathBuf, reason: String },
    /// Not Melee NTSC 1.02 (`found` is e.g. "GALE01 revision 0" or "a Wii/RVZ image").
    Wrong { path: PathBuf, found: String },
    /// Melee NTSC 1.02. `vanilla`: `None` until the hash is known (or can't be, for a compressed
    /// image), then whether it is the unmodified dump.
    Ok {
        path: PathBuf,
        auto: bool,
        vanilla: Option<bool>,
    },
}

impl IsoStatus {
    pub fn usable_path(&self) -> Option<&PathBuf> {
        match self {
            IsoStatus::Ok { path, .. } => Some(path),
            _ => None,
        }
    }
}

/// Why "Open in Dolphin" didn't happen.
#[derive(Clone, Debug, PartialEq)]
pub enum OpenProblem {
    NoDolphin(DolphinFound),
    /// No usable ISO: the UI asks the user for one.
    NoIso(IsoStatus),
    /// Dolphin couldn't be started or its files written.
    Failed(String),
}
