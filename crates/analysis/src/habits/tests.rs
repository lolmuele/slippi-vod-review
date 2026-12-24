//! Tests: hand-built games for every situation, the tables and the punished-habit events, and
//! hand-checked choices and tables on the fixtures (listed in `test/fixtures/README.md`).

use super::*;
use crate::events::states;
use crate::stats::{GameFrame, Player, PlayerFrame, Post, Pre, Stats};
use std::path::Path;
use svr_core::consts::FIRST_FRAME;

// ---- Building games ----

const FOX: u8 = 0x01; // internal ids
const FALCON: u8 = 0x02;

const WAIT: u16 = 0x0e;
const DASH: u16 = 0x14;
const KNEE_BEND: u16 = 0x18;
const JUMP_F: u16 = 0x19;
const FALL: u16 = 0x1d;
const LANDING_STATE: u16 = 0x2a;
const NAIR: u16 = 0x41;
const NAIR_LANDING: u16 = 0x46;
const TUMBLE: u16 = 0x57; // a damage state
const GUARD_ON: u16 = 0xb2;
const GUARD: u16 = 0xb3;
const GRAB: u16 = 0xd4;
const CAPTURED: u16 = 0xdf;
const ROLL_F: u16 = 0xe9;
const SPOT_DODGE: u16 = 0xeb;
const UP_B: u16 = 0x161; // a character state

fn stand(x: f32) -> Post {
    Post {
        state: WAIT,
        state_age: Some(0.0),
        stocks: 4,
        x,
        direction: 1.0,
        airborne: Some(false),
        jumps_left: Some(2),
        shield: 60.0,
        ..Post::default()
    }
}

fn on(state: u16, x: f32) -> Post {
    Post { state, ..stand(x) }
}

fn air(state: u16, x: f32, y: f32, jumps: u8) -> Post {
    Post {
        state,
        y,
        airborne: Some(true),
        jumps_left: Some(jumps),
        ..stand(x)
    }
}

/// Frames that add to a player's track.
#[derive(Default)]
struct Track(Vec<Post>);

impl Track {
    /// `n` frames of `p`.
    fn add(&mut self, n: usize, p: Post) -> &mut Self {
        self.0.extend(std::iter::repeat_n(p, n));
        self
    }

    /// `n` frames of `p` moving from x `from` to `to` (on the last frame).
    fn slide(&mut self, n: usize, p: Post, from: f32, to: f32) -> &mut Self {
        for k in 0..n {
            let t = if n > 1 { k as f32 / (n - 1) as f32 } else { 1.0 };
            self.0.push(Post {
                x: from + (to - from) * t,
                ..p
            });
        }
        self
    }

    /// From frame index `i` on: `pct` percent, last hit by port `by` (a hit at `i`).
    fn hit_at(&mut self, i: usize, pct: f32, by: u8) -> &mut Self {
        for p in self.0.iter_mut().skip(i) {
            p.percent = pct;
            p.last_hit_by = Some(by);
        }
        self
    }

    fn len(&self) -> usize {
        self.0.len()
    }
}

/// A 1v1 on Final Destination (ledges at ±85.57): Fox (port 0) vs Falcon (port 1). The shorter
/// track keeps its last frame.
fn game(a: &[Post], b: &[Post]) -> Game {
    let n = a.len().max(b.len());
    let get = |v: &[Post], i: usize, ch: u8| -> Post {
        let mut p = *v.get(i).or(v.last()).unwrap_or(&Post::default());
        p.character = ch;
        p
    };
    Game {
        players: vec![Player { index: 0, team: None }, Player { index: 1, team: None }],
        is_teams: false,
        stage: 32,
        frames: (0..n)
            .map(|i| GameFrame {
                frame: FIRST_FRAME + i as Frame,
                players: [
                    Some(PlayerFrame {
                        pre: Pre::default(),
                        post: get(a, i, FOX),
                    }),
                    Some(PlayerFrame {
                        pre: Pre::default(),
                        post: get(b, i, FALCON),
                    }),
                    None,
                    None,
                ],
            })
            .collect(),
        latest_frame: FIRST_FRAME + n as Frame - 1,
        complete: true,
    }
}

