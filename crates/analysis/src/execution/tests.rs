//! Tests: hand-built games for every check, hand-checked frames on the fixtures (listed in
//! `test/fixtures/README.md`), and the success counts against slippi-js's action counts.

use super::*;
use crate::stats::{GameFrame, Player, PlayerFrame};
use std::path::Path;
use svr_core::consts::FIRST_FRAME;

// ---- Building games ----

const FALCON: u8 = 0x02; // internal ids
const FOX: u8 = 0x01;

const WAIT: u16 = 0x0e;
const DASH: u16 = 0x14;
const TURN: u16 = 0x12;
const KNEE_BEND: u16 = 0x18;
const JUMP_F: u16 = 0x19;
const DOUBLE_JUMP: u16 = 0x1b;
const FALL: u16 = 0x1d;
const SPECIAL_FALL: u16 = 0x23;
const TUMBLE: u16 = 0x26;
const LANDING_SPECIAL: u16 = 0x2b;
const USMASH: u16 = 0x3f;
const NAIR: u16 = 0x41;
const NAIR_LANDING: u16 = 0x46;
const SHIELD: u16 = 0xb3;
const GUARD_ON: u16 = 0xb2;
const MISSED_TECH: u16 = 0xb7;
const TECH_IN_PLACE: u16 = 0xc7;
const GRAB: u16 = 0xd4;
const ROLL_F: u16 = 0xe9;
const SPOT_DODGE: u16 = 0xeb;
const AIR_DODGE: u16 = 0xec;
const PLATFORM_DROP: u16 = 0xf4;
const LEDGE_CATCH: u16 = 0xfc;
const LEDGE_HANG: u16 = 0xfd;
const LEDGE_GETUP: u16 = 0xff;
const DEAD_BOTTOM: u16 = 0x00;
const DAMAGE_FLY: u16 = 0x58;
const GRABBED: u16 = 0xdf;

fn ground(state: u16, x: f32) -> Post {
    Post {
        state,
        x,
        stocks: 4,
        direction: 1.0,
        character: FALCON,
        airborne: Some(false),
        jumps_left: Some(2),
        shield: 60.0,
        hurtbox: Some(0),
        ..Post::default()
    }
}

fn air(state: u16, x: f32, y: f32) -> Post {
    Post {
        y,
        airborne: Some(true),
        jumps_left: Some(1),
        ..ground(state, x)
    }
}

fn with(p: Post, f: impl FnOnce(&mut Post)) -> Post {
    let mut p = p;
    f(&mut p);
    p
}

fn none() -> Pre {
    Pre::default()
}

fn btn(b: u16) -> Pre {
    Pre {
        buttons: b,
        ..Pre::default()
    }
}

fn stick(x: f32, y: f32) -> Pre {
    Pre {
        joystick: [x, y],
        ..Pre::default()
    }
}

fn plus(a: Pre, b: Pre) -> Pre {
    Pre {
        buttons: a.buttons | b.buttons,
        joystick: if a.joystick == [0.0, 0.0] {
            b.joystick
        } else {
            a.joystick
        },
        cstick: a.cstick,
        triggers: [a.triggers[0].max(b.triggers[0]), a.triggers[1].max(b.triggers[1])],
    }
}

fn analog_r(v: f32) -> Pre {
    Pre {
        triggers: [0.0, v],
        ..Pre::default()
    }
}

const R: u16 = input::R;
const L: u16 = input::L;
const X: u16 = input::X;
const Z: u16 = input::Z;
const A: u16 = input::A;

/// Port 0's frames; the state's frame counter runs on while the state stays the same.
#[derive(Default)]
struct Track {
    frames: Vec<PlayerFrame>,
}

impl Track {
    fn add(&mut self, n: usize, post: Post, pre: Pre) -> &mut Self {
        for _ in 0..n {
            let age = match self.frames.last() {
                Some(l) if l.post.state == post.state => l.post.state_age.unwrap_or(0.0) + 1.0,
                _ => 0.0,
            };
            self.frames.push(PlayerFrame {
                pre,
                post: Post {
                    state_age: Some(age),
                    ..post
                },
            });
        }
        self
    }

    /// One frame frozen in hitlag: the last state again, with `pre`.
    fn freeze(&mut self, pre: Pre) -> &mut Self {
        let post = self.frames.last().map(|f| f.post).unwrap_or_default();
        self.frames.push(PlayerFrame { pre, post });
        self
    }

    /// The frame number the next frame will get.
    fn next(&self) -> Frame {
        FIRST_FRAME + self.frames.len() as Frame
    }
}

/// A 1v1 on Final Destination: Falcon (port 0) as built, Fox (port 1) standing at x = −50.
fn game(t: &Track) -> Game {
    let fox = PlayerFrame {
        pre: none(),
        post: with(ground(WAIT, -50.0), |p| p.character = FOX),
    };
    Game {
        players: vec![Player { index: 0, team: None }, Player { index: 1, team: None }],
        is_teams: false,
        stage: 32,
        frames: t
            .frames
            .iter()
            .enumerate()
            .map(|(i, f)| GameFrame {
                frame: FIRST_FRAME + i as Frame,
                players: [Some(*f), Some(fox), None, None],
            })
            .collect(),
        latest_frame: FIRST_FRAME + t.frames.len() as Frame - 1,
        complete: true,
    }
}

fn of(game: &Game, check: &str) -> Vec<Attempt> {
    analyze(game)
        .into_iter()
        .filter(|a| a.check == check && a.port == 0)
        .collect()
}

/// The one attempt of `check` by port 0.
fn one(game: &Game, check: &str) -> Attempt {
    let found = of(game, check);
    assert_eq!(found.len(), 1, "{check}: {found:#?}");
    found.into_iter().next().unwrap_or_else(|| unreachable!())
}

fn data<'a>(a: &'a Attempt, key: &str) -> &'a serde_json::Value {
    a.data.get(key).unwrap_or(&serde_json::Value::Null)
}

// ---- L-cancel ----

