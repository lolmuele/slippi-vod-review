//! Keeping mpv on the playback controller's frame (6.3). Pure logic, no mpv: [`VideoSync`] takes
//! what the controller wants (via [`FrameSource`](crate::viewer::playback::FrameSource)) and what
//! mpv reported, and answers with the mpv commands to send and the frame mpv is showing.
//!
//! - Paused, the controller is the master: any difference between its frame and the picture is
//!   fixed with an **exact seek** to the frame (also for −1 steps: `frame-back-step` stalled in R0b).
//! - Playing, mpv is the master: it plays at the controller's speed, and the controller follows
//!   the frame of each picture mpv renders ([`SourceClock::At`]). While a seek is in flight it
//!   waits ([`SourceClock::Waiting`]).
//! - A picture's frame comes from mpv's `time-pos` read right after rendering it, but a picture
//!   rendered while mpv says it's seeking can't be trusted: measured with `--video-check`, it is
//!   sometimes the target and sometimes a redraw of the *old* picture, and in both cases mpv may
//!   then end the seek (`time-pos` the target) without rendering anything more, leaving the old
//!   picture on screen. So when no picture follows within [`CONFIRM_AFTER`] of the seek's end,
//!   the same seek is sent again ([`RETRIES`] times, then `time-pos` is believed).
//! - While playing, `time-pos` is the frame mpv has queued, 1–2 frames (≤ 33 ms) ahead of the
//!   picture on screen (measured with `--video-check`); mpv has no property for the picture's
//!   own timestamp. So during playback the controller leads the picture by that much; paused,
//!   stepped and seeked frames, and marker pauses, are exact.

use crate::viewer::playback::SourceClock;
use std::time::Duration;
use svr_core::Frame;
use svr_core::msg::RenderInfo;

/// Seek this far past a frame's timestamp: mpv's hr-seek shows the frame at the target (it keeps
/// frames up to 5 ms before it), and the margin absorbs timestamp rounding. Same value as R0b.
const SEEK_EPSILON: f64 = 0.0005;

/// How long to wait after a seek ends for its picture, when the last one rendered came while
/// mpv was still seeking (see the module docs).
pub const CONFIRM_AFTER: Duration = Duration::from_millis(50);

/// Seeks sent again when the seek ended without a picture we can trust.
const RETRIES: u32 = 2;

/// Pictures rendered after a seek that weren't its frame before giving up waiting for it (a file
/// whose frames aren't where the sidecar says; playback goes on from what mpv shows).
const GIVE_UP_AFTER: u32 = 3;

/// Where a render's frames are: video frame `k` shows replay frame `start_frame + k`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mapping {
    pub start_frame: Frame,
    pub frame_count: u32,
    pub fps: u32,
}

impl Mapping {
    pub fn from_info(info: &RenderInfo) -> Self {
        Self {
            start_frame: info.start_frame,
            frame_count: info.frame_count,
            fps: info.fps.max(1),
        }
    }

    /// The last replay frame the video shows.
    pub fn last_frame(&self) -> Frame {
        let count = Frame::try_from(self.frame_count.max(1)).unwrap_or(Frame::MAX);
        self.start_frame.saturating_add(count - 1)
    }

    /// The nearest frame the video has.
    pub fn clamp(&self, frame: Frame) -> Frame {
        frame.clamp(self.start_frame, self.last_frame())
    }

    /// The time to give mpv's exact seek to show `frame` (clamped to the video).
    pub fn seek_time(&self, frame: Frame) -> f64 {
        let k = f64::from(self.clamp(frame)) - f64::from(self.start_frame);
        k / f64::from(self.fps) + SEEK_EPSILON
    }

    /// The replay frame of the picture at `time` (mpv's `time-pos`).
    pub fn frame_at(&self, time: f64) -> Option<Frame> {
        if !time.is_finite() {
            return None;
        }
        let k = (time * f64::from(self.fps)).round();
        let k = k.clamp(f64::from(Frame::MIN), f64::from(Frame::MAX)) as Frame;
        Some(self.start_frame.saturating_add(k))
    }
}

/// Something to tell mpv.
#[derive(Clone, Debug, PartialEq)]
pub enum MpvCommand {
    /// `seek <time> absolute+exact`.
    Seek(f64),
    /// The `pause` property.
    Pause(bool),
    /// The `speed` property.
    Speed(f32),
}