fn no_stats() -> Stats {
    Stats {
        game_complete: true,
        last_frame: 0,
        playable_frame_count: 0,
        stocks: Vec::new(),
        conversions: Vec::new(),
        combos: Vec::new(),
        action_counts: Vec::new(),
        overall: Vec::new(),
    }
}

/// The game's 5.1 events (with `punished-habit`) and choices.
fn run(fox: &Track, falcon: &Track) -> (Vec<GameEvent>, Vec<Choice>) {
    let g = game(&fox.0, &falcon.0);
    let events = crate::events::detect(&g, &no_stats(), &EventThresholds::default());
    let choices = analyze(&g, &events);
    (events, choices)
}

/// Frame number of index `i` in a hand-built game.
fn f(i: usize) -> Frame {
    FIRST_FRAME + i as Frame
}

/// (frame, option, punished at) of the choices in `situation`.
fn picks(choices: &[Choice], situation: &str) -> Vec<(Frame, String, Option<Frame>)> {
    choices
        .iter()
        .filter(|c| c.situation == situation)
        .map(|c| (c.frame, c.option.clone(), c.punished_at))
        .collect()
}

fn pick(i: usize, option: &str, punished: Option<usize>) -> (Frame, String, Option<Frame>) {
    (f(i), option.to_string(), punished.map(f))
}

fn falcon_at(x: f32, n: usize) -> Track {
    let mut t = Track::default();
    t.add(n, stand(x));
    t
}

// ---- Situations ----

#[test]
fn out_of_shield_options_held_shield_and_punishes() {
    let stun = || Post {
        state: states::SHIELDSTUN,
        shield: 50.0,
        ..stand(0.0)
    };
    let mut fox = Track::default();
    fox.add(10, on(GUARD, 0.0))
        .add(8, stun()) // 10: hit on the shield
        .add(2, on(GUARD, 0.0)) // 18: stun over
        .add(3, on(KNEE_BEND, 0.0)) // 20: jump-cancelled grab
        .add(7, on(GRAB, 0.0))
        .add(10, stand(0.0))
        .add(10, on(GUARD, 0.0)) // 40
        .add(8, stun()) // 50
        .slide(12, on(ROLL_F, 0.0), 0.0, 24.0) // 58: rolls past Falcon (at 10)
        .add(20, stand(24.0)) // 70; hit at 75
        .add(10, on(GUARD, 24.0)) // 90
        .add(8, Post { x: 24.0, ..stun() }) // 100
        .add(42, on(GUARD, 24.0)) // 108: holds it
        .add(10, stand(24.0));
    fox.hit_at(75, 12.0, 1);
    let (events, choices) = run(&fox, &falcon_at(10.0, 1));
    assert_eq!(
        picks(&choices, OUT_OF_SHIELD),
        [
            pick(20, "grab", None),
            pick(58, "roll toward", Some(75)),
            pick(108, "held shield", None)
        ]
    );
    assert!(picks(&choices, SHIELD_PRESSURE).is_empty());
    let roll = choices.iter().find(|c| c.frame == f(58)).map(|c| c.punished_by);
    assert_eq!(roll, Some(Some(1)));
    assert!(events.iter().all(|e| e.kind != "punished-habit"));
}

#[test]
fn shield_pressure_is_the_stun_after_the_last_hit() {
    // Three hits 4 frames apart (each restarts the 8-frame stun): 5.1's shield pressure.
    let mut fox = Track::default();
    fox.add(10, on(GUARD, 0.0));
    for (k, hit) in [10usize, 14, 18].iter().enumerate() {
        assert_eq!(fox.len(), *hit);
        for age in 0..if k == 2 { 8 } else { 4 } {
            fox.add(
                1,
                Post {
                    state: states::SHIELDSTUN,
                    state_age: Some(age as f32),
                    shield: 50.0 - k as f32,
                    ..stand(0.0)
                },
            );
        }
    }
    fox.add(20, on(SPOT_DODGE, 0.0)).add(40, stand(0.0)); // 26
    let (events, choices) = run(&fox, &falcon_at(10.0, 1));
    assert_eq!(events.iter().filter(|e| e.kind == "shield-pressure").count(), 1);
    assert_eq!(picks(&choices, OUT_OF_SHIELD), [pick(26, "spot dodge", None)]);
    assert_eq!(picks(&choices, SHIELD_PRESSURE), [pick(26, "spot dodge", None)]);
}