/// Standing, then 20 frames of nair, a landing with L-cancel status `status`, 7 frames of landing
/// lag. `pre(j)` gives the inputs `j` frames before the landing (negative after it); frames whose
/// `j` is in `frozen` repeat the frame before (hitlag). Returns the game and the landing frame.
fn landing(status: u8, frozen: &[i64], pre: impl Fn(i64) -> Pre) -> (Game, Frame) {
    let mut t = Track::default();
    let land = 25i64;
    let mut landing_frame = 0;
    for idx in 0..land + 8 {
        let j = land - idx;
        let post = if idx < 5 {
            ground(WAIT, 0.0)
        } else if idx < land {
            air(NAIR, 0.0, 10.0)
        } else {
            with(ground(NAIR_LANDING, 0.0), |p| {
                p.l_cancel = Some(if j == 0 { status } else { 0 })
            })
        };
        if j == 0 {
            landing_frame = t.next();
        }
        if frozen.contains(&j) {
            t.freeze(pre(j));
        } else {
            t.add(1, post, pre(j));
        }
    }
    (game(&t), landing_frame)
}

/// R clicked from `k` frames before landing on.
fn click_from(k: i64) -> impl Fn(i64) -> Pre {
    move |j| if j <= k { btn(R) } else { none() }
}

#[test]
fn l_cancel_success_reports_how_early_the_press_was() {
    let (g, f) = landing(1, &[], click_from(6));
    let a = one(&g, L_CANCEL);
    assert!(a.success && a.confident);
    assert_eq!((a.frame, a.input_frame, a.off_by), (f, Some(f - 6), Some(0)));
    assert_eq!(data(&a, "framesBeforeLanding"), 6);
    assert_eq!(data(&a, "aerial"), "nair");
    assert_eq!(a.text, "Falcon L-cancelled nair: pressed 6 frames before landing");
}

#[test]
fn l_cancel_one_frame_too_early_is_early_by_one() {
    let (g, _) = landing(2, &[], click_from(7));
    let a = one(&g, L_CANCEL);
    assert!(!a.success);
    assert_eq!((a.miss.as_deref(), a.off_by), (Some("early"), Some(1)));
    assert_eq!(
        a.text,
        "Falcon missed the L-cancel on nair: pressed 7 frames before landing (window 7), 1 frame early"
    );
}

#[test]
fn l_cancel_window_ignores_hitlag() {
    // Pressed 10 frames before landing, 4 of them frozen: 6 frames for the game.
    let (g, _) = landing(1, &[9, 8, 7, 6], click_from(10));
    assert_eq!(data(&one(&g, L_CANCEL), "framesBeforeLanding"), 6);
}

#[test]
fn l_cancel_counts_the_analog_press_not_the_later_click() {
    // Analog from 7 frames before, the click from 5: the hold started at 7 (as in the fixture at 2920).
    let (g, f) = landing(2, &[], |j| {
        let a = if j <= 7 { analog_r(1.0) } else { none() };
        if j <= 5 { plus(a, btn(R)) } else { a }
    });
    let a = one(&g, L_CANCEL);
    assert_eq!(
        (a.miss.as_deref(), a.off_by, a.input_frame),
        (Some("early"), Some(1), Some(f - 7))
    );
    // An analog press below the threshold isn't a press.
    let (g, _) = landing(2, &[], |j| if j <= 3 { analog_r(0.2) } else { none() });
    assert_eq!(one(&g, L_CANCEL).miss.as_deref(), Some("no-input"));
}

#[test]
fn l_cancel_late_and_no_input() {
    let (g, f) = landing(2, &[], click_from(-2));
    let a = one(&g, L_CANCEL);
    assert_eq!(
        (a.miss.as_deref(), a.off_by, a.input_frame),
        (Some("late"), Some(2), Some(f + 2))
    );
    assert_eq!(
        a.text,
        "Falcon missed the L-cancel on nair: pressed 2 frames after landing"
    );

    let (g, _) = landing(2, &[], |_| none());
    let a = one(&g, L_CANCEL);
    assert_eq!((a.miss.as_deref(), a.off_by), (Some("no-input"), None));
    assert_eq!(a.text, "Falcon missed the L-cancel on nair: no L/R/Z press");

    // Held since before the jump: no new press.
    let (g, _) = landing(2, &[], |_| btn(Z));
    let a = one(&g, L_CANCEL);
    assert_eq!(a.miss.as_deref(), Some("no-input"));
    assert!(a.text.contains("held from before the jump"), "{}", a.text);

    // Early and late: the nearer one decides.
    let (g, _) = landing(2, &[], |j| if j == 12 || j == -1 { btn(R) } else { none() });
    assert_eq!(one(&g, L_CANCEL).miss.as_deref(), Some("late"));
}

// ---- Tech ----

/// Standing 5 frames, tumbling 60, then `ground` (a tech or the missed-tech bounce) for 25.
/// `pre(j)`: inputs `j` frames before the ground hit.
fn ground_hit(ground_state: u16, pre: impl Fn(i64) -> Pre) -> (Game, Frame) {
    let mut t = Track::default();
    let hit = 65i64;
    for idx in 0..hit + 25 {
        let j = hit - idx;
        let post = if idx < 5 {
            ground(WAIT, 0.0)
        } else if idx < hit {
            air(TUMBLE, 0.0, 20.0)
        } else {
            ground(ground_state, 0.0)
        };
        t.add(1, post, pre(j));
    }
    (game(&t), FIRST_FRAME + hit as Frame)
}

/// L pressed (one-frame taps) at each of `at` frames before the ground hit.
fn taps(at: &'static [i64]) -> impl Fn(i64) -> Pre {
    move |j| if at.contains(&j) { btn(L) } else { none() }
}

