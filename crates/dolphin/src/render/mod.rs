//! HQ renders (6.2): a whole replay played by playback Dolphin into a frame dump, checked and
//! turned into an H.264 video in the render cache, with a sidecar saying which replay frame each
//! video frame shows. One render at a time ([`Renderer`]); each takes as long as the game (Dolphin
//! dumps in real time, R1).

pub mod cache;
pub mod cout;
pub mod display;
pub mod ffmpeg;
pub mod job;
pub mod sync;

use crossbeam_channel::{Sender, unbounded};
use job::{Job, Places};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use svr_core::msg::RenderState;

#[derive(Default)]
struct Shared {
    queue: Mutex<VecDeque<Job>>,
    /// The replay being rendered, and its cancel flag.
    current: Mutex<Option<(PathBuf, Arc<AtomicBool>)>>,
    stopping: AtomicBool,
}

/// A poisoned lock only means another thread panicked while holding it; the data is still a
/// plain queue.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// The render queue and its thread. Updates go to `updates` as `(replay, state)`.
pub struct Renderer {
    shared: Arc<Shared>,
    wake: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Renderer {
    pub fn start(places: Places, updates: Sender<(PathBuf, RenderState)>) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let (wake, woken) = unbounded::<()>();
        let s = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("svc-dolphin-render".into())
            .spawn(move || {
                loop {
                    if s.stopping.load(Ordering::Relaxed) {
                        break;
                    }
                    let next = lock(&s.queue).pop_front();
                    let Some(job) = next else {
                        if woken.recv().is_err() {
                            break;
                        }
                        continue;
                    };
                    let cancel = Arc::new(AtomicBool::new(false));
                    *lock(&s.current) = Some((job.replay.clone(), Arc::clone(&cancel)));
                    let replay = job.replay.clone();
                    let report = |state| {
                        let _ = updates.send((replay.clone(), state));
                    };
                    let end = job::run(&job, &places, &cancel, &report);
                    *lock(&s.current) = None;
                    report(end);
                }
            })?;
        Ok(Self {
            shared,
            wake: Some(wake),
            thread: Some(thread),
        })
    }

    /// Queue a render. `false` if that replay is already queued or rendering.
    pub fn add(&self, job: Job) -> bool {
        if self.is_current(&job.replay) {
            return false;
        }
        let mut queue = lock(&self.shared.queue);
        if queue.iter().any(|j| j.replay == job.replay) {
            return false;
        }
        queue.push_back(job);
        drop(queue);
        if let Some(w) = &self.wake {
            let _ = w.send(());
        }
        true
    }

    fn is_current(&self, replay: &Path) -> bool {
        lock(&self.shared.current)
            .as_ref()
            .is_some_and(|(r, _)| r == replay)
    }

    /// Cancel `replay`'s render. A queued one is taken off the queue (returns `true`: nobody
    /// else reports it); the running one is stopped and reports `Cancelled` itself.
    pub fn cancel(&self, replay: &Path) -> bool {
        if let Some((r, flag)) = lock(&self.shared.current).as_ref()
            && r == replay
        {
            flag.store(true, Ordering::Relaxed);
            return false;
        }
        let mut queue = lock(&self.shared.queue);
        let before = queue.len();
        queue.retain(|j| j.replay != replay);
        queue.len() != before
    }

    pub fn busy(&self) -> bool {
        lock(&self.shared.current).is_some()
    }
}

impl Drop for Renderer {
    /// Stop the running render (Dolphin is stopped cleanly) and drop the queue.
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::Relaxed);
        lock(&self.shared.queue).clear();
        if let Some((_, flag)) = lock(&self.shared.current).as_ref() {
            flag.store(true, Ordering::Relaxed);
        }
        self.wake = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
