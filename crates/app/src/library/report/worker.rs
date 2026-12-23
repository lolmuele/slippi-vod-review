//! Makes a report in the background, on a few threads: first what punishes usually get from the games to
//! compare with, then the facts of each game, then the sums.

use crate::viewer::analysis::service::{Prefs, frame_data_for};
use eframe::egui;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use svr_analysis::punish_quality::Benchmark;
use svr_analysis::report::{GameFacts, GameInfo, Report, build, facts};
use svr_analysis::stats::Game;
use svr_core::types::VerdictReview;

/// What to report on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    /// The player, as the report calls them.
    pub player: String,
    pub games: Vec<GameInfo>,
    /// Other games of the same matchups: what punishes usually get.
    pub compare: Vec<PathBuf>,
    /// Games of the player that were left out because there were too many.
    pub left_out: usize,
}

/// What the analysis needs besides the replays.
#[derive(Clone, Debug, Default)]
pub struct Extras {
    pub prefs: Prefs,
    /// The coach's reviews in the open tabs, by replay.
    pub reviews: Vec<(PathBuf, Vec<VerdictReview>)>,
}

#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicUsize,
    total: usize,
    cancelled: AtomicBool,
}

impl Progress {
    /// How much is done, 0 to 1.
    pub fn share(&self) -> f32 {
        self.done.load(Ordering::Relaxed) as f32 / self.total.max(1) as f32
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Debug)]
pub struct Finished {
    pub player: String,
    pub report: Report,
    /// Games that couldn't be used, and why.
    pub skipped: Vec<(String, String)>,
    pub left_out: usize,
    pub took: Duration,
}

/// A report being made. Dropping it doesn't stop it: [`Progress::cancel`] does.
pub struct Running {
    pub player: String,
    pub progress: Arc<Progress>,
    result: Receiver<Finished>,
}

impl Running {
    pub fn start(ctx: &egui::Context, job: Job, extras: Extras) -> Result<Running, String> {
        let progress = Arc::new(Progress {
            total: job.games.len() + job.compare.len(),
            ..Progress::default()
        });
        let (send, result) = channel();
        let (player, shared, ctx) = (job.player.clone(), progress.clone(), ctx.clone());
        std::thread::Builder::new()
            .name("report".into())
            .spawn(move || {
                if let Some(done) = make(job, &extras, &shared, &|| ctx.request_repaint()) {
                    let _ = send.send(done); // (nobody waits any more: the view was closed)
                }
                ctx.request_repaint();
            })
            .map_err(|e| format!("can't start the report: {e}"))?;
        Ok(Running {
            player,
            progress,
            result,
        })
    }

    /// The report, once it's there; `Err` if making it failed.
    pub fn poll(&self) -> Option<Result<Finished, String>> {
        use std::sync::mpsc::TryRecvError;
        match self.result.try_recv() {
            Ok(f) => Some(Ok(f)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("making the report failed".into())),
        }
    }
}

/// Half the computer's threads, at most: the user goes on using it.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 6))
}

/// `work` on every item, on several threads; the results in the items' order. `None` when cancelled.
fn on_all<T: Sync, R: Send>(
    items: &[T],
    progress: &Progress,
    wake: &(dyn Fn() + Sync),
    work: impl Fn(&T) -> R + Sync,
) -> Option<Vec<R>> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|s| {
        for _ in 0..threads().min(items.len()) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(i) else { return };
                    if progress.cancelled.load(Ordering::Relaxed) {
                        return;
                    }
                    let r = work(item);
                    out.lock().unwrap_or_else(|e| e.into_inner()).push((i, r));
                    progress.done.fetch_add(1, Ordering::Relaxed);
                    wake();
                }
            });
        }
    });
    if progress.cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let mut out = out.into_inner().unwrap_or_else(|e| e.into_inner());
    out.sort_by_key(|(i, _)| *i);
    Some(out.into_iter().map(|(_, r)| r).collect())
}

/// Make the report (on the calling thread and helpers). `None` when it was cancelled.
pub fn make(job: Job, extras: &Extras, progress: &Progress, wake: &(dyn Fn() + Sync)) -> Option<Finished> {
    let start = Instant::now();
    let benches = on_all(&job.compare, progress, wake, |p| usual(p).unwrap_or_default())?;
    let mut bench = Benchmark::default();
    for b in benches {
        bench.merge(b);
    }
    let found = on_all(&job.games, progress, wake, |info| one(info, extras, &bench))?;
    let mut games: Vec<GameFacts> = Vec::new();
    let mut skipped = Vec::new();
    for (info, f) in job.games.iter().zip(found) {
        match f {
            Ok(f) => games.push(f),
            Err(e) => skipped.push((info.label.clone(), e)),
        }
    }
    Some(Finished {
        player: job.player,
        report: build(games, bench.games),
        skipped,
        left_out: job.left_out,
        took: start.elapsed(),
    })
}

/// One game's part of what is usual. The analyses have never seen every odd replay: a panic costs that
/// game, not the report.
fn usual(path: &Path) -> Option<Benchmark> {
    let replay = svr_replay::read_frames(path).ok()?;
    catch_unwind(AssertUnwindSafe(|| {
        let game = Game::from_replay(&replay);
        let mut b = Benchmark::default();
        b.add(&game, &svr_analysis::stats::compute(&game));
        b
    }))
    .ok()
}

fn one(info: &GameInfo, extras: &Extras, bench: &Benchmark) -> Result<GameFacts, String> {
    let replay = svr_replay::read_frames(&info.path).map_err(|e| e.to_string())?;
    let reviews = extras.reviews.iter().find(|(p, _)| *p == info.path);
    let reviews = reviews.map(|(_, r)| r.as_slice()).unwrap_or_default();
    catch_unwind(AssertUnwindSafe(|| {
        let (data, _) = frame_data_for(&extras.prefs, &replay);
        let settings = &extras.prefs.thresholds;
        facts(info.clone(), &replay, settings, data.as_deref(), bench, reviews)
    }))
    .map_err(|_| "the analysis failed on this replay".to_string())?
}
