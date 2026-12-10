//! `--video-check`: a dev self-test of the HQ video sync (6.3) on a test render whose frames carry
//! their video frame number as a barcode (see [`super::VideoSource::read_barcode`]; plan.md's 6.3
//! notes have the ffmpeg command that burns it in). It drives the shown tab's playback controller
//! the way the transport does and checks the picture's barcode against the controller's frame:
//!
//! 1. 20 random exact seeks,
//! 2. 30 steps forward, then 30 back,
//! 3. 1× playback: how far the frame `time-pos` named leads each picture (0–3 frames passes: mpv
//!    reports the frame it has queued, and the UI renders the picture a little later; see
//!    [`super::sync`]),
//! 4. a marker that pauses, reached at 2×.
//!
//! `SVR_VIDEO_DEBUG=1` logs what mpv reported for every UI frame, with the barcode on screen.

use super::VideoSource;
use crate::viewer::playback::PlaybackController;
use crate::viewer::tab::ViewerTab;
use std::time::{Duration, Instant};
use svr_core::Frame;

const SEEKS: u32 = 20;
const STEPS: u32 = 30;
const PLAY_PICTURES: u32 = 240;
const OP_TIMEOUT: Duration = Duration::from_secs(3);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Default)]
struct Tally {
    exact: u32,
    wrong: u32,
    timeouts: u32,
    ms: Vec<f64>,
}

impl Tally {
    fn summary(&mut self, n: u32) -> String {
        self.ms.sort_by(f64::total_cmp);
        let pct = |p: f64| {
            let i = ((self.ms.len() as f64 - 1.0) * p).round().max(0.0) as usize;
            self.ms.get(i).copied().unwrap_or(f64::NAN)
        };
        format!(
            "{}/{n} exact ({} wrong, {} timed out), p50 {:.0} ms, p95 {:.0} ms",
            self.exact,
            self.wrong,
            self.timeouts,
            pct(0.5),
            pct(0.95)
        )
    }
}

#[derive(Clone, Copy)]
enum Phase {
    Start,
    Seek { i: u32 },
    Step { i: u32 },
    Play { pictures: u32 },
    Marker { at: Frame },
}

pub struct SyncCheck {
    started: Instant,
    phase: Phase,
    /// The operation being waited for, and when it was sent.
    op: Option<Instant>,
    rng: u64,
    seeks: Tally,
    steps: Tally,
    /// Playback: pictures checked, wrong ones, times the controller went back.
    played: u32,
    /// Pictures by how many frames `time-pos` led them: 0, 1, 2, 3, anything else.
    leads: [u32; 5],
    play_back: u32,
    last: (u64, Frame),
    marker: Option<String>,
    notes: Vec<String>,
}

impl Default for SyncCheck {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            phase: Phase::Start,
            op: None,
            rng: 0x2545_f491_4f6c_dd1d,
            seeks: Tally::default(),
            steps: Tally::default(),
            played: 0,
            leads: [0; 5],
            play_back: 0,
            last: (0, Frame::MIN),
            marker: None,
            notes: Vec::new(),
        }
    }
}

/// The picture's frame from its barcode.
fn picture_frame(video: &VideoSource) -> Option<Frame> {
    let k = Frame::try_from(video.read_barcode()?).ok()?;
    Some(video.mapping().start_frame + k)
}

