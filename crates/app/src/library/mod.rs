//! Replay library: folder settings (1.1), the indexed library (1.2), later the browser list (1.3)
//! and details panel (1.4).

pub mod settings;

use std::collections::HashMap;
use std::path::PathBuf;
use svr_core::msg::IndexEvent;
use svr_core::types::LibraryEntry;

/// The UI's copy of the replay library, kept up to date from [`IndexEvent`]s.
#[derive(Default)]
pub struct Library {
    pub entries: HashMap<PathBuf, LibraryEntry>,
    /// `(done, total)` of the running scan; `None` when idle.
    pub progress: Option<(usize, usize)>,
    /// Bumped on every change, so views can cache sorted/filtered lists (1.3).
    pub generation: u64,
}

impl Library {
    /// Apply an event. Returns a warning to show, if the event is one.
    pub fn apply(&mut self, event: IndexEvent) -> Option<String> {
        match event {
            IndexEvent::Reset(all) => {
                self.entries = all.into_iter().map(|e| (e.path.clone(), e)).collect();
            }
            IndexEvent::Upserted(es) => {
                for e in es {
                    self.entries.insert(e.path.clone(), e);
                }
            }
            IndexEvent::Removed(ps) => {
                for p in ps {
                    self.entries.remove(&p);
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
        for e in self.entries.values() {
            match &e.replay {
                Ok(s) if s.damaged.is_some() => damaged += 1,
                Ok(_) => {}
                Err(_) => unreadable += 1,
            }
        }
        (self.entries.len() - unreadable, damaged, unreadable)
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
    fn events_update_the_library() {
        let mut lib = Library::default();
        lib.apply(IndexEvent::Reset(vec![
            entry("/a.slp", true),
            entry("/b.slp", false),
        ]));
        assert_eq!(lib.counts(), (1, 1, 1));
        lib.apply(IndexEvent::Progress { done: 0, total: 5 });
        assert_eq!(lib.progress, Some((0, 5)));
        lib.apply(IndexEvent::Upserted(vec![entry("/c.slp", true)]));
        lib.apply(IndexEvent::Removed(vec!["/b.slp".into()]));
        assert_eq!(lib.counts(), (2, 2, 0));
        lib.apply(IndexEvent::Progress { done: 5, total: 5 });
        assert_eq!(lib.progress, None);
        assert_eq!(lib.generation, 3);
        assert_eq!(lib.apply(IndexEvent::Warning("w".into())), Some("w".into()));
    }
}
