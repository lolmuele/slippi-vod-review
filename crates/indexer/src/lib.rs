//! Replay library indexer: scanning, parallel parsing, SQLite cache, file watching (plan step 1.2).

#![forbid(unsafe_code)]

pub mod walk;

pub use walk::{check_replay_dir, is_replay_file, walk_replays};
