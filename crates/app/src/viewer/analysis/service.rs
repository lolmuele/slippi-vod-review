//! The thread that analyses replays for the viewer's tabs (as 5.2's service does for events), and the
//! disc's frame data, read once per character and shared with the library's details panel.

use super::model::{self, GameAnalysis};
use crate::viewer::sources::threed::iso_path;
use crossbeam_channel::{Sender, unbounded};
use eframe::egui;
use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use svr_analysis::framedata::FrameData;
use svr_core::settings::{EventThresholds, Settings};
use svr_render3d::iso::GameFiles;

/// What an analysis depends on besides the replay.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prefs {
    pub thresholds: EventThresholds,
    /// The disc whose frame data is used, if there is one.
    pub iso: Option<PathBuf>,
}

impl Prefs {
    pub fn new(thresholds: EventThresholds, iso: Option<&Path>) -> Self {
        Self {
            thresholds,
            iso: iso_path(iso),
        }
    }

    pub fn from_settings(s: &Settings) -> Self {
        Self::new(s.events.clone(), s.iso_path.as_deref())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub path: PathBuf,
    pub prefs: Prefs,
}

pub type Outcome = Result<Arc<GameAnalysis>, String>;

/// Results kept for tabs to collect.
const KEEP: usize = 32;

#[derive(Default)]
struct Shared {
    worker: Option<Sender<(Request, egui::Context)>>,
    /// Newest last.
    done: Vec<(Request, Outcome)>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // What the locks guard is replaced whole, so a panic can't leave it half-written.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn shared() -> &'static Mutex<Shared> {
    static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();
    SHARED.get_or_init(Mutex::default)
}

/// Ask for an analysis; [`result`] has it later. `Err` if the thread can't be started.
pub fn request(ctx: &egui::Context, r: Request) -> Result<(), String> {
    let mut s = lock(shared());
    // (the file may have changed since)
    s.done.retain(|(d, _)| *d != r);
    if s.worker.is_none() {
        let (send, jobs) = unbounded::<(Request, egui::Context)>();
        std::thread::Builder::new()
            .name("analysis".into())
            .spawn(move || {
                for (r, wake) in jobs {
                    let known = lock(shared()).done.iter().any(|(d, _)| *d == r);
                    if !known {
                        let outcome = analyse(&r);
                        let mut s = lock(shared());
                        if s.done.len() >= KEEP {
                            s.done.drain(..1);
                        }
                        s.done.push((r, outcome));
                    }
                    wake.request_repaint();
                }
            })
            .map_err(|e| format!("can't start the analysis: {e}"))?;
        s.worker = Some(send);
    }
    let sent = s.worker.as_ref().map(|w| w.send((r, ctx.clone())));
    match sent {
        Some(Ok(())) => Ok(()),
        _ => Err("the analysis stopped working".into()),
    }
}

/// The answer to `r`, once there is one.
pub fn result(r: &Request) -> Option<Outcome> {
    let s = lock(shared());
    s.done.iter().find(|(d, _)| d == r).map(|(_, o)| o.clone())
}

fn analyse(r: &Request) -> Outcome {
    let replay = svr_replay::read_frames(&r.path).map_err(|e| e.to_string())?;
    analyse_replay(&replay, &r.prefs).map(Arc::new)
}

/// Analyse a replay that has been read (on a background thread).
pub fn analyse_replay(replay: &svr_replay::Replay, prefs: &Prefs) -> Result<GameAnalysis, String> {
    catch_unwind(AssertUnwindSafe(|| {
        let (data, problem) = frame_data_for(prefs, replay);
        let mut found = model::compute(replay, &prefs.thresholds, data.as_deref());
        found.no_frame_data = problem;
        found
    }))
    .map_err(|_| "the analysis failed on this replay".to_string())
}

/// The disc's frame data of a replay's characters, or why there is none (neither without a disc).
pub fn frame_data_for(
    prefs: &Prefs,
    replay: &svr_replay::Replay,
) -> (Option<Arc<FrameData>>, Option<String>) {
    match &prefs.iso {
        Some(iso) => match frame_data(iso, &model::characters(replay)) {
            Ok(d) => (Some(d), None),
            Err(e) => (None, Some(e)),
        },
        None => (None, None),
    }
}

/// The frame data read so far, and the disc it is from.
type FromDisc = (PathBuf, Arc<FrameData>);

/// The frame data of these characters (internal ids) from the disc, read when first needed.
fn frame_data(iso: &Path, characters: &BTreeSet<u8>) -> Result<Arc<FrameData>, String> {
    static READ: OnceLock<Mutex<Option<FromDisc>>> = OnceLock::new();
    let mut read = lock(READ.get_or_init(Mutex::default));
    let mut data = match read.take() {
        Some((from, data)) if from == iso => data,
        _ => Arc::default(),
    };
    let missing: Vec<u8> = characters
        .iter()
        .copied()
        .filter(|&c| data.get(c).is_none())
        .collect();
    let mut problem = None;
    if !missing.is_empty() {
        match GameFiles::open_iso(iso) {
            Ok(mut files) => {
                for c in missing {
                    // (without one character's data the other's still helps)
                    if let Err(e) = Arc::make_mut(&mut data).add(&mut files, c) {
                        problem = Some(e.to_string());
                    }
                }
            }
            Err(e) => problem = Some(e.to_string()),
        }
    }
    *read = Some((iso.to_path_buf(), data.clone()));
    match problem {
        Some(e) if data.characters().next().is_none() => Err(e),
        _ => Ok(data),
    }
}