/// What mpv reported this UI frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Observed {
    /// A new picture was rendered this UI frame.
    pub rendered: bool,
    /// mpv's `time-pos`, read after rendering.
    pub time: Option<f64>,
    /// mpv's `seeking` property (read with `time`).
    pub seeking: bool,
    /// mpv's `pause` property (mpv also pauses itself at the end of the file).
    pub paused: bool,
    /// mpv's `eof-reached`: the video ended (shorter than the replay).
    pub eof: bool,
    /// When this was read (any fixed start).
    pub now: Duration,
}

#[derive(Clone, Copy, Debug)]
struct InFlight {
    target: Frame,
    /// Pictures rendered since that weren't the target.
    misses: u32,
    /// Times it was sent again.
    retries: u32,
}

#[derive(Debug)]
pub struct VideoSync {
    map: Mapping,
    /// The frame of the last picture rendered.
    shown: Option<Frame>,
    /// The exact seek in flight.
    seeking: Option<InFlight>,
    /// A picture was rendered while mpv was seeking, and when the seek was first seen over: it's
    /// taken as the target if no new picture comes within [`CONFIRM_AFTER`] of that.
    unconfirmed: Option<Option<Duration>>,
    /// What mpv last reported.
    paused: bool,
    eof: bool,
    /// The speed last sent to mpv.
    speed: f32,
    /// The controller's state at the last [`VideoSync::clock`].
    playing: bool,
    out: Vec<MpvCommand>,
}

impl VideoSync {
    /// For a file mpv has just loaded, paused, at speed 1.
    pub fn new(map: Mapping) -> Self {
        Self {
            map,
            shown: None,
            seeking: None,
            unconfirmed: None,
            paused: true,
            eof: false,
            speed: 1.0,
            playing: false,
            out: Vec::new(),
        }
    }

    pub fn mapping(&self) -> Mapping {
        self.map
    }

    /// The frame of the picture on screen, once mpv rendered one.
    pub fn shown(&self) -> Option<Frame> {
        self.shown
    }

    /// A picture's frame is still to be confirmed: the UI must come back within
    /// [`CONFIRM_AFTER`] even if nothing else asks for a repaint.
    pub fn confirming(&self) -> bool {
        self.unconfirmed.is_some()
    }

    /// The picture shows `frame` (or the video's nearest) and no seek is in flight.
    pub fn is_settled(&self, frame: Frame) -> bool {
        self.seeking.is_none() && self.shown == Some(self.map.clamp(frame))
    }

    /// The commands to send to mpv, in order.
    pub fn take_commands(&mut self) -> Vec<MpvCommand> {
        std::mem::take(&mut self.out)
    }

    /// A seek mpv refused (sent before the file was loaded): ask again on the next frame.
    pub fn seek_failed(&mut self) {
        self.seeking = None;
        self.shown = None;
    }

    /// Take in what mpv reported (call once per UI frame, before the controller's tick).
    pub fn observe(&mut self, o: Observed) {
        self.paused = o.paused;
        self.eof = o.eof;
        if o.seeking {
            if o.rendered {
                self.unconfirmed = Some(None);
            }
            return;
        }
        if !o.rendered {
            match self.unconfirmed {
                Some(None) => {
                    self.unconfirmed = Some(Some(o.now));
                    return;
                }
                Some(Some(ended)) if o.now.saturating_sub(ended) >= CONFIRM_AFTER => {
                    self.unconfirmed = None;
                    // The picture on screen may be the old one: ask for the target again.
                    if let Some(s) = &mut self.seeking
                        && s.retries < RETRIES
                    {
                        s.retries += 1;
                        let time = self.map.seek_time(s.target);
                        self.out.push(MpvCommand::Seek(time));
                        return;
                    }
                }
                _ => return,
            }
        }
        self.unconfirmed = None;
        let Some(frame) = o.time.and_then(|t| self.map.frame_at(t)) else {
            return;
        };
        self.shown = Some(frame);
        if let Some(s) = &mut self.seeking {
            if frame == s.target {
                self.seeking = None;
            } else {
                s.misses += 1;
                if s.misses >= GIVE_UP_AFTER {
                    self.seeking = None;
                }
            }
        }
    }

    /// The controller jumped (seek, step, skip, loop, a new source): show `frame` exactly.
    pub fn on_seek(&mut self, frame: Frame) {
        self.seek(self.map.clamp(frame));
    }

