//! One render, start to finish: playback Dolphin dumps the whole game in real time, is stopped
//! once it shows the last frame, the dump is checked ([`super::sync`]) and ffmpeg makes the final
//! video in the cache. Runs on the render thread; `cancel` is checked throughout.

use super::cache::{RenderCache, sha256_hex};
use super::cout::{self, CoutLine};
use super::display::VirtualDisplay;
use super::ffmpeg::{self, Encode};
use super::sync::{self, FrameLog};
use crate::comm::CommFile;
use crate::launch::{DumpTarget, EnvChange, LaunchSpec, interrupt};
use crate::userdir::{Profile, UserDir};
use crossbeam_channel::{RecvTimeoutError, unbounded};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use svr_core::Frame;
use svr_core::msg::RenderState;

/// How long Dolphin may take to show its first frame, or the next one.
const STALL_LIMIT: Duration = Duration::from_secs(90);
/// How long Dolphin gets to finish its dump after being stopped (R1: 0.2–0.3 s; 4.4 s seen on Xvfb).
const STOP_LIMIT: Duration = Duration::from_secs(30);
/// Progress is reported at most this often.
const REPORT_EVERY: Duration = Duration::from_millis(200);

const DUMP_NAME: &str = "dump";

/// A render to do. Dolphin and the ISO were found and checked by the service.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub replay: PathBuf,
    pub dolphin: PathBuf,
    pub iso: PathBuf,
    pub hidden: bool,
}

/// Where a render's files go.
#[derive(Clone, Debug)]
pub struct Places {
    pub cache: RenderCache,
    /// A Dolphin user folder only renders use (the Watch one may be open at the same time).
    pub user: UserDir,
    /// Slippi Launcher's playback user folder, to seed ours from.
    pub launcher_user: Option<PathBuf>,
    pub comm_dir: PathBuf,
}

/// A Dolphin that is stopped (cleanly if it can be) when dropped.
struct Running(Child);