#[test]
fn techs_missed_techs_and_getups() {
    let tumble = |x| air(TUMBLE, x, 10.0, 1);
    let mut fox = Track::default();
    fox.add(10, stand(0.0))
        .add(5, tumble(0.0))
        .add(20, on(states::TECH_IN_PLACE, 0.0)) // 15
        .add(10, stand(0.0))
        .add(5, tumble(0.0))
        .slide(20, on(states::TECH_FORWARD, 0.0), 0.0, 20.0) // 50: toward Falcon (at 30)
        .add(10, stand(20.0))
        .add(5, tumble(20.0))
        .slide(20, on(states::TECH_BACKWARD, 0.0), 20.0, 0.0) // 85: away
        .add(5, stand(0.0))
        .add(5, tumble(0.0))
        .add(10, on(states::DOWN_UP, 0.0)) // 115: missed, face up
        .add(10, on(0xb8, 0.0)) // lying
        .slide(15, on(0xbd, 0.0), 0.0, -15.0) // 135: rolls away
        .add(10, stand(-15.0))
        .add(5, tumble(-15.0))
        .add(10, on(states::DOWN_DOWN, -15.0)) // 165: missed, face down
        .add(5, on(0xc0, -15.0))
        .add(10, on(0xc3, -15.0)) // 180: get-up attack
        .add(40, stand(-15.0)); // hit at 200
    fox.hit_at(200, 10.0, 1);
    let (_, choices) = run(&fox, &falcon_at(30.0, 1));
    assert_eq!(
        picks(&choices, TECH),
        [
            pick(15, "tech in place", None),
            pick(50, "tech toward", None),
            pick(85, "tech away", None),
            pick(115, "missed", None),
            pick(165, "missed", Some(200)),
        ]
    );
    assert_eq!(
        picks(&choices, GETUP),
        [
            pick(135, "roll away", None),
            pick(180, "get-up attack", Some(200))
        ]
    );
    assert!(
        picks(&choices, LANDING).is_empty(),
        "tumble landings aren't after a jump"
    );
}

#[test]
fn jab_reset_while_lying_isnt_a_getup() {
    let mut fox = Track::default();
    fox.add(10, stand(0.0))
        .add(5, air(TUMBLE, 0.0, 10.0, 1))
        .add(10, on(states::DOWN_UP, 0.0)) // 15
        .add(10, on(0xb9, 0.0)) // 25: jab reset
        .add(40, stand(0.0));
    fox.hit_at(25, 5.0, 1);
    let (_, choices) = run(&fox, &falcon_at(30.0, 1));
    assert_eq!(picks(&choices, TECH), [pick(15, "missed", Some(25))]);
    assert!(picks(&choices, GETUP).is_empty());
}

