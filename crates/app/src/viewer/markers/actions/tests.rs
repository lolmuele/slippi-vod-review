//! The runtime against the real playback controller, with a hand-moved clock.

use super::*;
use crate::viewer::playback::FrameSource;
use std::cell::Cell;
use std::rc::Rc;
use svr_core::types::Rgba;

#[derive(Clone, Default)]
struct ManualClock(Rc<Cell<Duration>>);

impl Clock for ManualClock {
    fn now(&self) -> Duration {
        self.0.get()
    }
}

#[derive(Default)]
struct Source {
    shown: Frame,
}

impl FrameSource for Source {
    fn render_frame(&mut self, frame: Frame) {
        self.shown = frame;
    }
    fn on_seek(&mut self, _: Frame) {}
    fn is_ready(&self, _: Frame) -> bool {
        true
    }
}

fn marker(frame: Frame, actions: Vec<MarkerAction>) -> Marker {
    Marker {
        id: Uuid::new_v4(),
        frame,
        label: format!("M{frame}"),
        color: Rgba::WHITE,
        note: None,
        actions,
        take_over: None,
    }
}

/// A tab's playback: controller, source and runtime, ticked like the viewer does.
struct Rig {
    clock: ManualClock,
    pb: PlaybackController<ManualClock>,
    source: Source,
    rt: MarkerRuntime,
    markers: Vec<Marker>,
}

impl Rig {
    fn new(markers: Vec<Marker>) -> Self {
        let clock = ManualClock::default();
        let mut pb = PlaybackController::new(clock.clone(), 0, 10_000);
        pb.take_events();
        Self {
            clock,
            pb,
            source: Source::default(),
            rt: MarkerRuntime::default(),
            markers,
        }
    }

    /// One UI frame after `ms` of real time.
    fn tick(&mut self, ms: u64) {
        self.clock.0.set(self.clock.0.get() + Duration::from_millis(ms));
        self.rt.poll(&mut self.pb);
        self.pb.tick(&mut self.source);
        let events = self.pb.take_events();
        if self.rt.handle(&mut self.pb, &events, &self.markers) {
            self.pb.tick(&mut self.source);
            self.pb.take_events();
        }
    }

    /// Tick at 60 Hz until paused (or `max_ms` passed); returns the time it took.
    fn play_until_paused(&mut self, max_ms: u64) -> u64 {
        let mut t = 0;
        while self.pb.is_playing() && t < max_ms {
            self.tick(16);
            t += 16;
        }
        t
    }

    fn shown(&self, layer: Uuid) -> Option<bool> {
        self.rt
            .forced()
            .iter()
            .rev()
            .find(|(id, _)| *id == layer)
            .map(|&(_, on)| on)
    }
}

/// Marker A: pause + show the arrows; marker B: slow to 0.25×. Resuming after A goes on to B.
fn prepared_sequence(speed: f32) {
    let arrows = Uuid::new_v4();
    let a = marker(
        120,
        vec![
            MarkerAction::Pause {
                auto_resume_after_ms: None,
            },
            MarkerAction::ShowLayer { layer_id: arrows },
        ],
    );
    let b = marker(
        300,
        vec![
            MarkerAction::HideLayer { layer_id: arrows },
            MarkerAction::SetSpeed { speed: 0.25 },
        ],
    );
    let mut r = Rig::new(vec![b, a]);
    r.pb.set_speed(speed);
    r.pb.play();
    r.play_until_paused(10_000);
    assert!(!r.pb.is_playing(), "{speed}×: paused at A");
    assert_eq!(r.pb.frame(), 120, "{speed}×: exactly on A");
    assert_eq!(r.source.shown, 120, "{speed}×: and the source shows it");
    assert_eq!(r.shown(arrows), Some(true));
    assert_eq!(r.pb.speed(), speed);

    // Resume: nothing fires again on A, B hides the arrows and slows down.
    r.pb.play();
    r.tick(16);
    assert!(r.pb.is_playing(), "{speed}×: resuming doesn't stop on A again");
    let mut t = 0;
    while r.pb.frame() < 300 && t < 10_000 {
        r.tick(16);
        t += 16;
    }
    assert!(r.pb.is_playing(), "B doesn't pause");
    assert_eq!(r.shown(arrows), Some(false), "B hides the arrows");
    assert_eq!(r.pb.speed(), 0.25);
}

#[test]
fn prepared_sequence_plays_at_1x() {
    prepared_sequence(1.0);
}

#[test]
fn prepared_sequence_plays_at_2x() {
    prepared_sequence(2.0);
}