#[test]
fn tech_success_and_window_edges() {
    let (g, f) = ground_hit(TECH_IN_PLACE, taps(&[5]));
    let a = one(&g, TECH);
    assert!(a.success);
    assert_eq!((a.frame, a.input_frame), (f, Some(f - 5)));
    assert_eq!(
        (data(&a, "tech"), data(&a, "framesBeforeGround")),
        (&"in place".into(), &5.into())
    );
    assert_eq!(
        a.text,
        "Falcon teched in place: pressed 5 frames before hitting the ground"
    );

    // 20 frames before: one frame outside the 20-frame window.
    let (g, _) = ground_hit(MISSED_TECH, taps(&[20]));
    let a = one(&g, TECH);
    assert_eq!((a.miss.as_deref(), a.off_by), (Some("early"), Some(1)));
    assert_eq!(
        a.text,
        "Falcon missed the tech: pressed 20 frames before the ground (window 20), 1 frame early"
    );
}

#[test]
fn tech_mashing_is_a_lockout() {
    // Pressed 30 frames before, then again 10 frames before: the second press is locked out.
    let (g, f) = ground_hit(MISSED_TECH, taps(&[30, 10]));
    let a = one(&g, TECH);
    assert_eq!(
        (a.miss.as_deref(), a.input_frame),
        (Some("lockout"), Some(f - 10))
    );
    // 45 frames apart: no lockout, the second press would have teched (here it did).
    let (g, f) = ground_hit(TECH_IN_PLACE, taps(&[55, 10]));
    assert_eq!(one(&g, TECH).input_frame, Some(f - 10));
}

#[test]
fn tech_late_no_input_and_presses_before_the_hit() {
    let (g, _) = ground_hit(MISSED_TECH, taps(&[-3]));
    let a = one(&g, TECH);
    assert_eq!((a.miss.as_deref(), a.off_by), (Some("late"), Some(3)));
    assert_eq!(
        a.text,
        "Falcon missed the tech: pressed 3 frames after hitting the ground"
    );

    let (g, _) = ground_hit(MISSED_TECH, |_| none());
    assert_eq!(one(&g, TECH).miss.as_deref(), Some("no-input"));

    // A press while still standing (before the hit) isn't an early tech press.
    let (g, _) = ground_hit(MISSED_TECH, taps(&[62]));
    assert_eq!(one(&g, TECH).miss.as_deref(), Some("no-input"));
}

// ---- Wavedash and waveland ----

/// Dashing 3 frames, then a 4-frame jumpsquat with `squat_pre` on its frames.
fn jumpsquat(t: &mut Track, squat_pre: impl Fn(usize) -> Pre) {
    t.add(3, ground(DASH, 0.0), none());
    for k in 0..4 {
        t.add(1, ground(KNEE_BEND, 0.0), squat_pre(k));
    }
}

/// `n` frames of special landing sliding 2 units per frame from `x`, the first with `first`.
fn slide(t: &mut Track, n: usize, x: f32, y: f32, first: Pre) {
    for k in 0..n {
        let pre = if k == 0 { first } else { btn(R) };
        t.add(
            1,
            with(ground(LANDING_SPECIAL, x + 2.0 * k as f32), |p| p.y = y),
            pre,
        );
    }
    t.add(5, ground(WAIT, x + 2.0 * n as f32), none());
}

const DOWN_RIGHT: [f32; 2] = [0.7, -0.7];

#[test]
fn wavedash_frame_perfect_and_late() {
    // Air dodge on the first airborne frame: the replay goes from the jumpsquat to the landing.
    let mut t = Track::default();
    jumpsquat(&mut t, |_| none());
    let f = t.next();
    slide(
        &mut t,
        10,
        2.0,
        0.0,
        plus(btn(R), stick(DOWN_RIGHT[0], DOWN_RIGHT[1])),
    );
    let a = one(&game(&t), WAVEDASH);
    assert!(a.success);
    assert_eq!((a.frame, a.frame_end, a.input_frame), (f, Some(f + 9), Some(f)));
    assert_eq!(data(&a, "airFrames"), 0);
    assert_eq!(data(&a, "angle"), 45.0);
    assert_eq!(data(&a, "distance"), 20.0); // from x 0 to 20
    assert_eq!(a.text, "Falcon wavedashed (frame-perfect)");
    assert!(of(&game(&t), WAVELAND).is_empty());

    // Two frames in the jump, the air dodge for two, then the landing.
    let mut t = Track::default();
    jumpsquat(&mut t, |_| none());
    t.add(2, air(JUMP_F, 0.0, 3.0), none());
    let dodge = t.next();
    t.add(2, air(AIR_DODGE, 0.0, 1.0), btn(R));
    let f = t.next();
    slide(&mut t, 10, 0.0, 0.0, btn(R));
    let a = one(&game(&t), WAVEDASH);
    assert!(a.success);
    assert_eq!((a.frame, a.input_frame), (f, Some(dodge)));
    assert_eq!(data(&a, "airFrames"), 2);
    assert_eq!(a.text, "Falcon wavedashed, air dodge 2 frames late");

    // One frame in the jump, then the air dodge lands on its first frame (no air dodge state).
    let mut t = Track::default();
    jumpsquat(&mut t, |_| none());
    t.add(1, air(JUMP_F, 0.0, 3.0), none());
    slide(&mut t, 10, 0.0, 0.0, btn(R));
    let a = one(&game(&t), WAVEDASH);
    assert_eq!((a.success, data(&a, "airFrames")), (true, &1.into()));
}