impl SyncCheck {
    /// Once per UI frame after the tab was shown. `Some` once finished: the summary, and whether
    /// everything was exact.
    pub fn update(&mut self, tab: &mut ViewerTab) -> Option<(String, bool)> {
        if self.started.elapsed() > TOTAL_TIMEOUT {
            let phase = self.phase_name();
            self.note(format!("timed out after {TOTAL_TIMEOUT:?} in the {phase}"));
            return Some(self.finish(false));
        }
        if let Some(e) = tab.video_error() {
            return Some((format!("video check failed: {e}"), false));
        }
        let mut marker_at = None;
        {
            let (pb, video) = tab.video_check_parts()?;
            let map = video.mapping();
            match self.phase {
                Phase::Start => {
                    if video.shown().is_some() {
                        self.phase = Phase::Seek { i: 0 };
                    }
                }
                Phase::Seek { i } => {
                    if self.wait(pb, video, Some(false)) {
                        let i = i + 1;
                        if i > SEEKS {
                            self.phase = Phase::Step { i: 0 };
                            pb.seek((map.start_frame + map.last_frame()) / 2);
                        } else {
                            self.phase = Phase::Seek { i };
                            let span = (map.last_frame() - map.start_frame).max(1) as u64;
                            self.rng = self.rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                            pb.pause();
                            pb.seek(map.start_frame + ((self.rng >> 33) % span) as Frame);
                        }
                        self.op = Some(Instant::now());
                    }
                }
                Phase::Step { i } => {
                    // the first wait is for the seek to the middle: not counted
                    if self.wait(pb, video, (i > 0).then_some(true)) {
                        let i = i + 1;
                        if i > 2 * STEPS {
                            self.phase = Phase::Play { pictures: 0 };
                            self.last = (video.pictures(), pb.frame());
                            pb.set_speed(1.0);
                            pb.play();
                        } else {
                            self.phase = Phase::Step { i };
                            if std::env::var_os("SVR_VIDEO_DEBUG").is_some() {
                                eprintln!("--- step {i}");
                            }
                            pb.step(if i <= STEPS { 1 } else { -1 });
                            self.op = Some(Instant::now());
                        }
                    }
                }
                Phase::Play { pictures } => {
                    let (seen, before) = self.last;
                    let mut pictures = pictures;
                    if video.pictures() != seen
                        && let (Some(shown), Some(picture)) = (video.shown(), picture_frame(video))
                    {
                        pictures += 1;
                        self.played += 1;
                        match usize::try_from(shown - picture) {
                            Ok(lead @ 0..=3) => self.leads[lead] += 1,
                            _ => {
                                self.leads[4] += 1;
                                self.note(format!("playing: time-pos said {shown}, picture is {picture}"));
                            }
                        }
                    }
                    if pb.frame() < before {
                        self.play_back += 1;
                    }
                    self.last = (video.pictures(), pb.frame());
                    self.phase = Phase::Play { pictures };
                    if pictures >= PLAY_PICTURES || !pb.is_playing() {
                        pb.pause();
                        marker_at = Some((pb.frame() + 150).min(pb.last_frame()));
                    }
                }
                Phase::Marker { at } => {
                    let late = self.op.is_some_and(|t| t.elapsed() > 2 * OP_TIMEOUT);
                    if !pb.is_playing() && video.is_settled(pb.frame()) || late {
                        let picture = picture_frame(video);
                        let ok = !late && pb.frame() == at && picture == Some(at);
                        self.marker = Some(format!(
                            "marker at {at}, reached at 2x: paused on {} showing {picture:?}: {}",
                            pb.frame(),
                            if ok { "ok" } else { "WRONG" }
                        ));
                        return Some(self.finish(ok));
                    }
                }
            }
        }
        if let Some(at) = marker_at {
            self.phase = Phase::Marker { at };
            tab.add_pause_marker(at);
            if let Some((pb, _)) = tab.video_check_parts() {
                pb.set_speed(2.0);
                pb.play();
            }
            self.op = Some(Instant::now());
        }
        None
    }

    fn note(&mut self, note: String) {
        if self.notes.len() < 8 {
            self.notes.push(note);
        }
    }

    /// Whether the operation in flight is done (or none is). `count` says where to count it:
    /// `Some(true)` steps, `Some(false)` seeks, `None` nowhere.
    fn wait(&mut self, pb: &PlaybackController, video: &VideoSource, count: Option<bool>) -> bool {
        let Some(sent) = self.op else { return true };
        let settled = video.is_settled(pb.frame());
        let timed_out = sent.elapsed() > OP_TIMEOUT;
        if !settled && !timed_out {
            return false;
        }
        self.op = None;
        let Some(step) = count else { return true };
        let ms = sent.elapsed().as_secs_f64() * 1000.0;
        let wanted = video.mapping().clamp(pb.frame());
        let picture = picture_frame(video);
        let note = if !settled {
            Some(format!("timed out going to {wanted}"))
        } else if picture != Some(wanted) {
            Some(format!("went to {wanted}, picture is {picture:?}"))
        } else {
            None
        };
        let tally = if step { &mut self.steps } else { &mut self.seeks };
        if !settled {
            tally.timeouts += 1;
        } else {
            tally.ms.push(ms);
            if note.is_none() {
                tally.exact += 1;
            } else {
                tally.wrong += 1;
            }
        }
        if let Some(n) = note {
            self.note(n);
        }
        true
    }

    fn phase_name(&self) -> &'static str {
        match self.phase {
            Phase::Start => "start (no picture)",
            Phase::Seek { .. } => "seeks",
            Phase::Step { .. } => "steps",
            Phase::Play { .. } => "playback",
            Phase::Marker { .. } => "marker",
        }
    }

    fn finish(&mut self, marker_ok: bool) -> (String, bool) {
        let ok = marker_ok
            && self.seeks.exact == SEEKS
            && self.steps.exact == 2 * STEPS
            && self.leads[4] == 0
            && self.play_back == 0
            && self.played > 0;
        let mut s = format!(
            "video check {}:\n  seeks: {}\n  steps: {}\n  playback: {} pictures; time-pos led the picture by 0 / 1 / 2 / 3 frames: {} / {} / {} / {}, other: {}; controller went back {} times\n  {}",
            if ok { "ok" } else { "FAILED" },
            self.seeks.summary(SEEKS),
            self.steps.summary(2 * STEPS),
            self.played,
            self.leads[0],
            self.leads[1],
            self.leads[2],
            self.leads[3],
            self.leads[4],
            self.play_back,
            self.marker.as_deref().unwrap_or("marker: not reached"),
        );
        for n in &self.notes {
            s.push_str("\n  ");
            s.push_str(n);
        }
        (s, ok)
    }
}
