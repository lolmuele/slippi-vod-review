//! The UI ⇄ service message contract. The UI thread never blocks: it sends a [`Command`] to the
//! background services and receives [`Event`]s, then repaints. One enum pair per service; add a
//! variant to [`Command`] / [`Event`] when a step adds a service (indexer 1.2, analysis 5.x,
//! Dolphin 6.x, take-over 7.x).

use crate::settings::Settings;

/// UI → services.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Settings(SettingsCommand),
    /// Stop all services (sent when the app closes).
    Shutdown,
}

/// Services → UI.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Settings(SettingsEvent),
}

#[derive(Clone, Debug, PartialEq)]
pub enum SettingsCommand {
    /// Ask for the current settings; answered with [`SettingsEvent::Loaded`].
    Get,
    /// Replace the settings. They are sanitized, saved atomically, and echoed back with
    /// [`SettingsEvent::Loaded`] so every view shows what was actually stored.
    Update(Settings),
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
}