#[test]
fn wavedash_misses() {
    // Clicked on the jumpsquat's last frame: only a jump comes out (the fixture at 421, Roy).
    let mut t = Track::default();
    jumpsquat(&mut t, |k| if k == 3 { btn(R) } else { none() });
    let f = t.next();
    t.add(12, air(JUMP_F, 0.0, 10.0), btn(R));
    let a = one(&game(&t), WAVEDASH);
    assert_eq!(
        (a.frame, a.miss.as_deref(), a.off_by),
        (f, Some("jumpsquat"), Some(1))
    );
    assert_eq!(
        a.text,
        "Falcon tried to wavedash: L/R clicked 1 frame before leaving the ground, so only a jump came out"
    );

    // Hit out of the air dodge: not judged.
    let mut t = Track::default();
    jumpsquat(&mut t, |_| none());
    t.add(1, air(JUMP_F, 0.0, 3.0), none());
    t.add(2, air(AIR_DODGE, 0.0, 3.0), btn(R));
    t.add(12, air(DAMAGE_FLY, 0.0, 10.0), none());
    assert!(of(&game(&t), WAVEDASH).is_empty());

    // An analog press in the jumpsquat without a click isn't an attempt.
    let mut t = Track::default();
    jumpsquat(&mut t, |k| if k >= 2 { analog_r(1.0) } else { none() });
    t.add(12, air(JUMP_F, 0.0, 10.0), analog_r(1.0));
    assert!(of(&game(&t), WAVEDASH).is_empty());

    // A shield held from before the jump (jump out of shield) isn't an attempt either.
    let mut t = Track::default();
    t.add(5, ground(SHIELD, 0.0), btn(R));
    t.add(4, ground(KNEE_BEND, 0.0), btn(R));
    t.add(12, air(JUMP_F, 0.0, 10.0), btn(R));
    assert!(of(&game(&t), WAVEDASH).is_empty());

    // A flat air dodge one frame into the jump that doesn't reach the ground.
    let mut t = Track::default();
    jumpsquat(&mut t, |_| none());
    t.add(1, air(JUMP_F, 0.0, 3.0), none());
    let dodge = t.next();
    t.add(14, air(AIR_DODGE, 0.0, 5.0), plus(btn(R), stick(1.0, 0.0)));
    let a = one(&game(&t), WAVEDASH);
    assert_eq!((a.frame, a.miss.as_deref(), a.off_by), (dodge, Some("air"), None));
    assert_eq!(data(&a, "angle"), 0.0);
}

#[test]
fn waveland_on_a_platform() {
    let mut t = Track::default();
    t.add(10, air(FALL, 0.0, 35.0), none());
    let dodge = t.next();
    t.add(3, air(AIR_DODGE, 0.0, 30.0), plus(btn(L), stick(-0.7, -0.7)));
    let f = t.next();
    slide(&mut t, 10, 0.0, 27.2, btn(L));
    let g = game(&t);
    let a = one(&g, WAVELAND);
    assert!(a.success);
    assert_eq!((a.frame, a.input_frame), (f, Some(dodge)));
    assert_eq!(
        (data(&a, "platform"), data(&a, "airFrames")),
        (&true.into(), &3.into())
    );
    assert_eq!(a.text, "Falcon wavelanded on a platform");
    assert!(of(&g, WAVEDASH).is_empty());
}

// ---- Ledgedash ----

/// Hanging from the ledge, intangible, for 10 frames.
fn hang(t: &mut Track) {
    t.add(
        10,
        with(air(LEDGE_HANG, -86.0, -5.0), |p| p.hurtbox = Some(2)),
        none(),
    );
}

/// Letting go (2 frames falling), double-jumping (3 frames), air-dodging (`dodge` frames), all
/// still intangible.
fn drop_jump_dodge(t: &mut Track, dodge: usize) {
    let i = |p: Post| with(p, |p| p.hurtbox = Some(2));
    t.add(2, i(air(FALL, -86.0, -8.0)), stick(-1.0, 0.0));
    t.add(3, i(air(DOUBLE_JUMP, -86.0, -3.0)), btn(X));
    t.add(
        dodge,
        i(air(AIR_DODGE, -84.0, 2.0)),
        plus(btn(R), stick(0.8, -0.6)),
    );
}

#[test]
fn ledgedash_success_with_galint() {
    let mut t = Track::default();
    hang(&mut t);
    let release = t.next();
    drop_jump_dodge(&mut t, 2);
    let land = t.next();
    t.add(
        10,
        with(ground(LANDING_SPECIAL, -80.0), |p| p.hurtbox = Some(2)),
        none(),
    );
    t.add(3, with(ground(WAIT, -70.0), |p| p.hurtbox = Some(2)), none());
    t.add(10, ground(WAIT, -70.0), none());
    let a = one(&game(&t), LEDGEDASH);
    assert!(a.success);
    assert_eq!((a.frame, a.frame_end), (release, Some(land)));
    assert_eq!(
        (
            data(&a, "dropToJump"),
            data(&a, "jumpToAirDodge"),
            data(&a, "galint")
        ),
        (&2.into(), &3.into(), &3.into())
    );
    assert_eq!(
        a.text,
        "Falcon ledgedashed (jump 2 frames after letting go, air dodge 3 frames later), 3 invincible frames left"
    );

    // Vulnerable 2 frames before the landing lag ends: negative GALINT.
    let mut t = Track::default();
    hang(&mut t);
    drop_jump_dodge(&mut t, 2);
    t.add(
        8,
        with(ground(LANDING_SPECIAL, -80.0), |p| p.hurtbox = Some(2)),
        none(),
    );
    t.add(2, ground(LANDING_SPECIAL, -80.0), none());
    t.add(10, ground(WAIT, -70.0), none());
    assert_eq!(data(&one(&game(&t), LEDGEDASH), "galint"), -2);
}

#[test]
fn ledgedash_misses() {
    // Air-dodged back onto the ledge.
    let mut t = Track::default();
    hang(&mut t);
    drop_jump_dodge(&mut t, 4);
    t.add(5, air(LEDGE_CATCH, -86.0, -5.0), none());
    assert_eq!(one(&game(&t), LEDGEDASH).miss.as_deref(), Some("regrab"));

    // Air-dodged and fell helpless.
    let mut t = Track::default();
    hang(&mut t);
    drop_jump_dodge(&mut t, 4);
    t.add(45, air(SPECIAL_FALL, -90.0, -30.0), none());
    assert_eq!(one(&game(&t), LEDGEDASH).miss.as_deref(), Some("fell"));

    // Got up with the air dodge pressed.
    let mut t = Track::default();
    hang(&mut t);
    let f = t.next();
    t.add(1, ground(LEDGE_GETUP, -84.0), stick(1.0, 0.0));
    t.add(25, ground(LEDGE_GETUP, -84.0), btn(R));
    let a = one(&game(&t), LEDGEDASH);
    assert_eq!(
        (a.miss.as_deref(), a.confident, a.input_frame),
        (Some("got-up"), false, Some(f + 1))
    );

    // A drop jump onto the stage without an air dodge isn't an attempt.
    let mut t = Track::default();
    hang(&mut t);
    t.add(2, air(FALL, -86.0, -8.0), none());
    t.add(10, air(DOUBLE_JUMP, -80.0, 10.0), btn(X));
    t.add(5, ground(WAIT, -75.0), none());
    assert!(of(&game(&t), LEDGEDASH).is_empty());
}

