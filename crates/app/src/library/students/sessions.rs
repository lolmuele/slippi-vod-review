//! In which saved sessions a student's games are: every session the app knows is read, and the replays of its
//! tabs are checked with the browser's own player filter.

use crate::library::browser::model::{CompiledFilter, Row};
use jiff::tz::TimeZone;
use std::path::PathBuf;
use svr_core::session;
use svr_indexer::service::read_entry;
use svr_indexer::walk::{FoundReplay, mtime_ms};

/// A session with games of the student.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appearance {
    pub path: PathBuf,
    pub name: String,
    /// The day it was last saved.
    pub saved: String,
    /// Tabs with a game of theirs, and all tabs.
    pub theirs: usize,
    pub tabs: usize,
}

/// The sessions in `known` that `filter` finds games in, last saved first. Slow: not on the UI thread.
pub fn find(known: &[PathBuf], filter: &CompiledFilter, tz: &TimeZone) -> Vec<Appearance> {
    let mut found: Vec<(String, Appearance)> = Vec::new();
    for path in known {
        let Ok(mut file) = session::read(path) else {
            continue;
        };
        session::resolve(&mut file, path);
        let is_theirs = |replay: &PathBuf| {
            let Ok(meta) = std::fs::metadata(replay) else {
                return false; // moved: nobody knows whose it was
            };
            let entry = read_entry(&FoundReplay {
                path: replay.clone(),
                size: meta.len(),
                mtime_ms: mtime_ms(&meta),
            });
            filter.check(&Row::new(entry, tz, None)).is_some()
        };
        let theirs = file.tabs.iter().filter(|t| is_theirs(&t.replay.path)).count();
        if theirs == 0 {
            continue;
        }
        let day = file.updated_at.parse::<jiff::Timestamp>();
        found.push((
            file.updated_at.clone(),
            Appearance {
                path: path.clone(),
                name: session::name_from_path(path),
                saved: day.map_or(String::new(), |t| {
                    t.to_zoned_datetime(tz.clone()).date().to_string()
                }),
                theirs,
                tabs: file.tabs.len(),
            },
        ));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, a)| a).collect()
}