#[test]
fn first_action_after_landing_near_the_opponent() {
    let mut fox = Track::default();
    fox.add(10, stand(0.0))
        .add(10, air(JUMP_F, 0.0, 10.0, 1))
        .add(4, on(LANDING_STATE, 0.0)) // 20
        .add(6, stand(0.0)) // standing doesn't count
        .add(10, on(DASH, 0.0)) // 30: facing Falcon (at 30)
        .add(10, stand(0.0))
        .add(10, air(FALL, 0.0, 10.0, 1))
        .add(4, on(LANDING_STATE, 0.0)) // 60
        .add(36, stand(0.0)) // 64: waits
        .add(10, air(NAIR, 0.0, 10.0, 1))
        .add(4, on(NAIR_LANDING, 0.0)) // 110
        .add(6, on(GUARD_ON, 0.0)) // 114: shields …
        .add(10, on(CAPTURED, 0.0)) // 120: … and is grabbed
        .add(10, stand(0.0))
        .add(10, air(JUMP_F, -60.0, 10.0, 1))
        .add(4, on(LANDING_STATE, -60.0)) // 150: too far from Falcon
        .add(16, stand(-60.0))
        .add(10, air(TUMBLE, 0.0, 10.0, 1))
        .add(4, on(LANDING_STATE, 0.0)) // 180: from tumble
        .add(40, stand(0.0));
    let (_, choices) = run(&fox, &falcon_at(30.0, 1));
    assert_eq!(
        picks(&choices, LANDING),
        [
            pick(30, "dash toward", None),
            pick(64, "wait", None),
            pick(114, "shield", Some(120)),
        ]
    );
}

#[test]
fn landing_options_are_named_by_what_starts() {
    // A jump-cancelled grab and a dash away (Fox faces away from Falcon).
    let mut fox = Track::default();
    fox.add(10, stand(0.0))
        .add(10, air(JUMP_F, 0.0, 10.0, 1))
        .add(4, on(LANDING_STATE, 0.0)) // 20
        .add(3, on(KNEE_BEND, 0.0)) // 24
        .add(10, on(GRAB, 0.0))
        .add(10, stand(0.0))
        .add(10, air(JUMP_F, 0.0, 10.0, 1))
        .add(4, on(LANDING_STATE, 0.0)) // 57
        .add(
            10,
            Post {
                direction: -1.0,
                ..on(DASH, 0.0)
            },
        ) // 61
        .add(40, stand(0.0));
    let (_, choices) = run(&fox, &falcon_at(30.0, 1));
    assert_eq!(
        picks(&choices, LANDING),
        [pick(24, "grab", None), pick(61, "dash away", None)]
    );
}

/// Hangs from the left ledge for 5 frames, then gets up (10 frames) and stands.
fn ledge_get_up(t: &mut Track) -> usize {
    t.add(5, air(states::LEDGE_HANG, -90.0, -9.0, 2));
    let at = t.len();
    t.add(10, air(states::LEDGE_GETUP, -85.0, 0.0, 2))
        .add(60, stand(-70.0));
    at
}

#[test]
fn ledge_options_and_a_punished_habit() {
    let mut fox = Track::default();
    let a = ledge_get_up(&mut fox);
    let b = ledge_get_up(&mut fox);
    let c = ledge_get_up(&mut fox);
    fox.add(5, air(states::LEDGE_HANG, -90.0, -9.0, 2));
    let d = fox.len();
    fox.add(30, air(FALL, -95.0, -40.0, 2))
        .add(10, air(states::LEDGE_HANG, -90.0, -9.0, 2));
    let hit = c + 20;
    fox.hit_at(hit, 13.0, 1);
    let (events, choices) = run(&fox, &falcon_at(-50.0, 1));
    assert_eq!(
        picks(&choices, LEDGE),
        [
            pick(a, "get up", None),
            pick(b, "get up", None),
            pick(c, "get up", Some(hit)),
            pick(d, "drop", None),
        ]
    );
    let habits: Vec<_> = events.iter().filter(|e| e.kind == "punished-habit").collect();
    assert_eq!(habits.len(), 1, "{habits:#?}");
    let e = habits[0];
    assert_eq!(
        (e.frame_start, e.frame_end, e.actor_port, e.target_port),
        (f(c), Some(f(hit)), Some(1), Some(0))
    );
    assert_eq!(
        e.label,
        "Falcon punishes Fox's habit: ledge option — get up (3 times in a row)"
    );
    assert_eq!(e.data["streak"], 3);
    assert_eq!(e.data["samples"], 3);
}