// ---- Shield drop ----

fn on_platform(state: u16) -> Post {
    with(ground(state, 0.0), |p| p.y = 27.2)
}

#[test]
fn shield_drop_and_rolled_spot_dodge() {
    let mut t = Track::default();
    t.add(5, on_platform(SHIELD), btn(R));
    let f = t.next();
    t.add(
        5,
        with(air(PLATFORM_DROP, 0.0, 25.0), |p| p.y = 25.0),
        plus(btn(R), stick(-0.5, -0.7)),
    );
    let a = one(&game(&t), SHIELD_DROP);
    assert!(a.success);
    assert_eq!((a.frame, a.text.as_str()), (f, "Falcon shield-dropped"));

    // Stick rolled from the side down to the bottom: a spot dodge instead.
    let mut t = Track::default();
    t.add(5, on_platform(SHIELD), btn(R));
    t.add(2, on_platform(SHIELD), plus(btn(R), stick(-0.95, 0.0)));
    t.add(20, on_platform(SPOT_DODGE), plus(btn(R), stick(-0.5, -0.85)));
    let a = one(&game(&t), SHIELD_DROP);
    assert_eq!((a.miss.as_deref(), a.confident), (Some("spot-dodge"), false));

    // Flicked straight down from the centre (the fixture's spot dodges): a meant spot dodge.
    let mut t = Track::default();
    t.add(5, on_platform(SHIELD), btn(R));
    t.add(1, on_platform(SHIELD), plus(btn(R), stick(0.0, -0.55)));
    t.add(20, on_platform(SPOT_DODGE), plus(btn(R), stick(0.0, -1.0)));
    assert!(of(&game(&t), SHIELD_DROP).is_empty());

    // On the main stage nothing is judged.
    let mut t = Track::default();
    t.add(5, ground(SHIELD, 0.0), btn(R));
    t.add(2, ground(SHIELD, 0.0), plus(btn(R), stick(-0.95, 0.0)));
    t.add(20, ground(SPOT_DODGE, 0.0), plus(btn(R), stick(-0.5, -0.85)));
    assert!(of(&game(&t), SHIELD_DROP).is_empty());
}

// ---- JC grab ----

#[test]
fn jc_grab_success_and_misses() {
    let mut t = Track::default();
    t.add(5, ground(WAIT, 0.0), none());
    t.add(1, ground(KNEE_BEND, 0.0), btn(X));
    t.add(1, ground(KNEE_BEND, 0.0), plus(btn(X), btn(Z)));
    let f = t.next();
    t.add(20, ground(GRAB, 0.0), none());
    let a = one(&game(&t), JC_GRAB);
    assert_eq!(
        (a.success, a.frame, data(&a, "jumpsquatFrames")),
        (true, f, &2.into())
    );

    // A pressed on the jumpsquat's second frame, R one frame later: an up-smash.
    let mut t = Track::default();
    t.add(5, ground(WAIT, 0.0), none());
    t.add(1, ground(KNEE_BEND, 0.0), btn(X));
    t.add(1, ground(KNEE_BEND, 0.0), btn(X | A));
    let grab = t.next();
    t.add(20, ground(USMASH, 0.0), btn(A | R));
    let a = one(&game(&t), JC_GRAB);
    assert_eq!(
        (a.miss.as_deref(), a.off_by, a.input_frame),
        (Some("up-smash"), Some(1), Some(grab))
    );
    assert_eq!(
        a.text,
        "Falcon tried to JC-grab but got an up-smash: A pressed 1 frame before the grab"
    );

    // Z on the first airborne frame: too late.
    let mut t = Track::default();
    t.add(5, ground(WAIT, 0.0), none());
    t.add(4, ground(KNEE_BEND, 0.0), btn(X));
    let f = t.next();
    t.add(10, air(JUMP_F, 0.0, 5.0), btn(X | Z));
    let a = one(&game(&t), JC_GRAB);
    assert_eq!((a.frame, a.miss.as_deref(), a.off_by), (f, Some("late"), Some(1)));

    // An up-smash out of a jumpsquat with no grab press isn't an attempt.
    let mut t = Track::default();
    t.add(5, ground(WAIT, 0.0), none());
    t.add(2, ground(KNEE_BEND, 0.0), btn(A));
    t.add(20, ground(USMASH, 0.0), btn(A));
    assert!(of(&game(&t), JC_GRAB).is_empty());
}

// ---- Dash back ----

#[test]
fn dash_back_success_and_slow_turn() {
    let left = |p: Post| with(p, |p| p.direction = -1.0);
    let mut t = Track::default();
    t.add(5, ground(DASH, 0.0), stick(1.0, 0.0));
    let f = t.next();
    t.add(1, left(ground(TURN, 0.0)), stick(-1.0, 0.0));
    t.add(5, left(ground(DASH, 0.0)), stick(-1.0, 0.0));
    let a = one(&game(&t), DASH_BACK);
    assert_eq!((a.success, a.frame, data(&a, "turnFrames")), (true, f, &1.into()));

    // The stick only got halfway: a 4-frame turn.
    let mut t = Track::default();
    t.add(5, ground(DASH, 0.0), stick(1.0, 0.0));
    t.add(4, left(ground(TURN, 0.0)), stick(-0.6, 0.0));
    t.add(5, left(ground(WAIT, 0.0)), none());
    let a = one(&game(&t), DASH_BACK);
    assert_eq!(
        (a.miss.as_deref(), data(&a, "turnFrames")),
        (Some("turn"), &4.into())
    );

    // A turn with the stick let go (a pivot) isn't judged.
    let mut t = Track::default();
    t.add(5, ground(DASH, 0.0), stick(1.0, 0.0));
    t.add(4, left(ground(TURN, 0.0)), none());
    t.add(5, left(ground(WAIT, 0.0)), none());
    assert!(of(&game(&t), DASH_BACK).is_empty());
}

