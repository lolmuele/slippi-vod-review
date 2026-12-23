//! Sessions (plan 4.1): the open viewer tabs (2.6), saving them to `.svrsession` files and
//! opening them again, autosave and recovery after a crash, and the recent-sessions list.
//!
//! - [`tabs`]: the tab list itself (pure).
//! - [`state`]: display options saved with a tab and the "unsaved changes" rule (pure).
//! - [`worker`]: the background thread that reads and writes the files.
//! - [`relink`]: finding the replays of a session that were moved (4.2).
//! - [`pack`]: a session with its replays in one file, to send to somebody (10.1).
//! - [`manager`]: the UI side: Save / Save As / Open, prompts, recovery, recent list.

pub mod manager;
pub mod pack;
pub mod relink;
pub mod state;
pub mod tabs;
pub mod worker;

#[cfg(test)]
mod tests;

pub use tabs::{Active, Tabs};