/// Fox is hit off the right side of the stage at 10 (from x 80) and in tumble until 20.
fn knocked_off() -> Track {
    let mut fox = Track::default();
    fox.add(10, stand(80.0))
        .add(1, air(TUMBLE, 84.0, 10.0, 1))
        .add(9, air(TUMBLE, 100.0, 5.0, 1));
    fox.hit_at(10, 30.0, 1);
    fox
}

#[test]
fn recovery_high_with_up_b() {
    let mut fox = knocked_off();
    for k in 0..10 {
        fox.add(1, air(UP_B, 100.0, 5.0 + 5.0 * k as f32, 1)); // 20: up to y 50
    }
    for k in 0..15 {
        let x = 95.0 - k as f32;
        fox.add(1, air(states::SPECIAL_FALL_FIRST, x, 45.0 - 3.0 * k as f32, 0)); // 30
    }
    fox.add(40, stand(75.0)); // 45: on the stage
    fox.hit_at(10, 30.0, 1);
    let (events, choices) = run(&fox, &falcon_at(0.0, 1));
    assert!(events.iter().any(|e| e.kind == "recovery"), "{events:#?}");
    assert_eq!(picks(&choices, RECOVERY), [pick(20, "high", None)]);
    assert_eq!(picks(&choices, RECOVERY_MOVE), [pick(20, "special", None)]);
}

#[test]
fn recovery_to_the_ledge_with_the_double_jump_punished_on_the_ledge() {
    let mut fox = knocked_off();
    fox.add(5, air(states::DOUBLE_JUMP_FORWARD, 100.0, -5.0, 0)) // 20
        .add(15, air(FALL, 95.0, -20.0, 0)) // 25
        .add(10, air(states::LEDGE_HANG, 90.0, -9.0, 2)) // 40
        .add(30, stand(80.0));
    fox.hit_at(10, 30.0, 1).hit_at(60, 40.0, 1); // 20 frames after grabbing the ledge
    let (_, choices) = run(&fox, &falcon_at(0.0, 1));
    assert_eq!(picks(&choices, RECOVERY), [pick(20, "ledge", Some(60))]);
    assert_eq!(
        picks(&choices, RECOVERY_MOVE),
        [pick(20, "double jump", Some(60))]
    );
}

#[test]
fn the_hit_that_sends_them_off_doesnt_punish_the_recovery() {
    // Hit again in tumble offstage (a combo), then drifts back low.
    let mut fox = knocked_off();
    fox.add(10, air(TUMBLE, 100.0, 5.0, 0)) // 20
        .add(15, air(FALL, 90.0, 5.0, 0)) // 30
        .add(30, stand(80.0)); // 45
    fox.hit_at(10, 30.0, 1).hit_at(25, 40.0, 1);
    let (_, choices) = run(&fox, &falcon_at(0.0, 1));
    assert_eq!(picks(&choices, RECOVERY), [pick(30, "low", None)]);
    assert_eq!(picks(&choices, RECOVERY_MOVE), [pick(30, "drift", None)]);
}

// ---- Tables and habits ----

fn ch(situation: &str, port: u8, frame: Frame, option: &str, punished: bool) -> Choice {
    Choice {
        situation: situation.to_string(),
        port,
        frame,
        option: option.to_string(),
        punished_by: punished.then_some(1 - port),
        punished_at: punished.then_some(frame + 10),
    }
}