    fn seek(&mut self, target: Frame) {
        self.seeking = Some(InFlight {
            target,
            misses: 0,
            retries: 0,
        });
        self.eof = false;
        self.out.push(MpvCommand::Seek(self.map.seek_time(target)));
    }

    /// The controller's state, every tick: match mpv's pause and speed to it, and say where
    /// playback is when mpv is the clock.
    pub fn clock(&mut self, playing: bool, speed: f32) -> SourceClock {
        self.playing = playing;
        if speed != self.speed {
            self.speed = speed;
            self.out.push(MpvCommand::Speed(speed));
        }
        if playing && self.eof {
            // Past the end of the video: the controller's real time takes over (mpv stays put).
            return SourceClock::Real;
        }
        if self.paused == playing {
            self.paused = !playing;
            self.out.push(MpvCommand::Pause(!playing));
        }
        match (self.shown, self.seeking) {
            (Some(frame), None) => SourceClock::At(frame),
            _ => SourceClock::Waiting,
        }
    }

    /// The controller's frame, every tick (after [`VideoSync::clock`]). Paused, the picture is
    /// brought to it; playing, mpv decides (only a first picture is asked for).
    pub fn render_frame(&mut self, frame: Frame) {
        let target = self.map.clamp(frame);
        if self.playing {
            if self.shown.is_none() && self.seeking.is_none() {
                self.seek(target);
            }
            return;
        }
        match self.seeking {
            Some(s) if s.target == target => {}
            None if self.shown == Some(target) => {}
            _ => self.seek(target),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: Mapping = Mapping {
        start_frame: -123,
        frame_count: 1000,
        fps: 60,
    };

    fn rendered(time: f64, paused: bool) -> Observed {
        Observed {
            now: Duration::ZERO,
            rendered: true,
            time: Some(time),
            seeking: false,
            paused,
            eof: false,
        }
    }

    /// mpv showing frame `f` (as `time-pos` after rendering it).
    fn time_of(f: Frame) -> f64 {
        f64::from(f + 123) / 60.0
    }

    fn seeks(cmds: &[MpvCommand]) -> Vec<Frame> {
        cmds.iter()
            .filter_map(|c| match c {
                MpvCommand::Seek(t) => MAP.frame_at(*t),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn mapping() {
        assert_eq!(MAP.last_frame(), 876);
        assert_eq!(MAP.clamp(-500), -123);
        assert_eq!(MAP.clamp(5000), 876);
        // Frame 0 is video frame 123: just after its timestamp.
        assert!((MAP.seek_time(0) - (123.0 / 60.0 + 0.0005)).abs() < 1e-9);
        assert_eq!(MAP.seek_time(-200), SEEK_EPSILON);
        for f in [-123, -1, 0, 1, 89, 876] {
            assert_eq!(MAP.frame_at(MAP.seek_time(f)), Some(f));
            assert_eq!(MAP.frame_at(time_of(f)), Some(f));
            // mpv's times are rounded (1/15360 s timebase in our MP4s, µs in its API).
            assert_eq!(MAP.frame_at(time_of(f) + 0.0004), Some(f));
            assert_eq!(MAP.frame_at(time_of(f) - 0.0004), Some(f));
        }
        assert_eq!(MAP.frame_at(f64::NAN), None);
        let empty = Mapping {
            frame_count: 0,
            ..MAP
        };
        assert_eq!(empty.last_frame(), -123);
        let info = RenderInfo {
            start_frame: -123,
            frame_count: 10,
            fps: 0,
            verified: true,
            padded_head: 0,
            padded_tail: 0,
        };
        assert_eq!(Mapping::from_info(&info).fps, 1);
    }

    #[test]
    fn paused_the_picture_follows_the_controller_with_exact_seeks() {
        let mut s = VideoSync::new(MAP);
        assert_eq!(s.clock(false, 1.0), SourceClock::Waiting);
        s.render_frame(0);
        assert_eq!(s.take_commands(), vec![MpvCommand::Seek(MAP.seek_time(0))]);
        // In flight: asked again, nothing new is sent.
        s.render_frame(0);
        assert!(s.take_commands().is_empty());
        assert!(!s.is_settled(0));
        s.observe(rendered(time_of(0), true));
        assert!(s.is_settled(0));
        assert_eq!(s.shown(), Some(0));
        // ±1 steps are exact seeks both ways (never frame-back-step).
        for f in [1, 0, -1, 0, 1] {
            s.on_seek(f);
            s.render_frame(f);
            assert_eq!(seeks(&s.take_commands()), vec![f]);
            s.observe(rendered(time_of(f), true));
            assert!(s.is_settled(f));
        }
        // Settled: nothing to do.
        s.clock(false, 1.0);
        s.render_frame(1);
        assert!(s.take_commands().is_empty());
    }

    #[test]
    fn a_newer_seek_replaces_one_in_flight() {
        let mut s = VideoSync::new(MAP);
        s.render_frame(10);
        s.render_frame(20); // scrubbing
        assert_eq!(seeks(&s.take_commands()), vec![10, 20]);
        // The first seek's picture arrives: not the one wanted.
        s.observe(rendered(time_of(10), true));
        assert!(!s.is_settled(20));
        s.render_frame(20);
        assert!(s.take_commands().is_empty());
        s.observe(rendered(time_of(20), true));
        assert!(s.is_settled(20));
    }

    #[test]
    fn renders_while_mpv_seeks_are_ignored() {
        let mut s = VideoSync::new(MAP);
        s.render_frame(5);
        s.observe(rendered(time_of(5), true));
        s.on_seek(40);
        // A redraw of the old picture while time-pos already names the target.
        s.observe(Observed {
            seeking: true,
            ..rendered(time_of(40), true)
        });
        assert!(!s.is_settled(40));
        assert_eq!(s.shown(), Some(5));
        s.observe(rendered(time_of(40), true));
        assert!(s.is_settled(40));
    }

    #[test]
    fn a_seek_that_ends_without_a_trusted_picture_is_sent_again() {
        let at = |ms: u64, o: Observed| Observed {
            now: Duration::from_millis(ms),
            ..o
        };
        let quiet = |time| Observed {
            rendered: false,
            ..rendered(time, true)
        };
        let while_seeking = |time| Observed {
            seeking: true,
            ..rendered(time, true)
        };
        let mut s = VideoSync::new(MAP);
        s.render_frame(5);
        s.observe(rendered(time_of(5), true));
        s.on_seek(41);
        s.take_commands();
        // A picture while mpv seeks (the target, or a redraw of frame 5: no way to tell)...
        s.observe(at(0, while_seeking(time_of(41))));
        assert!(!s.is_settled(41) && s.confirming());
        // ...then mpv says it's done and renders nothing more.
        s.observe(at(100, quiet(time_of(41))));
        s.observe(at(130, quiet(time_of(41))));
        assert!(s.take_commands().is_empty());
        s.observe(at(150, quiet(time_of(41))));
        // The same seek again; still not settled.
        assert_eq!(seeks(&s.take_commands()), vec![41]);
        assert!(!s.is_settled(41) && !s.confirming());
        assert_eq!(s.shown(), Some(5));
        // This time a picture comes after the seek: settled.
        s.observe(at(200, rendered(time_of(41), true)));
        assert!(s.is_settled(41));

        // Never a trusted picture: after the retries, time-pos is believed.
        s.on_seek(42);
        s.take_commands();
        let mut t = 300;
        for _ in 0..RETRIES {
            s.observe(at(t, while_seeking(time_of(42))));
            s.observe(at(t + 10, quiet(time_of(42))));
            s.observe(at(t + 60, quiet(time_of(42))));
            assert_eq!(seeks(&s.take_commands()), vec![42]);
            t += 100;
        }
        s.observe(at(t, while_seeking(time_of(42))));
        s.observe(at(t + 10, quiet(time_of(42))));
        s.observe(at(t + 60, quiet(time_of(42))));
        assert!(s.take_commands().is_empty());
        assert!(s.is_settled(42));
        // Later frames without pictures change nothing.
        s.observe(at(t + 500, quiet(time_of(99))));
        assert_eq!(s.shown(), Some(42));
    }

    #[test]
    fn playing_mpv_is_the_clock() {
        let mut s = VideoSync::new(MAP);
        s.render_frame(0);
        s.observe(rendered(time_of(0), true));
        s.take_commands();
        // Play at 2×: mpv is told, and its pictures move the controller.
        assert_eq!(s.clock(true, 2.0), SourceClock::At(0));
        assert_eq!(
            s.take_commands(),
            vec![MpvCommand::Speed(2.0), MpvCommand::Pause(false)]
        );
        s.render_frame(0);
        for f in [2, 4, 6] {
            s.observe(rendered(time_of(f), false));
            assert_eq!(s.clock(true, 2.0), SourceClock::At(f));
            // The controller's frame lags mpv's by a tick: no seeks while playing.
            s.render_frame(f - 2);
        }
        assert!(s.take_commands().is_empty());
        // Pause: mpv may show one more picture; the controller's frame wins.
        assert_eq!(s.clock(false, 2.0), SourceClock::At(6));
        assert_eq!(s.take_commands(), vec![MpvCommand::Pause(true)]);
        s.observe(rendered(time_of(7), true));
        s.clock(false, 2.0);
        s.render_frame(6);
        assert_eq!(seeks(&s.take_commands()), vec![6]);
    }

    #[test]
    fn a_seek_while_playing_waits_for_its_picture() {
        let mut s = VideoSync::new(MAP);
        s.render_frame(0);
        s.observe(rendered(time_of(0), true));
        s.clock(true, 1.0);
        s.take_commands();
        s.on_seek(600);
        assert_eq!(seeks(&s.take_commands()), vec![600]);
        assert_eq!(s.clock(true, 1.0), SourceClock::Waiting);
        s.render_frame(600);
        assert!(s.take_commands().is_empty());
        // Old pictures still coming: wait.
        s.observe(rendered(time_of(1), false));
        assert_eq!(s.clock(true, 1.0), SourceClock::Waiting);
        s.observe(rendered(time_of(600), false));
        assert_eq!(s.clock(true, 1.0), SourceClock::At(600));
    }

    #[test]
    fn gives_up_on_a_seek_that_never_lands() {
        let mut s = VideoSync::new(MAP);
        s.on_seek(100);
        s.clock(true, 1.0);
        for f in [101, 102] {
            s.observe(rendered(time_of(f), false));
            assert_eq!(s.clock(true, 1.0), SourceClock::Waiting);
        }
        s.observe(rendered(time_of(103), false));
        assert_eq!(s.clock(true, 1.0), SourceClock::At(103));
    }

    #[test]
    fn the_first_picture_is_asked_for_even_while_playing() {
        let mut s = VideoSync::new(MAP);
        assert_eq!(s.clock(true, 1.0), SourceClock::Waiting);
        s.render_frame(300);
        assert_eq!(
            s.take_commands(),
            vec![MpvCommand::Pause(false), MpvCommand::Seek(MAP.seek_time(300))]
        );
        // mpv refused (file not loaded yet): asked again.
        s.seek_failed();
        s.clock(true, 1.0);
        s.render_frame(300);
        assert_eq!(seeks(&s.take_commands()), vec![300]);
    }

    #[test]
    fn past_the_end_of_the_video_real_time_takes_over() {
        let mut s = VideoSync::new(MAP);
        s.render_frame(870);
        s.observe(rendered(time_of(870), true));
        s.clock(true, 1.0);
        s.take_commands();
        s.observe(Observed {
            rendered: true,
            time: Some(time_of(876)),
            seeking: false,
            paused: true, // mpv paused itself at the end
            eof: true,
            now: Duration::ZERO,
        });
        assert_eq!(s.clock(true, 1.0), SourceClock::Real);
        // mpv isn't told to play again (it would only stop again).
        assert!(s.take_commands().is_empty());
        // Frames past the video show its last picture: no seeks for them.
        s.clock(false, 1.0);
        s.take_commands();
        s.render_frame(950);
        assert!(s.take_commands().is_empty());
        assert!(s.is_settled(950));
        // A seek back clears the end.
        s.on_seek(0);
        s.observe(rendered(time_of(0), true));
        assert_eq!(s.clock(true, 1.0), SourceClock::At(0));
        assert_eq!(s.take_commands().last(), Some(&MpvCommand::Pause(false)));
    }

    #[test]
    fn mpv_pausing_itself_is_noticed() {
        let mut s = VideoSync::new(MAP);
        s.render_frame(0);
        s.observe(rendered(time_of(0), true));
        s.clock(true, 1.0);
        s.take_commands();
        // Something else paused mpv (not the end): it's told to play again.
        s.observe(Observed {
            paused: true,
            ..Observed::default()
        });
        s.clock(true, 1.0);
        assert_eq!(s.take_commands(), vec![MpvCommand::Pause(false)]);
    }
}