// ---- Edge cancel ----

#[test]
fn edge_cancel_success_and_stayed() {
    // Final Destination's ledge is at 85.57; Falcon's nair has 15 frames of landing lag.
    let mut t = Track::default();
    t.add(5, air(NAIR, 79.0, 5.0), none());
    let f = t.next();
    t.add(3, ground(NAIR_LANDING, 80.0), none());
    t.add(10, air(FALL, 87.0, -2.0), none());
    let a = one(&game(&t), EDGE_CANCEL);
    assert!(a.success);
    assert_eq!((a.frame, a.frame_end), (f, Some(f + 3)));
    assert_eq!(
        (data(&a, "landingFrames"), data(&a, "lag")),
        (&3.into(), &15.into())
    );
    assert_eq!(
        a.text,
        "Falcon edge-cancelled nair: off the edge after 3 frames of 15"
    );

    // Launched or grabbed out of the landing: neither.
    for p in [air(DAMAGE_FLY, 80.0, 3.0), ground(GRABBED, 80.0)] {
        let mut t = Track::default();
        t.add(5, air(NAIR, 79.0, 5.0), none());
        t.add(4, ground(NAIR_LANDING, 80.0), none());
        t.add(10, p, none());
        assert!(of(&game(&t), EDGE_CANCEL).is_empty());
    }

    let mut t = Track::default();
    t.add(5, air(NAIR, 79.0, 5.0), none());
    t.add(15, ground(NAIR_LANDING, 80.0), none());
    t.add(5, ground(WAIT, 81.0), none());
    let a = one(&game(&t), EDGE_CANCEL);
    assert_eq!(a.miss.as_deref(), Some("stayed"));

    // Moving away from the ledge: not an attempt.
    let mut t = Track::default();
    t.add(5, air(NAIR, 81.0, 5.0), none());
    t.add(15, ground(NAIR_LANDING, 80.0), none());
    t.add(5, ground(WAIT, 79.0), none());
    assert!(of(&game(&t), EDGE_CANCEL).is_empty());
}

// ---- Short hop / full hop ----

/// Standing, then X held for `held` frames from the jumpsquat's first frame (4 frames), then a jump.
fn hop_game(held: usize, jump: Pre) -> (Game, Frame) {
    let mut t = Track::default();
    t.add(5, ground(WAIT, 0.0), none());
    for k in 0..4 {
        t.add(1, ground(KNEE_BEND, 0.0), if k < held { jump } else { none() });
    }
    let f = t.next();
    for k in 4..20 {
        t.add(1, air(JUMP_F, 0.0, 5.0), if k < held { jump } else { none() });
    }
    (game(&t), f)
}

#[test]
fn hops() {
    let (g, f) = hop_game(2, btn(X));
    let a = one(&g, HOP);
    assert_eq!((a.success, a.frame, data(&a, "hop")), (true, f, &"short".into()));

    // Held through the jumpsquat's last frame and released on the first airborne frame.
    let (g, f) = hop_game(4, btn(X));
    let a = one(&g, HOP);
    assert_eq!(
        (a.miss.as_deref(), a.off_by, a.confident, a.input_frame),
        (Some("full-hop"), Some(1), false, Some(f))
    );

    let (g, _) = hop_game(8, btn(X));
    let a = one(&g, HOP);
    assert_eq!((a.success, data(&a, "hop")), (true, &"full".into()));

    // Let go on the first airborne frame of a wavedash: not a hop that went wrong.
    let mut t = Track::default();
    jumpsquat(&mut t, |_| btn(X));
    t.add(1, air(JUMP_F, 0.0, 3.0), none());
    t.add(2, air(AIR_DODGE, 5.0, 1.0), btn(R));
    t.add(10, ground(LANDING_SPECIAL, 10.0), none());
    assert!(of(&game(&t), HOP).is_empty());
    assert!(one(&game(&t), WAVEDASH).success);

    // Tap jump (stick up) isn't judged.
    let (g, _) = hop_game(2, stick(0.0, 1.0));
    assert!(of(&g, HOP).is_empty());
}

// ---- Accidental actions ----

#[test]
fn accidental_roll_out_of_a_dash() {
    let mut t = Track::default();
    t.add(8, ground(DASH, 0.0), stick(-1.0, 0.0));
    let press = t.next();
    t.add(1, ground(GUARD_ON, 0.0), plus(btn(L), stick(-1.0, 0.0)));
    let f = t.next();
    t.add(20, ground(ROLL_F, 0.0), plus(btn(L), stick(-1.0, 0.0)));
    let a = one(&game(&t), ACCIDENTAL);
    assert_eq!(
        (a.frame, a.input_frame, a.miss.as_deref(), a.confident),
        (f, Some(press), Some("roll"), false)
    );

    // A flick from standing straight into a roll is a deliberate roll input (the fixture at 3221).
    let mut t = Track::default();
    t.add(5, ground(WAIT, 0.0), none());
    t.add(2, ground(DASH, 0.0), stick(-1.0, 0.0));
    t.add(20, ground(ROLL_F, 0.0), plus(btn(L), stick(-1.0, 0.0)));
    assert!(of(&game(&t), ACCIDENTAL).is_empty());

    // Shield first, then a flick: a roll out of shield, meant.
    let mut t = Track::default();
    t.add(8, ground(DASH, 0.0), stick(-1.0, 0.0));
    t.add(1, ground(GUARD_ON, 0.0), btn(L));
    t.add(20, ground(ROLL_F, 0.0), plus(btn(L), stick(1.0, 0.0)));
    assert!(of(&game(&t), ACCIDENTAL).is_empty());
}

