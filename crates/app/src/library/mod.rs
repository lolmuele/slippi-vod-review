//! Replay library: folder settings (1.1), the indexed library (1.2), the browser list (1.3),
//! the details panel (1.4), a player's report across replays (9.8), and the coach's students (10.2).

pub mod browser;
pub mod details;
pub mod report;
pub mod settings;
pub mod students;

use browser::model::Row;
use jiff::tz::TimeZone;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use svr_core::msg::IndexEvent;
use svr_core::types::LibraryEntry;

/// The UI's copy of the replay library, kept up to date from [`IndexEvent`]s. Each entry is
/// turned into a display [`Row`] once, when it arrives.
pub struct Library {
    rows: Vec<Row>,
    index: HashMap<PathBuf, usize>,
    /// `(done, total)` of the running scan; `None` when idle.
    pub progress: Option<(usize, usize)>,
    /// Bumped on every change to the rows, so views can cache sorted/filtered lists. Row
    /// indices are only valid for one generation.
    pub generation: u64,
    tz: TimeZone,
    home: Option<PathBuf>,
}

impl Default for Library {
    fn default() -> Self {
        let home = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf());
        Self::new(TimeZone::system(), home)
    }
}

impl Library {
    /// Dates are shown in `tz`; folders under `home` start with `~`.
    pub fn new(tz: TimeZone, home: Option<PathBuf>) -> Self {
        Self {
            rows: Vec::new(),
            index: HashMap::new(),
            progress: None,
            generation: 0,
            tz,
            home,
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn tz(&self) -> &TimeZone {
        &self.tz
    }

    pub fn get(&self, path: &Path) -> Option<&Row> {
        self.index.get(path).map(|&i| &self.rows[i])
    }

    fn upsert(&mut self, e: LibraryEntry) {
        let row = Row::new(e, &self.tz, self.home.as_deref());
        match self.index.get(&row.entry.path) {
            Some(&i) => self.rows[i] = row,
            None => {
                self.index.insert(row.entry.path.clone(), self.rows.len());
                self.rows.push(row);
            }
        }
    }

    fn remove(&mut self, path: &Path) {
        let Some(i) = self.index.remove(path) else { return };
        self.rows.swap_remove(i);
        if let Some(moved) = self.rows.get(i) {
            self.index.insert(moved.entry.path.clone(), i);
        }
    }

    /// Whether a replay found damaged when opened is listed as sound: its scan read only the
    /// start and end. The app then asks the indexer to read it whole
    /// ([`IndexCommand::ReadWhole`](svr_core::msg::IndexCommand::ReadWhole)).
    pub fn listed_as_sound(&self, path: &Path) -> bool {
        self.get(path)
            .is_some_and(|r| r.entry.replay.as_ref().is_ok_and(|s| s.damaged.is_none()))
    }

    /// Apply an event. Returns a warning to show, if the event is one.
    pub fn apply(&mut self, event: IndexEvent) -> Option<String> {
        match event {
            IndexEvent::Reset(all) => {
                self.rows.clear();
                self.index.clear();
                for e in all {
                    self.upsert(e);
                }
            }
            IndexEvent::Upserted(es) => {
                for e in es {
                    self.upsert(e);
                }
            }
            IndexEvent::Removed(ps) => {
                for p in ps {
                    self.remove(&p);
                }
            }
            IndexEvent::Progress { done, total } => {
                self.progress = (done < total).then_some((done, total));
                return None;
            }
            IndexEvent::Warning(w) => return Some(w),
        }
        self.generation += 1;
        None
    }

    /// (replays, of which damaged, unreadable files)
    pub fn counts(&self) -> (usize, usize, usize) {
        let mut damaged = 0;
        let mut unreadable = 0;
        for r in &self.rows {
            match &r.entry.replay {
                Ok(s) if s.damaged.is_some() => damaged += 1,
                Ok(_) => {}
                Err(_) => unreadable += 1,
            }
        }
        (self.rows.len() - unreadable, damaged, unreadable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, ok: bool) -> LibraryEntry {
        LibraryEntry {
            path: path.into(),
            size: 1,
            mtime_ms: 0,
            replay: if ok {
                Ok(svr_core::types::ReplaySummary {
                    played_at_ms: None,
                    stage: 32,
                    last_frame: Some(100),
                    is_teams: false,
                    players: Vec::new(),
                    end: svr_core::types::GameEndKind::Unfinished,
                    winners: Vec::new(),
                    stock_diff: None,
                    version: "3.19.1".into(),
                    mode: svr_core::types::MatchMode::Offline,
                    damaged: Some(svr_core::types::DamageKind::Truncated),
                })
            } else {
                Err("unreadable".into())
            },
        }
    }

    #[test]
    fn only_sound_looking_entries_are_read_whole() {
        let mut lib = Library::new(jiff::tz::TimeZone::UTC, None);
        let mut sound = entry("/sound.slp", true);
        if let Ok(s) = &mut sound.replay {
            s.damaged = None;
        }
        lib.apply(IndexEvent::Reset(vec![
            sound,
            entry("/flagged.slp", true),
            entry("/unreadable.slp", false),
        ]));
        assert!(lib.listed_as_sound(Path::new("/sound.slp")));
        assert!(!lib.listed_as_sound(Path::new("/flagged.slp")));
        assert!(!lib.listed_as_sound(Path::new("/unreadable.slp")));
        assert!(!lib.listed_as_sound(Path::new("/not-in-the-library.slp")));
    }

    #[test]
    fn events_update_the_library() {
        let mut lib = Library::new(TimeZone::UTC, None);
        lib.apply(IndexEvent::Reset(vec![
            entry("/a.slp", true),
            entry("/b.slp", false),
        ]));
        assert_eq!(lib.counts(), (1, 1, 1));
        lib.apply(IndexEvent::Progress { done: 0, total: 5 });
        assert_eq!(lib.progress, Some((0, 5)));
        lib.apply(IndexEvent::Upserted(vec![
            entry("/c.slp", true),
            entry("/a.slp", false),
        ]));
        lib.apply(IndexEvent::Removed(vec!["/b.slp".into(), "/gone.slp".into()]));
        assert_eq!(lib.counts(), (1, 1, 1));
        // The index stays right after swap_remove moved /c.slp.
        assert_eq!(lib.rows().len(), 2);
        for p in ["/a.slp", "/c.slp"] {
            assert_eq!(
                lib.get(Path::new(p)).map(|r| r.entry.path.clone()),
                Some(p.into())
            );
        }
        assert!(lib.get(Path::new("/b.slp")).is_none());
        lib.apply(IndexEvent::Progress { done: 5, total: 5 });
        assert_eq!(lib.progress, None);
        assert_eq!(lib.generation, 3);
        assert_eq!(lib.apply(IndexEvent::Warning("w".into())), Some("w".into()));
    }
}
