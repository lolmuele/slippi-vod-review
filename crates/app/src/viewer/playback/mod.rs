//! The playback controller (2.1): the single source of truth for one viewer tab's time.
//!
//! Pure logic, no egui. The UI calls [`PlaybackController::tick`] once per UI frame with the
//! active [`FrameSource`]; the controller turns real time × speed into whole Slippi frames
//! (never exposing fractional frames), clamps to the replay, waits for sources that aren't
//! ready (buffering), and queues [`PlaybackEvent`]s. While [`PlaybackController::is_animating`]
//! the UI must keep repainting.
//!
//! Frames reached by playback are reported with [`PlaybackEvent::Crossed`], so marker actions
//! (3.4) fire even when 2× speed skips past a frame. Seeks, steps and skips move the frame
//! without crossing anything: they never fire marker actions.

use std::time::{Duration, Instant};
use svr_core::Frame;
use svr_core::consts::{FPS, SPEED_PRESETS};

/// Monotonic time, injected so tests (and marker auto-resume, 3.4) are deterministic.
pub trait Clock {
    /// Time since an arbitrary, fixed start.
    fn now(&self) -> Duration;
}

/// The real clock.
pub struct SystemClock(Instant);

impl Default for SystemClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}

/// Something that shows frames: the 2D renderer (2.2) or HQ video (6.3).
pub trait FrameSource {
    /// Show this frame next. Called on every tick with the current frame; the source draws it in
    /// its own UI pass and should skip work when the frame didn't change.
    fn render_frame(&mut self, frame: Frame);
    /// The controller jumped to `frame` (seek, step, skip, loop): drop anything prepared for
    /// the old position.
    fn on_seek(&mut self, frame: Frame);
    /// Whether `frame` can be shown now. While it can't, playback holds (buffering).
    fn is_ready(&self, frame: Frame) -> bool;
    /// Called on every tick with the controller's state, before it moves. A source that plays on
    /// its own clock (HQ video, 6.3) answers where it is, and the controller follows it while
    /// playing; the default is the controller's own real-time clock.
    fn clock(&mut self, _playing: bool, _speed: f32) -> SourceClock {
        SourceClock::Real
    }
}

/// Who moves the frame while playing (see [`FrameSource::clock`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SourceClock {
    /// The controller's clock: real time × speed.
    Real,
    /// The source is showing this frame; the controller follows it forward.
    At(Frame),
    /// The source can't play yet (seeking, loading): hold.
    Waiting,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PlaybackEvent {
    /// The current frame changed (by playback or a jump).
    FrameChanged(Frame),
    /// Playback went from `from` to `to`: frames `from + 1 ..= to` were reached by playing.
    /// Never sent for seeks, steps or skips.
    Crossed {
        from: Frame,
        to: Frame,
    },
    PlayingChanged(bool),
    SpeedChanged(f32),
    /// Waiting for the source (`true`) or going on (`false`).
    Buffering(bool),
    /// Playback stopped at the last frame.
    ReachedEnd,
}

/// Longest stretch of real time one tick may play. After a longer stall (window hidden, UI
/// busy) playback goes on from where it was instead of jumping ahead.
pub const MAX_TICK: Duration = Duration::from_millis(250);

pub struct PlaybackController<C: Clock = SystemClock> {
    clock: C,
    frame: Frame,
    first_frame: Frame,
    last_frame: Frame,
    playing: bool,
    speed: f32,
    buffering: bool,
    /// Fractional frames played but not shown yet, in `[0, 1)`.
    carry: f64,
    /// Clock time of the last tick while playing.
    last_tick: Option<Duration>,
    /// A jump the source hasn't been told about yet.
    pending_seek: bool,
    events: Vec<PlaybackEvent>,
}