#[test]
fn accidental_self_destruct_and_ledge_snap() {
    // Falcon walks off the right side, air-dodges offstage and falls helpless past the ledge,
    // facing away from it, to the bottom blast zone. Nobody hit him.
    let mut t = Track::default();
    t.add(10, ground(WAIT, 80.0), none());
    t.add(10, air(FALL, 95.0, 10.0), none());
    let dodge = t.next();
    t.add(5, air(AIR_DODGE, 95.0, 5.0), btn(R));
    let snap = t.next();
    for k in 0..30 {
        t.add(1, air(SPECIAL_FALL, 90.0, -10.0 - 10.0 * k as f32), none());
    }
    let death = t.next();
    t.add(10, with(air(DEAD_BOTTOM, 90.0, -300.0), |p| p.stocks = 3), none());
    let found = of(&game(&t), ACCIDENTAL);
    assert_eq!(found.len(), 2, "{found:#?}");
    let sd = &found[0];
    assert_eq!(
        (sd.frame, sd.frame_end, sd.miss.as_deref()),
        (dodge, Some(death), Some("self-destruct"))
    );
    assert_eq!(data(sd, "move"), "air dodge");
    assert_eq!(sd.text, "Falcon self-destructed after an air dodge offstage");
    let ls = &found[1];
    assert_eq!((ls.frame, ls.miss.as_deref()), (snap, Some("ledge-snap")));
    assert_eq!(data(ls, "facingAway"), true);
}

// ---- Rates and serialisation ----

#[test]
fn rates_count_attempts_successes_and_misses_per_player_and_check() {
    let mk = |port: u8, check: &str, miss: Option<&str>| Attempt {
        check: check.to_string(),
        port,
        frame: 0,
        frame_end: None,
        success: miss.is_none(),
        miss: miss.map(str::to_string),
        off_by: None,
        input_frame: None,
        confident: true,
        text: String::new(),
        data: serde_json::Map::new(),
    };
    let attempts = [
        mk(1, TECH, None),
        mk(0, TECH, Some("late")),
        mk(0, L_CANCEL, Some("early")),
        mk(0, L_CANCEL, None),
        mk(0, L_CANCEL, Some("early")),
        mk(0, L_CANCEL, Some("late")),
    ];
    let r = rates(&attempts);
    let summary: Vec<_> = r
        .iter()
        .map(|r| (r.port, r.check.as_str(), r.successes, r.attempts))
        .collect();
    assert_eq!(summary, [(0, L_CANCEL, 1, 4), (0, TECH, 0, 1), (1, TECH, 1, 1)]);
    assert_eq!(r[0].misses, [("early".to_string(), 2), ("late".to_string(), 1)]);
    assert_eq!(r[0].ratio(), Some(0.25));

    let json = serde_json::to_string(&attempts[1]).unwrap_or_default();
    assert!(
        json.contains("\"offBy\":null") && json.contains("\"inputFrame\""),
        "{json}"
    );
    let back: Attempt = serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(back, attempts[1]);
}

#[test]
fn every_check_is_registered() {
    for id in [
        L_CANCEL,
        TECH,
        WAVEDASH,
        WAVELAND,
        LEDGEDASH,
        SHIELD_DROP,
        JC_GRAB,
        DASH_BACK,
        EDGE_CANCEL,
        HOP,
        ACCIDENTAL,
    ] {
        assert!(check(id).is_some(), "{id}");
    }
    assert_eq!(check("nope"), None);
}

// ---- Fixtures ----

fn fixture(name: &str) -> Vec<Attempt> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/fixtures")
        .join(name);
    let replay = svr_replay::read_frames(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    analyze_replay(&replay)
}

/// The one attempt of `check` by `port` at `frame`.
fn at<'a>(attempts: &'a [Attempt], check: &str, port: u8, frame: Frame) -> &'a Attempt {
    let found: Vec<_> = attempts
        .iter()
        .filter(|a| a.check == check && a.port == port && a.frame == frame)
        .collect();
    assert_eq!(found.len(), 1, "{check} P{} at {frame}: {found:#?}", port + 1);
    found[0]
}

