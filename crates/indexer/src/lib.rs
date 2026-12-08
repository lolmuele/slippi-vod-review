//! Replay library indexer (plan step 1.2): finds the replays in the configured folders, reads each
//! one's summary (players, result, stock difference, …) on a thread pool, caches the results in
//! SQLite keyed by path + size + mtime, and watches the folders for new, changed and removed files.
//!
//! The app runs [`run`] on a background thread; it talks only through
//! [`svr_core::msg::IndexCommand`] and [`svr_core::msg::IndexEvent`].

#![forbid(unsafe_code)]

pub mod cache;
pub mod hash;
pub mod service;
pub mod summary;
pub mod walk;

pub use service::{IndexerConfig, read_entry, run};
pub use walk::{check_replay_dir, is_replay_file, list_replays, walk_replays};
