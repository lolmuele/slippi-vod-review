//! One event-detection thread for every tab: `svr_analysis::events::Worker`, started on first
//! use, whose results are kept by path so each tab picks up its own. The worker caches by the
//! file's hash, so two tabs of one replay (or a duplicated tab) cost one detection.

use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use svr_analysis::events::{Done, Worker};
use svr_core::settings::EventThresholds;
use svr_core::types::GameEvent;

/// Results kept for tabs to collect; old ones are dropped past this (the worker's cache still has them).
const KEEP: usize = 64;
/// Results kept per replay, one per set of thresholds asked for (newest last).
const KEEP_PER_PATH: usize = 4;

#[derive(Default)]
struct Shared {
    worker: Option<Result<Worker, String>>,
    /// Repainted when a result comes in (every tab lives in the same egui context).
    wake: Option<egui::Context>,
    /// By path, then by thresholds: tabs of one replay may wait for different thresholds for a
    /// moment (one tab already sees new settings), and one answer mustn't hide the other.
    done: HashMap<PathBuf, Vec<Done>>,
}

fn shared() -> MutexGuard<'static, Shared> {
    static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
    let m = SHARED.get_or_init(|| Mutex::new(Shared::default()));
    // A panic while holding the lock can't leave the map half-written in a harmful way.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What became of a request.
pub type Outcome = Result<Arc<Vec<GameEvent>>, String>;

/// Ask for `path`'s events with these thresholds. `Err` if the thread can't be started.
pub fn request(ctx: &egui::Context, path: &Path, thresholds: &EventThresholds) -> Result<(), String> {
    let mut s = shared();
    s.wake = Some(ctx.clone());
    if s.worker.is_none() {
        let started = Worker::start(|| {
            if let Some(ctx) = shared_wake() {
                ctx.request_repaint();
            }
        })
        .map_err(|e| format!("can't start event detection: {e}"));
        s.worker = Some(started);
    }
    match &s.worker {
        Some(Ok(w)) => {
            w.request(path.to_path_buf(), thresholds.clone());
            // The file may have changed since the last answer.
            if let Some(kept) = s.done.get_mut(path) {
                kept.retain(|d| d.thresholds != *thresholds);
            }
            Ok(())
        }
        Some(Err(e)) => Err(e.clone()),
        None => Err("can't start event detection".into()),
    }
}

/// The waker, read without holding the lock across the repaint call's own locking.
fn shared_wake() -> Option<egui::Context> {
    shared().wake.clone()
}

/// The answer for `path` with these thresholds, once there is one.
pub fn result(path: &Path, thresholds: &EventThresholds) -> Option<Outcome> {
    let mut s = shared();
    let mut fresh = Vec::new();
    if let Some(Ok(w)) = &s.worker {
        while let Some(done) = w.try_recv() {
            fresh.push(done);
        }
    }
    for done in fresh {
        if s.done.len() >= KEEP && !s.done.contains_key(&done.path) {
            s.done.clear();
        }
        let kept = s.done.entry(done.path.clone()).or_default();
        kept.retain(|d| d.thresholds != done.thresholds);
        if kept.len() >= KEEP_PER_PATH {
            kept.remove(0);
        }
        kept.push(done);
    }
    let done = s.done.get(path)?.iter().find(|d| d.thresholds == *thresholds)?;
    Some(done.result.as_ref().map(|(_, e)| e.clone()).map_err(Clone::clone))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn answers_each_path_and_thresholds() {
        let ctx = egui::Context::default();
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/ko-ps-roy-puff-v3.19.1.slp");
        let t = EventThresholds::default();
        let other = EventThresholds {
            long_punish_min_hits: 7,
            ..t.clone()
        };
        request(&ctx, &path, &t).unwrap();
        let start = Instant::now();
        let events = loop {
            if let Some(r) = result(&path, &t) {
                break r.unwrap();
            }
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(events.iter().filter(|e| e.kind == "stock-taken").count(), 4);
        assert!(
            result(&path, &other).is_none(),
            "other thresholds are another request"
        );
        // An answer for other thresholds doesn't hide the first one.
        request(&ctx, &path, &other).unwrap();
        let start = Instant::now();
        while result(&path, &other).is_none() {
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(result(&path, &t).is_some());

        let missing = path.with_file_name("no-such-replay.slp");
        request(&ctx, &missing, &t).unwrap();
        let start = Instant::now();
        let err = loop {
            if let Some(r) = result(&missing, &t) {
                break r.unwrap_err();
            }
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(err.starts_with("can't read"), "{err}");
    }

    #[test]
    fn a_replay_that_changed_is_read_again() {
        let ctx = egui::Context::default();
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/ko-ps-roy-puff-v3.19.1.slp");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("game.slp");
        let t = EventThresholds::default();
        let answer = || {
            request(&ctx, &path, &t).unwrap();
            let start = Instant::now();
            loop {
                if let Some(r) = result(&path, &t) {
                    break r;
                }
                assert!(start.elapsed() < Duration::from_secs(30));
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        std::fs::write(&path, b"not written yet").unwrap();
        assert!(answer().is_err());
        std::fs::copy(fixture, &path).unwrap();
        assert!(!answer().unwrap().is_empty());
    }
}