#[test]
fn tables_count_options_share_and_entropy() {
    let choices = [
        ch(LEDGE, 0, 100, "roll", false),
        ch(TECH, 1, 150, "tech away", true),
        ch(LEDGE, 0, 200, "drop", true),
        ch(LEDGE, 0, 300, "roll", true),
        ch(LEDGE, 0, 400, "roll", false),
        ch(GETUP, 0, 450, "get up", false),
    ];
    let t = tables(&choices);
    let keys: Vec<_> = t
        .iter()
        .map(|t| (t.player, t.situation.as_str(), t.total))
        .collect();
    assert_eq!(keys, [(0, LEDGE, 4), (0, GETUP, 1), (1, TECH, 1)]);
    let ledge = &t[0];
    let opts: Vec<_> = ledge
        .options
        .iter()
        .map(|o| (o.option.as_str(), o.count, o.punished))
        .collect();
    assert_eq!(opts, [("roll", 3, 1), ("drop", 1, 1)]);
    assert!((ledge.top_share - 0.75).abs() < 1e-9);
    // −(¾·log₂¾ + ¼·log₂¼)
    assert!((ledge.entropy - 0.811_278).abs() < 1e-5, "{}", ledge.entropy);
    assert_eq!((t[1].top_share, t[1].entropy), (1.0, 0.0));

    // Two options half and half: 1 bit; ties sorted by name.
    let even = tables(&[
        ch(TECH, 0, 1, "tech in place", false),
        ch(TECH, 0, 2, "missed", false),
    ]);
    assert_eq!(even[0].entropy, 1.0);
    assert_eq!(even[0].options[0].option, "missed");
    assert!(tables(&[]).is_empty());
}

#[test]
fn tables_by_any_key_across_games() {
    // The same player is port 0 in one game and port 1 in the other (9.8).
    let game1 = [ch(LEDGE, 0, 10, "roll", false), ch(LEDGE, 1, 20, "drop", false)];
    let game2 = [ch(LEDGE, 1, 10, "roll", true), ch(LEDGE, 0, 20, "jump", false)];
    let code = |game: usize, port: u8| {
        if (game == 1) == (port == 0) {
            "ABC#1"
        } else {
            "XYZ#2"
        }
    };
    let items = game1
        .iter()
        .map(|c| (code(1, c.port), c))
        .chain(game2.iter().map(|c| (code(2, c.port), c)));
    let t = tables_by(items);
    let rows: Vec<_> = t
        .iter()
        .map(|t| {
            (
                t.player,
                t.total,
                t.options[0].option.as_str(),
                t.options[0].count,
                t.options[0].punished,
            )
        })
        .collect();
    assert_eq!(rows, [("ABC#1", 2, "roll", 2, 1), ("XYZ#2", 2, "drop", 1, 0)]);
}

#[test]
fn punished_habits_need_a_streak_or_a_share() {
    let g = game(&[stand(0.0)], &[stand(10.0)]);
    let t = EventThresholds::default();
    let cx = Ctx::new(&g, &t);
    let fox = |n: Frame, option: &str, punished: bool| ch(TECH, 0, n * 100, option, punished);
    let mut choices = vec![
        fox(1, "tech away", true),      // first time: no habit yet
        fox(2, "tech away", true),      // twice in a row: not yet
        fox(3, "tech in place", false), //
        fox(4, "tech away", false),     //
        fox(5, "tech away", true),      // 2 in a row, but 4 of 5 (80 %): a habit
        fox(6, "missed", false),
        fox(7, "missed", false),
        fox(8, "missed", true),        // 3 in a row: a habit (and 3 of 8 isn't)
        fox(9, "tech in place", true), // 2 of 9: no
    ];
    // Falcon's choices are his own: his one roll isn't Fox's habit.
    choices.push(ch(TECH, 1, 450, "tech away", true));
    choices.sort_by_key(|c| c.frame);
    let ev = habit_events(&cx, &choices);
    let got: Vec<_> = ev
        .iter()
        .map(|e| {
            (
                e.frame_start,
                e.target_port,
                e.data["option"].as_str().unwrap_or(""),
                e.label.as_str(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (
                500,
                Some(0),
                "tech away",
                "Falcon punishes Fox's habit: tech — tech away (4 of 5)"
            ),
            (
                800,
                Some(0),
                "missed",
                "Falcon punishes Fox's habit: tech — missed (3 times in a row)"
            ),
        ]
    );
    assert_eq!(ev[0].data["share"], 0.8);
    assert!(
        ev.iter()
            .all(|e| e.kind == "punished-habit" && e.actor_port == Some(1))
    );
}

#[test]
fn puff_and_kirby_mid_air_jumps_arent_specials() {
    const PUFF: u8 = 0x0f;
    const KIRBY: u8 = 0x04;
    assert!(states::multi_jump(PUFF, 0x155) && states::multi_jump(KIRBY, 0x159));
    assert!(!states::multi_jump(PUFF, 0x15a) && !states::multi_jump(FOX, 0x155));
}

#[test]
fn every_situation_is_registered_once() {
    let mut ids: Vec<_> = SITUATIONS.iter().map(|s| s.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), SITUATIONS.len());
    for id in [
        LEDGE,
        TECH,
        GETUP,
        OUT_OF_SHIELD,
        SHIELD_PRESSURE,
        LANDING,
        RECOVERY,
        RECOVERY_MOVE,
    ] {
        assert_eq!(situation(id).map(|s| s.id), Some(id));
    }
    assert!(situation("nope").is_none());
    let ty = crate::events::event_type("punished-habit");
    assert!(ty.is_some_and(|t| !t.enabled_by_default));
}

#[test]
fn choices_serialize_camel_case() {
    let json = serde_json::to_value(ch(OUT_OF_SHIELD, 0, 12, "grab", true)).unwrap_or_default();
    assert_eq!(json["punishedBy"], 1);
    assert_eq!(json["punishedAt"], 22);
}

// ---- Fixtures ----

fn fixture(name: &str) -> Vec<Choice> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/fixtures")
        .join(name);
    let replay = svr_replay::read_frames(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    analyze_replay(&replay)
}

/// The one choice in `situation` by `port` at `frame`.
fn at<'a>(choices: &'a [Choice], situation: &str, port: u8, frame: Frame) -> &'a Choice {
    let found: Vec<_> = choices
        .iter()
        .filter(|c| c.situation == situation && c.port == port && c.frame == frame)
        .collect();
    assert_eq!(found.len(), 1, "{situation} P{} at {frame}: {found:#?}", port + 1);
    found[0]
}