impl Running {
    /// Interrupt Dolphin and wait for it to finish its dump. `false` if it had to be killed.
    fn stop(&mut self) -> bool {
        if matches!(self.0.try_wait(), Ok(Some(_))) {
            return true;
        }
        let _ = interrupt(&self.0);
        let start = Instant::now();
        while start.elapsed() < STOP_LIMIT {
            if matches!(self.0.try_wait(), Ok(Some(_))) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
        false
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop();
    }
}

enum Stop {
    Cancelled,
    Failed(String),
}

impl From<String> for Stop {
    fn from(s: String) -> Self {
        Stop::Failed(s)
    }
}

/// Render `job`, reporting progress. Returns the final state: `Done`, `Failed` or `Cancelled`.
pub fn run(job: &Job, places: &Places, cancel: &AtomicBool, report: &dyn Fn(RenderState)) -> RenderState {
    let hash = match sha256_hex(&job.replay) {
        Ok(h) => h,
        Err(e) => return RenderState::Failed(format!("couldn't read the replay: {e}")),
    };
    if let Some((video, info)) = places.cache.lookup(&hash) {
        return RenderState::Done { video, info };
    }
    let work = places.cache.work_dir(&hash);
    let result = render(job, places, &hash, &work, cancel, report);
    let _ = std::fs::remove_dir_all(&work);
    match result {
        Ok(state) => state,
        Err(Stop::Cancelled) => RenderState::Cancelled,
        Err(Stop::Failed(e)) => RenderState::Failed(e),
    }
}

fn render(
    job: &Job,
    places: &Places,
    hash: &str,
    work: &std::path::Path,
    cancel: &AtomicBool,
    report: &dyn Fn(RenderState),
) -> Result<RenderState, Stop> {
    let ffmpeg = ffmpeg::find().ok_or("ffmpeg isn't installed (it makes the final video)".to_string())?;
    report(RenderState::Starting);
    let _ = std::fs::remove_dir_all(work);
    std::fs::create_dir_all(work).map_err(|e| format!("couldn't create {}: {e}", work.display()))?;
    places
        .user
        .prepare(Profile::Dump, places.launcher_user.as_deref())
        .map_err(|e| format!("couldn't set up {}: {e}", places.user.root.display()))?;
    // The end frame makes Dolphin wait at the end instead of playing on (into the dump) while
    // it's being stopped.
    let last = svr_replay::read_overview(&job.replay)
        .ok()
        .and_then(|o| o.last_frame)
        .ok_or_else(|| "couldn't read the replay's length".to_string())?;
    let comm = CommFile::normal(&job.replay, Some(sync::REQUEST_START), Some(last));
    let comm_path = places.comm_dir.join(format!("render-{}.json", comm.command_id));
    comm.write(&comm_path)
        .map_err(|e| format!("couldn't write {}: {e}", comm_path.display()))?;
    let display = if job.hidden {
        Some(VirtualDisplay::start().map_err(|e| format!("couldn't start a hidden display: {e}"))?)
    } else {
        None
    };
    let mut env = Vec::new();
    if let Some(d) = &display {
        env.push(EnvChange::Set("DISPLAY".into(), d.name.clone().into()));
        env.push(EnvChange::Remove("WAYLAND_DISPLAY".into()));
    }
    let spec = LaunchSpec {
        dolphin: job.dolphin.clone(),
        user_dir: places.user.root.clone(),
        iso: job.iso.clone(),
        comm: comm_path.clone(),
        dump: Some(DumpTarget {
            output_dir: work.to_path_buf(),
            base_name: DUMP_NAME.into(),
        }),
        env,
    };
    let result = dump(&spec, last, cancel, report);
    let _ = std::fs::remove_file(&comm_path);
    drop(display);
    let (log, game_end) = result?;

    let avi = work.join(format!("{DUMP_NAME}.avi"));
    let wav = work.join(format!("{DUMP_NAME}.wav"));
    let failed = |what: &str, e: std::io::Error| match e.kind() {
        std::io::ErrorKind::Interrupted => Stop::Cancelled,
        _ => Stop::Failed(format!("{what}: {e}")),
    };
    let dumped = ffmpeg::run(&ffmpeg, &ffmpeg::count_args(&avi), cancel, |_| {})
        .map_err(|e| failed("couldn't read Dolphin's dump", e))?;
    let info = sync::check(&log, game_end, dumped)?;
    let total = info.frame_count;
    report(RenderState::Encoding { done: 0, total });
    let part = work.join("video.mp4");
    let encode = Encode {
        video: avi,
        audio: wav.is_file().then_some(wav),
        out: part.clone(),
        head: info.padded_head,
        tail: info.padded_tail,
        frames: total,
        fps: info.fps,
    };
    let mut last_report = Instant::now();
    ffmpeg::run(&ffmpeg, &encode.args(), cancel, |done| {
        if last_report.elapsed() >= REPORT_EVERY {
            last_report = Instant::now();
            report(RenderState::Encoding { done, total });
        }
    })
    .map_err(|e| failed("couldn't make the video", e))?;
    let video = places.cache.video(hash);
    std::fs::rename(&part, &video).map_err(|e| format!("couldn't move the video into the cache: {e}"))?;
    places
        .cache
        .store_info(hash, &info)
        .map_err(|e| format!("couldn't write the video's sidecar: {e}"))?;
    Ok(RenderState::Done { video, info })
}

/// Run Dolphin until it shows the game's last frame (`last`, or where Dolphin says the game ends
/// if that's sooner). Returns what it showed and that frame.
fn dump(
    spec: &LaunchSpec,
    last: Frame,
    cancel: &AtomicBool,
    report: &dyn Fn(RenderState),
) -> Result<(FrameLog, Frame), Stop> {
    let mut child = spec
        .spawn()
        .map_err(|e| format!("couldn't start {}: {e}", spec.dolphin.display()))?;
    let stdout = child.stdout.take();
    let mut dolphin = Running(child);
    let (tx, rx) = unbounded();
    if let Some(out) = stdout {
        std::thread::Builder::new()
            .name("svc-dolphin-cout".into())
            .spawn(move || {
                for line in BufReader::new(out).split(b'\n') {
                    let Ok(line) = line else { break };
                    let parsed = cout::parse(&line);
                    if parsed != CoutLine::Other && tx.send(parsed).is_err() {
                        break;
                    }
                }
            })
            .map_err(|e| format!("couldn't read Dolphin's output: {e}"))?;
    }
    let mut log = FrameLog::default();
    let mut game_end = None;
    let mut last_frame_at = Instant::now();
    let mut last_report: Option<Instant> = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Stop::Cancelled);
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(CoutLine::GameEndFrame(n)) => game_end = Some(n.min(last)),
            Ok(CoutLine::CurrentFrame(f)) => {
                log.push(f);
                last_frame_at = Instant::now();
                if let Some(end) = game_end {
                    if f >= end {
                        break;
                    }
                    if last_report.is_none_or(|t| t.elapsed() >= REPORT_EVERY) {
                        last_report = Some(Instant::now());
                        report(RenderState::Dumping { frame: f, last: end });
                    }
                }
            }
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => {
                if last_frame_at.elapsed() > STALL_LIMIT {
                    return Err(Stop::Failed(match log.last {
                        None => "Dolphin didn't start playing the replay".into(),
                        Some(f) => format!("Dolphin stopped at frame {f}"),
                    }));
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Stop::Failed(match log.last {
                    None => "Dolphin closed before playing the replay".into(),
                    Some(f) => format!("Dolphin closed at frame {f}, before the end of the game"),
                }));
            }
        }
    }
    let Some(end) = game_end else {
        return Err(Stop::Failed("Dolphin didn't say where the game ends".into()));
    };
    if !dolphin.stop() {
        return Err(Stop::Failed(
            "Dolphin didn't stop when asked; its dump is unusable".into(),
        ));
    }
    Ok((log, end))
}