#[test]
fn fd_puff_falcon_hand_checked_attempts() {
    // P1 (port 0) Jigglypuff, P2 (port 1) Captain Falcon.
    let at_ = fixture("ko-fd-puff-falcon-v3.20.slp");

    // Bair landing at 2484: R in analog at 2477 and clicked at 2478, both during 6 frames of
    // hitlag (2476–2481): 3 frames for the game. L-cancelled.
    let a = at(&at_, L_CANCEL, 1, 2484);
    assert!(a.success);
    assert_eq!(
        (a.input_frame, data(a, "framesBeforeLanding")),
        (Some(2477), &3.into())
    );
    // Uair landing at 2920: R analog at 2913 (7 frames), clicked at 2914: missed, 1 frame early.
    let a = at(&at_, L_CANCEL, 1, 2920);
    assert_eq!(
        (a.miss.as_deref(), a.off_by, a.input_frame),
        (Some("early"), Some(1), Some(2913))
    );
    // Dair landing at 1159: pressed one frame after landing.
    let a = at(&at_, L_CANCEL, 1, 1159);
    assert_eq!((a.miss.as_deref(), a.off_by), (Some("late"), Some(1)));
    // Dair at 978 slid off the edge after 3 frames: an edge cancel, not a missed L-cancel.
    assert!(at_.iter().all(|a| !(a.check == L_CANCEL && a.frame == 978)));
    assert!(at(&at_, EDGE_CANCEL, 1, 978).success);
    // Puff's fair at 762: no press at all.
    assert_eq!(at(&at_, L_CANCEL, 0, 762).miss.as_deref(), Some("no-input"));

    // Falcon techs in place at 1284 (R analog at 1281, clicked at 1282).
    let a = at(&at_, TECH, 1, 1284);
    assert_eq!((a.success, data(a, "framesBeforeGround")), (true, &3.into()));
    // Falcon misses the tech at 5170, pressing 5 frames after hitting the ground.
    let a = at(&at_, TECH, 1, 5170);
    assert_eq!(
        (a.miss.as_deref(), a.off_by, a.input_frame),
        (Some("late"), Some(5), Some(5175))
    );
    // Puff's missed tech at 4506: nothing pressed.
    assert_eq!(at(&at_, TECH, 0, 4506).miss.as_deref(), Some("no-input"));

    // Wavedashes: jumpsquat 68–71, R analog at 70 and clicked at 72, special landing at 72.
    let a = at(&at_, WAVEDASH, 1, 72);
    assert_eq!((a.success, data(a, "airFrames")), (true, &0.into()));
    // Jumpsquat 912–915, R analog at 915 (no air dodge), clicked at 918: air dodge 2 frames late.
    let a = at(&at_, WAVEDASH, 1, 921);
    assert_eq!((a.input_frame, data(a, "airFrames")), (Some(918), &2.into()));
    // R clicked on the jumpsquat's last frame (386): a jump at 387.
    let a = at(&at_, WAVEDASH, 1, 387);
    assert_eq!((a.miss.as_deref(), a.off_by), (Some("jumpsquat"), Some(1)));

    // Jumpsquat at 5601 (X), Z at 5602: grab out of a 1-frame jumpsquat.
    let a = at(&at_, JC_GRAB, 1, 5602);
    assert_eq!((a.success, data(a, "jumpsquatFrames")), (true, &1.into()));
    // X held on 5409–5410 of the jumpsquat 5409–5412: a short hop at 5413.
    let a = at(&at_, HOP, 1, 5413);
    assert_eq!(
        (a.success, data(a, "hop"), data(a, "held")),
        (true, &"short".into(), &2.into())
    );
}

#[test]
fn dl_puff_ditto_hand_checked_attempts() {
    let at_ = fixture("timeout-dl-puff-ditto-v3.19.1.slp");
    // P2 shields on the side platform (y 30.2) with the stick at x −0.45, rolls it down to
    // (−0.46, −0.49) at 1201 and drops through at 1202.
    assert!(at(&at_, SHIELD_DROP, 1, 1202).success);
    // A waveland onto a platform at 1590.
    let a = at(&at_, WAVELAND, 1, 1590);
    assert_eq!((a.success, data(a, "platform")), (true, &true.into()));
    // P2 jumps off and Rollouts (0x172) under the ledge, dying at 25499 (5.1's self-destruct).
    let a = at(&at_, ACCIDENTAL, 1, 25384);
    assert_eq!(
        (a.miss.as_deref(), a.frame_end),
        (Some("self-destruct"), Some(25499))
    );
    assert_eq!(
        (data(a, "move"), data(a, "state")),
        (&"special".into(), &0x172.into())
    );
}

#[test]
fn ps_roy_puff_clicks_in_the_jumpsquat() {
    // Roy's jumpsquat 416–420 with the stick down-forward, R clicked on 420: only a jump at 421.
    let at_ = fixture("ko-ps-roy-puff-v3.19.1.slp");
    let a = at(&at_, WAVEDASH, 0, 421);
    assert_eq!(
        (a.miss.as_deref(), a.off_by, a.input_frame),
        (Some("jumpsquat"), Some(1), Some(420))
    );
}

/// The success counts agree with slippi-js's action counts (a separate implementation, read from
/// `test/fixtures/expected/stats/`) on every 1v1 fixture: L-cancels (successes and misses),
/// wavedashes, wavelands, techs (ground techs and misses) and edge cancels.
#[test]
fn counts_match_slippi_js_action_counts() {
    for name in [
        "ko-fd-puff-falcon-v3.20",
        "ko-ps-roy-puff-v3.19.1",
        "lras-fod-fox-puff-v3.19.0",
        "timeout-dl-puff-ditto-v3.19.1",
    ] {
        let attempts = fixture(&format!("{name}.slp"));
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures/expected/stats")
            .join(format!("{name}.json"));
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let expected: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let Some(counts) = expected["actionCounts"].as_array() else {
            panic!("{name}: no actionCounts");
        };
        for c in counts {
            let port = c["playerIndex"].as_u64().unwrap_or(9) as u8;
            let n = |check: &str, success: bool| {
                attempts
                    .iter()
                    .filter(|a| a.port == port && a.check == check && a.success == success)
                    .count() as u64
            };
            let js = |path: &[&str]| path.iter().fold(c, |v, k| &v[*k]).as_u64().unwrap_or(9999);
            let techs = js(&["groundTechCount", "away"])
                + js(&["groundTechCount", "in"])
                + js(&["groundTechCount", "neutral"]);
            let ours = [
                n(L_CANCEL, true),
                n(L_CANCEL, false),
                n(WAVEDASH, true),
                n(WAVELAND, true),
                n(TECH, true),
                n(TECH, false),
                n(EDGE_CANCEL, true),
            ];
            let theirs = [
                js(&["lCancelCount", "success"]),
                js(&["lCancelCount", "fail"]),
                js(&["wavedashCount"]),
                js(&["wavelandCount"]),
                techs,
                js(&["groundTechCount", "fail"]),
                js(&["edgeCancelCount", "success"]),
            ];
            assert_eq!(ours, theirs, "{name} P{}: ours vs slippi-js", port + 1);
        }
    }
}

#[test]
fn broken_and_doubles_fixtures_dont_fail() {
    for name in [
        "broken-corrupt-unknown-event.slp",
        "broken-end-method-9.slp",
        "broken-peppi-panic.slp",
        "broken-truncated.slp",
        "doubles-lras-v3.19.1.slp",
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name);
        if let Ok(replay) = svr_replay::read_frames(&path) {
            let attempts = analyze_replay(&replay);
            let _ = rates(&attempts);
        }
    }
}
