//! The UI ⇄ service message contract. The UI thread never blocks: it sends a [`Command`] to the
//! background services and receives [`Event`]s, then repaints. One enum pair per service; add a
//! variant to [`Command`] / [`Event`] when a step adds a service (indexer 1.2, analysis 5.x,
//! Dolphin 6.x, take-over 7.x).

use crate::settings::{ReplayDir, ReplayDirStatus, Settings};
use crate::types::LibraryEntry;
use std::path::PathBuf;

/// UI → services.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Settings(SettingsCommand),
    Index(IndexCommand),
    /// Stop all services (sent when the app closes).
    Shutdown,
}

/// Services → UI.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Settings(SettingsEvent),
    Index(IndexEvent),
}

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