impl<C: Clock> PlaybackController<C> {
    /// Paused at `first_frame`. `last_frame` below `first_frame` is raised to it.
    pub fn new(clock: C, first_frame: Frame, last_frame: Frame) -> Self {
        Self {
            clock,
            frame: first_frame,
            first_frame,
            last_frame: last_frame.max(first_frame),
            playing: false,
            speed: 1.0,
            buffering: false,
            carry: 0.0,
            last_tick: None,
            pending_seek: true,
            events: Vec::new(),
        }
    }

    pub fn frame(&self) -> Frame {
        self.frame
    }

    pub fn first_frame(&self) -> Frame {
        self.first_frame
    }

    pub fn last_frame(&self) -> Frame {
        self.last_frame
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    pub fn is_buffering(&self) -> bool {
        self.buffering
    }

    /// The UI must keep repainting (playing, or waiting for the source).
    pub fn is_animating(&self) -> bool {
        self.playing
    }

    /// The injected clock (marker auto-resume, 3.4, times its pauses with it).
    pub fn clock(&self) -> &C {
        &self.clock
    }

    /// Events since the last call, in order.
    pub fn take_events(&mut self) -> Vec<PlaybackEvent> {
        std::mem::take(&mut self.events)
    }

    /// The replay grew (a game still being recorded) or was cut short: keep the frame inside.
    pub fn set_last_frame(&mut self, last_frame: Frame) {
        self.last_frame = last_frame.max(self.first_frame);
        if self.frame > self.last_frame {
            self.jump(self.last_frame);
        }
    }

    pub fn play(&mut self) {
        if self.playing {
            return;
        }
        // Playing from the end starts over.
        if self.frame >= self.last_frame && self.last_frame > self.first_frame {
            self.jump(self.first_frame);
        }
        self.playing = true;
        self.carry = 0.0;
        self.last_tick = Some(self.clock.now());
        self.events.push(PlaybackEvent::PlayingChanged(true));
    }

    pub fn pause(&mut self) {
        if !self.playing {
            return;
        }
        self.playing = false;
        self.carry = 0.0;
        self.last_tick = None;
        self.set_buffering(false);
        self.events.push(PlaybackEvent::PlayingChanged(false));
    }

    pub fn toggle(&mut self) {
        if self.playing {
            self.pause();
        } else {
            self.play();
        }
    }

    /// Jump to `frame` (clamped to the replay). Keeps playing if it was.
    pub fn seek(&mut self, frame: Frame) {
        self.jump(frame);
    }

    /// Pause, then move `n` frames (negative = back).
    pub fn step(&mut self, n: Frame) {
        self.pause();
        self.jump(self.frame.saturating_add(n));
    }

    /// Move by `seconds` of game time (negative = back); keeps playing if it was.
    pub fn skip_seconds(&mut self, seconds: f32) {
        if !seconds.is_finite() {
            return;
        }
        let frames = (f64::from(seconds) * f64::from(FPS)).round();
        // Saturate instead of overflowing on absurd inputs.
        let frames = frames.clamp(f64::from(Frame::MIN), f64::from(Frame::MAX)) as Frame;
        self.jump(self.frame.saturating_add(frames));
    }

    /// Set the playback speed, clamped to the presets' range. Non-finite values are ignored.
    pub fn set_speed(&mut self, speed: f32) {
        if !speed.is_finite() {
            return;
        }
        let (min, max) = (SPEED_PRESETS[0], SPEED_PRESETS[SPEED_PRESETS.len() - 1]);
        let speed = speed.clamp(min, max);
        if speed != self.speed {
            self.speed = speed;
            self.events.push(PlaybackEvent::SpeedChanged(speed));
        }
    }

    /// The next faster preset (stays at the fastest).
    pub fn faster(&mut self) {
        if let Some(&s) = SPEED_PRESETS.iter().find(|&&s| s > self.speed) {
            self.set_speed(s);
        }
    }

    /// The next slower preset (stays at the slowest).
    pub fn slower(&mut self) {
        if let Some(&s) = SPEED_PRESETS.iter().rev().find(|&&s| s < self.speed) {
            self.set_speed(s);
        }
    }

    fn jump(&mut self, frame: Frame) {
        let frame = frame.clamp(self.first_frame, self.last_frame);
        self.carry = 0.0;
        if self.playing {
            self.last_tick = Some(self.clock.now());
        }
        self.pending_seek = true;
        if frame != self.frame {
            self.frame = frame;
            self.events.push(PlaybackEvent::FrameChanged(frame));
        }
    }

    fn set_buffering(&mut self, buffering: bool) {
        if buffering != self.buffering {
            self.buffering = buffering;
            self.events.push(PlaybackEvent::Buffering(buffering));
        }
    }

    /// The source changed (2D ⇄ video): tell the new one where playback is on the next tick.
    pub fn resync_source(&mut self) {
        self.pending_seek = true;
    }

    /// Advance by the real time since the last tick (or as far as the source's own clock got)
    /// and hand the current frame to `source`. Call once per UI frame.
    pub fn tick(&mut self, source: &mut dyn FrameSource) {
        if self.pending_seek {
            self.pending_seek = false;
            source.on_seek(self.frame);
        }
        let clock = source.clock(self.playing, self.speed);
        if self.playing {
            match clock {
                SourceClock::Real => self.advance(source),
                SourceClock::At(frame) => self.follow(frame),
                SourceClock::Waiting => {
                    self.last_tick = Some(self.clock.now());
                    self.carry = 0.0;
                    self.set_buffering(true);
                }
            }
        }
        source.render_frame(self.frame);
    }

    /// Playing on the source's clock: move forward to the frame it shows. A source behind the
    /// controller (it just started) holds it; nothing is ever played backwards.
    fn follow(&mut self, frame: Frame) {
        // Real time is kept up to date, so a switch back to it doesn't jump.
        self.last_tick = Some(self.clock.now());
        self.carry = 0.0;
        self.set_buffering(false);
        let target = frame.clamp(self.first_frame, self.last_frame);
        let from = self.frame;
        if target > from {
            self.frame = target;
            self.events.push(PlaybackEvent::Crossed { from, to: target });
            self.events.push(PlaybackEvent::FrameChanged(target));
        }
        if self.frame >= self.last_frame {
            self.pause();
            self.events.push(PlaybackEvent::ReachedEnd);
        }
    }

    fn advance(&mut self, source: &mut dyn FrameSource) {
        let now = self.clock.now();
        let elapsed = self
            .last_tick
            .map_or(Duration::ZERO, |t| now.saturating_sub(t))
            .min(MAX_TICK);
        self.last_tick = Some(now);
        let played = self.carry + elapsed.as_secs_f64() * f64::from(FPS) * f64::from(self.speed);
        let whole = played.floor();
        // `whole` is at most MAX_TICK × FPS × max speed, far inside `Frame`.
        let steps = whole as Frame;
        if steps == 0 {
            self.carry = played;
            return;
        }
        let target = self.frame.saturating_add(steps).min(self.last_frame);
        if !source.is_ready(target) {
            // Hold without catching up later: the time spent waiting is dropped.
            self.carry = 0.0;
            self.set_buffering(true);
            return;
        }
        self.set_buffering(false);
        self.carry = played - whole;
        let from = self.frame;
        if target != from {
            self.frame = target;
            self.events.push(PlaybackEvent::Crossed { from, to: target });
            self.events.push(PlaybackEvent::FrameChanged(target));
        }
        if self.frame >= self.last_frame {
            self.pause();
            self.events.push(PlaybackEvent::ReachedEnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;
    use svr_core::consts::{FIRST_FRAME, SKIP_LARGE};

    /// A clock the test moves by hand (shared, so the test keeps a handle).
    #[derive(Clone, Default)]
    struct ManualClock(Rc<Cell<Duration>>);

    impl ManualClock {
        fn advance_ms(&self, ms: u64) {
            self.0.set(self.0.get() + Duration::from_millis(ms));
        }
        fn advance(&self, d: Duration) {
            self.0.set(self.0.get() + d);
        }
    }

    impl Clock for ManualClock {
        fn now(&self) -> Duration {
            self.0.get()
        }
    }

    /// Records what the controller asked for; frames above `ready_up_to` aren't ready.
    /// `own_clock` makes it play on its own clock (like video), answering that value.
    #[derive(Default)]
    struct TestSource {
        rendered: Vec<Frame>,
        seeks: Vec<Frame>,
        ready_up_to: Option<Frame>,
        own_clock: Option<SourceClock>,
        clock_calls: Vec<(bool, f32)>,
    }

    impl FrameSource for TestSource {
        fn render_frame(&mut self, frame: Frame) {
            self.rendered.push(frame);
        }
        fn on_seek(&mut self, frame: Frame) {
            self.seeks.push(frame);
        }
        fn is_ready(&self, frame: Frame) -> bool {
            self.ready_up_to.is_none_or(|r| frame <= r)
        }
        fn clock(&mut self, playing: bool, speed: f32) -> SourceClock {
            self.clock_calls.push((playing, speed));
            self.own_clock.unwrap_or(SourceClock::Real)
        }
    }

    /// One 60 Hz UI frame, in nanoseconds-exact `Duration` (1/60 s doesn't fit whole ms).
    const UI_FRAME: Duration = Duration::from_nanos(16_666_667);

    fn setup(first: Frame, last: Frame) -> (PlaybackController<ManualClock>, ManualClock, TestSource) {
        let clock = ManualClock::default();
        let mut c = PlaybackController::new(clock.clone(), first, last);
        let mut src = TestSource::default();
        c.tick(&mut src);
        c.take_events();
        (c, clock, src)
    }

    fn crossed(events: &[PlaybackEvent]) -> Vec<(Frame, Frame)> {
        events
            .iter()
            .filter_map(|e| match e {
                PlaybackEvent::Crossed { from, to } => Some((*from, *to)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn starts_paused_at_the_first_frame() {
        let (c, _, src) = setup(FIRST_FRAME, 1000);
        assert_eq!(c.frame(), FIRST_FRAME);
        assert!(!c.is_playing() && !c.is_animating());
        assert_eq!(c.speed(), 1.0);
        assert_eq!(src.seeks, vec![FIRST_FRAME]);
        assert_eq!(src.rendered, vec![FIRST_FRAME]);
    }

    #[test]
    fn one_frame_per_sixtieth_of_a_second_at_1x() {
        let (mut c, clock, mut src) = setup(0, 10_000);
        c.play();
        for _ in 0..60 {
            clock.advance(UI_FRAME);
            c.tick(&mut src);
        }
        assert_eq!(c.frame(), 60);
        let ev = c.take_events();
        assert_eq!(ev[0], PlaybackEvent::PlayingChanged(true));
        // Every frame crossed exactly once, in order.
        let cr = crossed(&ev);
        assert_eq!(cr.len(), 60);
        assert!(
            cr.iter()
                .enumerate()
                .all(|(i, &(f, t))| f == i as Frame && t == f + 1)
        );
        // A whole second in one tick gives the same result.
        clock.advance_ms(200);
        c.tick(&mut src);
        assert_eq!(c.frame(), 72);
    }

    #[test]
    fn speed_math() {
        for (speed, ticks, expected) in [
            (0.5, 60, 30),
            (0.25, 60, 15),
            (0.1, 600, 60),
            (2.0, 60, 120),
            (1.5, 40, 60),
        ] {
            let (mut c, clock, mut src) = setup(0, 10_000);
            c.set_speed(speed);
            c.play();
            for _ in 0..ticks {
                clock.advance(UI_FRAME);
                c.tick(&mut src);
            }
            assert_eq!(c.frame(), expected, "{speed}x");
            // Crossed ranges are contiguous and cover every frame once.
            let cr = crossed(&c.take_events());
            assert_eq!(cr.first().map(|c| c.0), Some(0));
            assert_eq!(cr.last().map(|c| c.1), Some(expected));
            assert!(cr.windows(2).all(|w| w[0].1 == w[1].0));
        }
    }

    #[test]
    fn two_x_skips_frames_but_reports_them_crossed() {
        let (mut c, clock, mut src) = setup(0, 10_000);
        c.set_speed(2.0);
        c.play();
        c.take_events();
        clock.advance(UI_FRAME);
        c.tick(&mut src);
        assert_eq!(c.frame(), 2);
        assert_eq!(crossed(&c.take_events()), vec![(0, 2)]);
        assert_eq!(src.rendered.last(), Some(&2));
    }

    #[test]
    fn speed_is_clamped_and_presets_step() {
        let (mut c, _, _) = setup(0, 100);
        c.set_speed(10.0);
        assert_eq!(c.speed(), 2.0);
        c.set_speed(0.0);
        assert_eq!(c.speed(), 0.1);
        c.set_speed(f32::NAN);
        assert_eq!(c.speed(), 0.1);
        c.slower();
        assert_eq!(c.speed(), 0.1);
        c.faster();
        assert_eq!(c.speed(), 0.25);
        c.set_speed(1.0);
        c.faster();
        assert_eq!(c.speed(), 1.5);
        c.faster();
        c.faster();
        assert_eq!(c.speed(), 2.0);
        c.set_speed(0.6);
        c.slower();
        assert_eq!(c.speed(), 0.5);
        let ev = c.take_events();
        assert!(ev.contains(&PlaybackEvent::SpeedChanged(2.0)));
        assert!(!ev.iter().any(|e| matches!(e, PlaybackEvent::FrameChanged(_))));
    }

    #[test]
    fn playback_stops_at_the_last_frame() {
        let (mut c, clock, mut src) = setup(0, 30);
        c.seek(25);
        c.play();
        c.take_events();
        clock.advance_ms(200); // 12 frames, only 5 left
        c.tick(&mut src);
        assert_eq!(c.frame(), 30);
        assert!(!c.is_playing());
        let ev = c.take_events();
        assert_eq!(crossed(&ev), vec![(25, 30)]);
        assert_eq!(ev.last(), Some(&PlaybackEvent::ReachedEnd));
        assert!(ev.contains(&PlaybackEvent::PlayingChanged(false)));
        // Playing again starts over.
        c.play();
        assert_eq!(c.frame(), 0);
        let ev = c.take_events();
        assert!(crossed(&ev).is_empty());
        assert_eq!(ev[0], PlaybackEvent::FrameChanged(0));
    }

    #[test]
    fn seeks_steps_and_skips_clamp_and_never_cross() {
        let (mut c, _, mut src) = setup(FIRST_FRAME, 1000);
        c.seek(5000);
        assert_eq!(c.frame(), 1000);
        c.seek(-5000);
        assert_eq!(c.frame(), FIRST_FRAME);
        c.step(1);
        assert_eq!(c.frame(), FIRST_FRAME + 1);
        c.step(-5);
        assert_eq!(c.frame(), FIRST_FRAME);
        c.skip_seconds(10.0);
        assert_eq!(c.frame(), FIRST_FRAME + SKIP_LARGE);
        c.skip_seconds(-1.0);
        assert_eq!(c.frame(), FIRST_FRAME + SKIP_LARGE - FPS);
        c.skip_seconds(0.5);
        assert_eq!(c.frame(), FIRST_FRAME + SKIP_LARGE - FPS + 30);
        c.skip_seconds(1e30);
        assert_eq!(c.frame(), 1000);
        c.skip_seconds(f32::INFINITY);
        c.step(Frame::MAX);
        assert_eq!(c.frame(), 1000);
        let ev = c.take_events();
        assert!(crossed(&ev).is_empty());
        // The source hears about the jump once, on the next tick.
        c.tick(&mut src);
        assert_eq!(src.seeks.last(), Some(&1000));
        assert_eq!(src.seeks.len(), 2);
        c.tick(&mut src);
        assert_eq!(src.seeks.len(), 2);
    }

    #[test]
    fn step_pauses_and_skip_keeps_playing() {
        let (mut c, clock, mut src) = setup(0, 10_000);
        c.play();
        c.skip_seconds(10.0);
        assert!(c.is_playing());
        assert_eq!(c.frame(), 600);
        // The skip resets the clock: no time before it is played after it.
        clock.advance(UI_FRAME);
        c.tick(&mut src);
        assert_eq!(c.frame(), 601);
        c.take_events();
        c.step(1);
        assert!(!c.is_playing());
        assert_eq!(c.frame(), 602);
        let ev = c.take_events();
        assert_eq!(
            ev,
            vec![
                PlaybackEvent::PlayingChanged(false),
                PlaybackEvent::FrameChanged(602)
            ]
        );
        // Paused: time passes, nothing moves.
        clock.advance_ms(1000);
        c.tick(&mut src);
        assert_eq!(c.frame(), 602);
    }

    #[test]
    fn toggle() {
        let (mut c, _, _) = setup(0, 100);
        c.toggle();
        assert!(c.is_playing() && c.is_animating());
        c.toggle();
        assert!(!c.is_playing());
        assert_eq!(
            c.take_events(),
            vec![
                PlaybackEvent::PlayingChanged(true),
                PlaybackEvent::PlayingChanged(false)
            ]
        );
    }

    #[test]
    fn waits_for_the_source() {
        let (mut c, clock, mut src) = setup(0, 10_000);
        src.ready_up_to = Some(10);
        c.play();
        c.take_events();
        for _ in 0..30 {
            clock.advance(UI_FRAME);
            c.tick(&mut src);
        }
        // Played up to what was ready (one tick may stop a frame short of it), then waited.
        assert!(c.frame() >= 9 && c.frame() <= 10, "{}", c.frame());
        assert!(c.is_buffering());
        assert!(c.is_animating());
        let held = c.frame();
        let ev = c.take_events();
        assert_eq!(
            ev.iter()
                .filter(|e| **e == PlaybackEvent::Buffering(true))
                .count(),
            1
        );
        // Ready again: goes on from where it held, without catching up.
        src.ready_up_to = None;
        clock.advance(UI_FRAME);
        c.tick(&mut src);
        assert_eq!(c.frame(), held + 1);
        assert!(!c.is_buffering());
        assert!(c.take_events().contains(&PlaybackEvent::Buffering(false)));
    }

    #[test]
    fn long_stalls_are_capped() {
        let (mut c, clock, mut src) = setup(0, 10_000);
        c.play();
        clock.advance_ms(5_000);
        c.tick(&mut src);
        let max = (MAX_TICK.as_secs_f64() * f64::from(FPS)) as Frame;
        assert_eq!(c.frame(), max);
    }

    #[test]
    fn the_last_frame_can_change() {
        let (mut c, clock, mut src) = setup(0, 100);
        c.seek(90);
        c.set_last_frame(50);
        assert_eq!(c.frame(), 50);
        assert_eq!(c.last_frame(), 50);
        c.set_last_frame(-10);
        assert_eq!(c.last_frame(), 0);
        assert_eq!(c.frame(), 0);
        // A growing replay (still being recorded) plays on.
        c.set_last_frame(200);
        c.play();
        clock.advance_ms(1000);
        c.tick(&mut src);
        assert_eq!(c.frame(), (MAX_TICK.as_secs_f64() * f64::from(FPS)) as Frame);
    }

    #[test]
    fn a_single_frame_replay_never_plays_past_it() {
        let (mut c, clock, mut src) = setup(5, 5);
        c.play();
        clock.advance_ms(100);
        c.tick(&mut src);
        assert_eq!(c.frame(), 5);
        assert!(!c.is_playing());
    }

    #[test]
    fn follows_a_source_with_its_own_clock() {
        let (mut c, clock, mut src) = setup(0, 1000);
        c.set_speed(0.5);
        c.play();
        c.take_events();
        // The source decides: real time doesn't move the frame.
        src.own_clock = Some(SourceClock::At(0));
        clock.advance_ms(1000);
        c.tick(&mut src);
        assert_eq!(c.frame(), 0);
        assert_eq!(src.clock_calls.last(), Some(&(true, 0.5)));
        src.own_clock = Some(SourceClock::At(3));
        c.tick(&mut src);
        assert_eq!(c.frame(), 3);
        src.own_clock = Some(SourceClock::At(7));
        c.tick(&mut src);
        let ev = c.take_events();
        // Every frame reached is crossed once, as with the real clock (markers fire the same).
        assert_eq!(crossed(&ev), vec![(0, 3), (3, 7)]);
        assert_eq!(src.rendered.last(), Some(&7));
        // A source behind the controller holds it; it never plays backwards.
        src.own_clock = Some(SourceClock::At(5));
        c.tick(&mut src);
        assert_eq!(c.frame(), 7);
        assert!(crossed(&c.take_events()).is_empty());
    }

    #[test]
    fn a_waiting_source_holds_then_its_clock_goes_on() {
        let (mut c, clock, mut src) = setup(0, 1000);
        c.play();
        c.take_events();
        src.own_clock = Some(SourceClock::Waiting);
        clock.advance_ms(500);
        c.tick(&mut src);
        assert_eq!(c.frame(), 0);
        assert!(c.is_buffering());
        src.own_clock = Some(SourceClock::At(2));
        c.tick(&mut src);
        assert_eq!(c.frame(), 2);
        assert!(!c.is_buffering());
        // Back on real time (the video ended): no jump for the time spent on the source's clock.
        src.own_clock = None;
        clock.advance(UI_FRAME);
        c.tick(&mut src);
        assert_eq!(c.frame(), 3);
    }

    #[test]
    fn the_source_clock_stops_at_the_last_frame_and_is_told_when_paused() {
        let (mut c, _, mut src) = setup(0, 100);
        c.seek(90);
        c.play();
        c.take_events();
        src.own_clock = Some(SourceClock::At(140));
        c.tick(&mut src);
        assert_eq!(c.frame(), 100);
        assert!(!c.is_playing());
        let ev = c.take_events();
        assert_eq!(crossed(&ev), vec![(90, 100)]);
        assert_eq!(ev.last(), Some(&PlaybackEvent::ReachedEnd));
        // Paused, the source still hears the state every tick (so it can pause itself), and its
        // clock moves nothing.
        src.own_clock = Some(SourceClock::At(10));
        c.tick(&mut src);
        assert_eq!(src.clock_calls.last(), Some(&(false, 1.0)));
        assert_eq!(c.frame(), 100);
    }

    #[test]
    fn resync_tells_a_new_source_where_playback_is() {
        let (mut c, _, mut src) = setup(0, 100);
        c.seek(40);
        c.tick(&mut src);
        let mut other = TestSource::default();
        c.resync_source();
        c.tick(&mut other);
        assert_eq!(other.seeks, vec![40]);
        assert!(
            c.take_events()
                .iter()
                .all(|e| !matches!(e, PlaybackEvent::Crossed { .. }))
        );
    }

    #[test]
    fn system_clock_moves_forward() {
        let clock = SystemClock::default();
        let a = clock.now();
        assert!(clock.now() >= a);
    }
}
