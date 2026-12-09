//! Event detection off the UI thread, cached by the replay's SHA-256 (and the thresholds used),
//! so a replay opened in several tabs, renamed or moved is only analysed once.

use super::detect_replay;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use svr_core::settings::EventThresholds;
use svr_core::types::GameEvent;

/// How many replays' events are kept.
const CACHE_SIZE: usize = 32;

/// A finished request.
#[derive(Clone, Debug)]
pub struct Done {
    pub path: PathBuf,
    pub thresholds: EventThresholds,
    /// SHA-256 (lower-case hex) of the file that was read, and its events; or why it failed.
    pub result: Result<(String, Arc<Vec<GameEvent>>), String>,
}

struct Job {
    path: PathBuf,
    thresholds: EventThresholds,
}

/// A background thread that detects events. Dropping it stops the thread after its current job.
pub struct Worker {
    jobs: Sender<Job>,
    done: Receiver<Done>,
}

impl Worker {
    /// Start the thread. `notify` is called after each result (to wake the UI).
    pub fn start(notify: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let (jobs, job_rx) = channel::<Job>();
        let (done_tx, done) = channel();
        std::thread::Builder::new().name("events".into()).spawn(move || {
            let mut cache = Cache::default();
            while let Ok(first) = job_rx.recv() {
                // Everything queued meanwhile, without repeats.
                let mut batch = vec![first];
                while let Ok(j) = job_rx.try_recv() {
                    if !batch
                        .iter()
                        .any(|b| b.path == j.path && b.thresholds == j.thresholds)
                    {
                        batch.push(j);
                    }
                }
                for job in batch {
                    let result = analyse(&job.path, &job.thresholds, &mut cache);
                    let done = Done {
                        path: job.path,
                        thresholds: job.thresholds,
                        result,
                    };
                    if done_tx.send(done).is_err() {
                        return;
                    }
                    notify();
                }
            }
        })?;
        Ok(Self { jobs, done })
    }

    /// Ask for a replay's events; the answer comes from [`Worker::try_recv`].
    pub fn request(&self, path: PathBuf, thresholds: EventThresholds) {
        // Only fails if the thread is gone (it panicked), which `try_recv` can't fix either.
        let _ = self.jobs.send(Job { path, thresholds });
    }

    /// A finished request, if there is one.
    pub fn try_recv(&self) -> Option<Done> {
        self.done.try_recv().ok()
    }
}

/// Read, hash and analyse one replay.
fn analyse(
    path: &Path,
    t: &EventThresholds,
    cache: &mut Cache,
) -> Result<(String, Arc<Vec<GameEvent>>), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let sha: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if let Some(events) = cache.get(&sha, t) {
        return Ok((sha, events));
    }
    let replay = svr_replay::read_frames_from_bytes(&bytes).map_err(|e| e.to_string())?;
    let events = catch_unwind(AssertUnwindSafe(|| detect_replay(&replay, t)))
        .map_err(|_| "event detection failed on this replay".to_string())?;
    let events = Arc::new(events);
    cache.put(sha.clone(), t.clone(), events.clone());
    Ok((sha, events))
}

/// The most recently used results, newest first.
#[derive(Default)]
pub(crate) struct Cache {
    entries: VecDeque<(String, EventThresholds, Arc<Vec<GameEvent>>)>,
}

impl Cache {
    pub fn get(&mut self, sha: &str, t: &EventThresholds) -> Option<Arc<Vec<GameEvent>>> {
        let i = self.entries.iter().position(|(s, th, _)| s == sha && th == t)?;
        let entry = self.entries.remove(i)?;
        let events = entry.2.clone();
        self.entries.push_front(entry);
        Some(events)
    }

    pub fn put(&mut self, sha: String, t: EventThresholds, events: Arc<Vec<GameEvent>>) {
        self.entries.retain(|(s, th, _)| !(*s == sha && *th == t));
        self.entries.push_front((sha, t, events));
        self.entries.truncate(CACHE_SIZE);
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}