#[test]
fn a_tick_that_crosses_two_markers_stops_at_the_first_pause() {
    let first = marker(
        10,
        vec![MarkerAction::Pause {
            auto_resume_after_ms: None,
        }],
    );
    let second = marker(12, vec![MarkerAction::SetSpeed { speed: 0.5 }]);
    let mut r = Rig::new(vec![second, first]);
    r.pb.set_speed(2.0);
    r.pb.play();
    r.tick(200); // 24 frames in one go
    assert_eq!(r.pb.frame(), 10);
    assert!(!r.pb.is_playing());
    assert_eq!(r.pb.speed(), 2.0, "the later marker hasn't been reached yet");
    r.pb.play();
    r.tick(50);
    assert_eq!(r.pb.speed(), 0.5, "now it has");
}

#[test]
fn seeks_steps_and_skips_never_fire_actions() {
    let layer = Uuid::new_v4();
    let m = marker(
        100,
        vec![
            MarkerAction::Pause {
                auto_resume_after_ms: None,
            },
            MarkerAction::ShowLayer { layer_id: layer },
        ],
    );
    let mut r = Rig::new(vec![m]);
    r.pb.seek(100);
    r.tick(16);
    r.pb.seek(500);
    r.tick(16);
    r.pb.step(-450);
    r.tick(16);
    r.pb.skip_seconds(10.0);
    r.tick(16);
    assert_eq!(r.shown(layer), None);
    // Seeking while playing doesn't fire either, but playing on from there does.
    r.pb.seek(50);
    r.pb.play();
    r.tick(16);
    r.pb.seek(99);
    r.tick(0);
    assert!(r.pb.is_playing());
    assert_eq!(r.shown(layer), None);
    r.play_until_paused(5_000);
    assert_eq!(r.pb.frame(), 100);
    assert_eq!(r.shown(layer), Some(true));
}

#[test]
fn playing_across_again_fires_again_and_a_jump_drops_what_actions_did() {
    let layer = Uuid::new_v4();
    let m = marker(
        60,
        vec![
            MarkerAction::Pause {
                auto_resume_after_ms: None,
            },
            MarkerAction::ShowLayer { layer_id: layer },
        ],
    );
    let mut r = Rig::new(vec![m]);
    r.pb.play();
    r.play_until_paused(5_000);
    assert_eq!((r.pb.frame(), r.shown(layer)), (60, Some(true)));
    r.pb.seek(0);
    r.tick(16);
    assert_eq!(r.shown(layer), None, "the jump back drops the shown layer");
    r.pb.play();
    r.play_until_paused(5_000);
    assert_eq!((r.pb.frame(), r.shown(layer)), (60, Some(true)), "fired again");
}

#[test]
fn auto_resume_waits_its_time_on_the_injected_clock() {
    let m = marker(
        30,
        vec![MarkerAction::Pause {
            auto_resume_after_ms: Some(1500),
        }],
    );
    let mut r = Rig::new(vec![m]);
    r.pb.play();
    r.play_until_paused(5_000);
    assert_eq!(r.pb.frame(), 30);
    assert_eq!(r.rt.resume_in(r.clock.now()), Some(Duration::from_millis(1500)));
    r.tick(1000);
    assert!(!r.pb.is_playing());
    assert_eq!(r.rt.resume_in(r.clock.now()), Some(Duration::from_millis(500)));
    r.tick(499);
    assert!(!r.pb.is_playing());
    r.tick(1);
    assert!(r.pb.is_playing(), "resumed after 1.5 s");
    assert_eq!(r.rt.resume_in(r.clock.now()), None);
    r.tick(100);
    assert!(r.pb.frame() > 30);
}

#[test]
fn the_user_playing_pausing_or_jumping_cancels_the_auto_resume() {
    let m = marker(
        30,
        vec![MarkerAction::Pause {
            auto_resume_after_ms: Some(1000),
        }],
    );
    for user in 0..3 {
        let mut r = Rig::new(vec![m.clone()]);
        r.pb.play();
        r.play_until_paused(5_000);
        match user {
            0 => {
                r.pb.play();
                r.pb.pause();
            }
            1 => r.pb.step(1),
            _ => r.pb.seek(500),
        }
        r.tick(16);
        assert_eq!(r.rt.resume_in(r.clock.now()), None, "case {user}");
        r.tick(2000);
        assert!(!r.pb.is_playing(), "case {user}: stays paused");
    }
}