fn table<'a, K: PartialEq>(t: &'a [Table<K>], player: K, situation: &str) -> Vec<(&'a str, u32, u32)> {
    t.iter()
        .find(|t| t.player == player && t.situation == situation)
        .map(|t| {
            t.options
                .iter()
                .map(|o| (o.option.as_str(), o.count, o.punished))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn fd_puff_falcon_hand_checked_choices() {
    // P1 Puff, P2 Falcon. Each checked against the frames (see test/fixtures/README.md).
    let c = fixture("ko-fd-puff-falcon-v3.20.slp");
    let opt = |s, p, f| at(&c, s, p, f).option.as_str();
    assert_eq!(opt(OUT_OF_SHIELD, 0, 871), "roll toward"); // rolls behind Falcon
    assert_eq!(opt(TECH, 0, 4506), "missed");
    assert_eq!(opt(GETUP, 0, 4532), "roll toward");
    assert_eq!(opt(LANDING, 1, 874), "grab"); // jump-cancelled grab out of a waiting landing
    let shield = at(&c, LANDING, 0, 2312);
    assert_eq!(
        (shield.option.as_str(), shield.punished_by, shield.punished_at),
        ("shield", Some(1), Some(2326))
    );
    assert_eq!(at(&c, LANDING, 0, 2590).punished_at, Some(2592));
    // Falcon is hit off at 4245 while aerialing at the edge and drifts back: the hit that sent him
    // off doesn't punish the recovery.
    let r = at(&c, RECOVERY, 1, 4275);
    assert_eq!((r.option.as_str(), r.punished_at), ("low", None));
    assert_eq!(opt(RECOVERY_MOVE, 1, 4275), "drift");
    // Puff tumbles off the ledge and her last move is her first mid-air jump (0x155), not a special.
    assert_eq!(opt(RECOVERY, 0, 1008), "ledge");
    assert_eq!(opt(RECOVERY_MOVE, 0, 1008), "double jump");

    // P1's landings: 19 near Falcon (counted on the frames), each option checked.
    let t = tables(&c);
    assert_eq!(
        table(&t, 0, LANDING),
        [
            ("shield", 4, 2),
            ("walk toward", 4, 0),
            ("crouch", 3, 0),
            ("jump", 3, 0),
            ("walk away", 2, 0),
            ("dash away", 1, 0),
            ("dash toward", 1, 0),
            ("grab", 1, 0),
        ]
    );
    let landing = t.iter().find(|t| t.player == 0 && t.situation == LANDING);
    assert_eq!(landing.map(|t| t.total), Some(19));
    assert_eq!(
        t.iter()
            .find(|t| t.player == 1 && t.situation == LANDING)
            .map(|t| t.total),
        Some(45)
    );
}

#[test]
fn dl_ditto_ledge_table_is_planking() {
    // P2 lets go of the ledge 45 times: 44 drops back to a regrab, 1 get-up (counted on the frames).
    let c = fixture("timeout-dl-puff-ditto-v3.19.1.slp");
    let t = tables(&c);
    assert_eq!(table(&t, 1, LEDGE), [("drop", 44, 0), ("get up", 1, 0)]);
    assert!(table(&t, 0, LEDGE).is_empty());
    let ledge = t.iter().find(|t| t.player == 1 && t.situation == LEDGE);
    assert!(ledge.is_some_and(|t| t.top_share > 0.97 && t.entropy < 0.2));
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
            let _ = tables(&analyze_replay(&replay));
        }
    }
}

#[test]
fn the_fall_after_an_air_dodge_isnt_a_special() {
    let mut fox = knocked_off();
    fox.add(20, air(states::AIR_DODGE, 95.0, 0.0, 0)) // 20
        .add(10, air(states::SPECIAL_FALL_FIRST, 91.0, -8.0, 0))
        .add(10, air(states::LEDGE_HANG, 90.0, -9.0, 2))
        .add(40, stand(80.0));
    let (_, choices) = run(&fox, &falcon_at(0.0, 1));
    assert_eq!(picks(&choices, RECOVERY_MOVE), [pick(20, "air dodge", None)]);
}

#[test]
fn being_hit_isnt_a_choice_after_landing() {
    let after = |standing: usize| {
        let mut fox = Track::default();
        fox.add(10, stand(0.0))
            .add(10, air(JUMP_F, 0.0, 10.0, 1))
            .add(4, on(LANDING_STATE, 0.0)) // 20
            .add(standing, stand(0.0)) // 24
            .add(20, air(TUMBLE, 0.0, 10.0, 1))
            .add(40, stand(0.0));
        fox.hit_at(24 + standing, 10.0, 1);
        let (_, choices) = run(&fox, &falcon_at(30.0, 1));
        picks(&choices, LANDING)
            .iter()
            .map(|p| format!("{p:?}"))
            .collect::<Vec<_>>()
    };
    assert!(after(0).is_empty(), "{:?}", after(0));
    assert_eq!(after(6), [format!("{:?}", pick(24, "wait", Some(30)))]);
}

#[test]
fn a_habit_punished_during_the_landing_doesnt_end_before_it_starts() {
    let mut fox = Track::default();
    fox.add(10, stand(0.0));
    let mut hits = Vec::new();
    for _ in 0..3 {
        fox.add(10, air(JUMP_F, 0.0, 10.0, 1));
        hits.push(fox.len() + 1);
        fox.add(4, on(LANDING_STATE, 0.0))
            .add(10, on(DASH, 0.0))
            .add(40, stand(0.0));
    }
    // Hit on the landing's second frame without being moved by it.
    for (k, i) in hits.iter().enumerate() {
        fox.hit_at(*i, 5.0 * (k + 1) as f32, 1);
    }
    let (events, _) = run(&fox, &falcon_at(30.0, 1));
    let habits: Vec<_> = events.iter().filter(|e| e.kind == "punished-habit").collect();
    assert!(!habits.is_empty());
    assert!(
        habits
            .iter()
            .all(|e| e.frame_end.is_some_and(|x| x > e.frame_start)),
        "{habits:#?}"
    );
}