#[test]
fn disarmed_markers_do_nothing() {
    let layer = Uuid::new_v4();
    let m = marker(
        30,
        vec![
            MarkerAction::Pause {
                auto_resume_after_ms: Some(1000),
            },
            MarkerAction::ShowLayer { layer_id: layer },
        ],
    );
    let mut r = Rig::new(vec![m]);
    r.pb.play();
    r.play_until_paused(5_000);
    assert!(r.rt.resume_in(r.clock.now()).is_some());
    r.rt.set_armed(false);
    assert_eq!(r.rt.forced(), &[], "switching off drops what actions did");
    assert_eq!(r.rt.resume_in(r.clock.now()), None);
    r.pb.seek(0);
    r.pb.play();
    r.tick(16);
    r.play_until_paused(1_000);
    assert!(r.pb.frame() > 30, "played through the marker");
    assert_eq!(r.shown(layer), None);
}

#[test]
fn bind_target_is_the_marker_paused_on() {
    let ms = [marker(10, Vec::new()), marker(20, Vec::new())];
    let mut rt = MarkerRuntime::default();
    assert_eq!(rt.bind_target(20, false, &ms), None, "binding is off");
    rt.set_bind_drawings(true);
    assert_eq!(rt.bind_target(20, false, &ms), Some(ms[1].id));
    assert_eq!(rt.bind_target(20, true, &ms), None, "playing");
    assert_eq!(rt.bind_target(21, false, &ms), None, "not on a marker");
    let copy = rt.duplicate();
    assert!(copy.bind_drawings() && copy.armed());
}

#[test]
fn ensure_pause_adds_one_pause_first() {
    let mut m = marker(10, vec![MarkerAction::SetSpeed { speed: 0.5 }]);
    assert!(ensure_pause(&mut m));
    assert!(matches!(m.actions[0], MarkerAction::Pause { .. }));
    assert!(!ensure_pause(&mut m));
    assert_eq!(m.actions.len(), 2);
}

#[test]
fn summaries_and_seconds() {
    let l = Uuid::new_v4();
    let actions = [
        MarkerAction::Pause {
            auto_resume_after_ms: Some(1500),
        },
        MarkerAction::ShowLayer { layer_id: l },
        MarkerAction::HideLayer {
            layer_id: Uuid::new_v4(),
        },
        MarkerAction::SetSpeed { speed: 0.25 },
    ];
    let name = |id| (id == l).then(|| "Arrows".to_string());
    assert_eq!(
        summary(&actions, name),
        "pauses for 1.5 s, shows Arrows, hides a deleted layer, plays at 0.25×"
    );
    assert_eq!(seconds_text(2000), "2 s");
    assert_eq!(seconds_text(250), "0.25 s");
    assert_eq!(seconds_text(100), "0.1 s");
}

#[test]
fn arriving_at_a_marker_runs_it_like_playback_reaching_it() {
    let (arrows, circles) = (Uuid::new_v4(), Uuid::new_v4());
    let a = marker(
        100,
        vec![
            MarkerAction::Pause {
                auto_resume_after_ms: None,
            },
            MarkerAction::ShowLayer { layer_id: arrows },
        ],
    );
    let b = marker(
        200,
        vec![
            MarkerAction::Pause {
                auto_resume_after_ms: Some(500),
            },
            MarkerAction::ShowLayer { layer_id: circles },
            MarkerAction::SetSpeed { speed: 0.5 },
        ],
    );
    let mut r = Rig::new(vec![a.clone(), b.clone()]);
    r.pb.play();
    r.tick(16);
    r.rt.arrive(&mut r.pb, &b);
    r.tick(0);
    assert_eq!((r.pb.frame(), r.pb.is_playing()), (200, false));
    assert_eq!(r.shown(circles), Some(true));
    assert_eq!(r.pb.speed(), 0.5);
    assert_eq!(r.rt.resume_in(r.clock.now()), Some(Duration::from_millis(500)));

    r.rt.arrive(&mut r.pb, &a);
    r.tick(0);
    assert_eq!(r.pb.frame(), 100);
    assert_eq!(r.shown(circles), None, "what B did is dropped going back");
    assert_eq!(r.shown(arrows), Some(true));
    assert_eq!(r.rt.resume_in(r.clock.now()), None, "A waits for the user");
    r.tick(1000);
    assert!(!r.pb.is_playing());

    r.rt.set_armed(false);
    r.rt.arrive(&mut r.pb, &b);
    assert_eq!(r.pb.frame(), 200, "disarmed: just goes there");
    assert_eq!(r.rt.forced(), &[]);
}
