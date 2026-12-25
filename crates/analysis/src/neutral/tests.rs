//! Tests: hand-built games for every opening class, the situations, the win rates and the
//! corners; every opening of two fixtures classified by hand (`test/fixtures/README.md`).

use super::situation::{position, reset};
use super::*;
use crate::events::NewEvent;
use crate::stats::{Combo, Conversion, GameFrame, MoveLanded, OpeningType, Player, PlayerFrame, Post, Pre};
use std::path::Path;
use svr_core::consts::FIRST_FRAME;

// ---- Building games ----

const FOX: u8 = 0x01; // internal ids
const FALCON: u8 = 0x02;
const PUFF: u8 = 0x0f;

const WAIT: u16 = 0x0e;
const DASH: u16 = 0x14;
const KNEE_BEND: u16 = 0x18;
const JUMP_F: u16 = 0x19;
const DASH_ATTACK: u16 = 0x32;
const FTILT: u16 = 0x33;
const FSMASH: u16 = 0x3a;
const USMASH: u16 = 0x3f;
const NAIR: u16 = 0x41;
const NAIR_LANDING: u16 = 0x46;
const FAIR_LANDING: u16 = 0x47;
const TUMBLE: u16 = 0x57;
const GUARD: u16 = 0xb3;
const GRAB: u16 = 0xd4;

const FTILT_MOVE: u8 = 7;
const USMASH_MOVE: u8 = 11;
const NAIR_MOVE: u8 = 13;
const NEUTRAL_B: u8 = 18;
const FTHROW: u8 = 53;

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

fn air(state: u16, x: f32, y: f32) -> Post {
    Post {
        state,
        y,
        airborne: Some(true),
        jumps_left: Some(1),
        ..stand(x)
    }
}

/// A player's frames.
#[derive(Default)]
struct Track(Vec<Post>);

impl Track {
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
}

/// A 1v1 on Final Destination (ledges at ±85.57): port 0 and port 1 with these characters. The
/// shorter track keeps its last frame.
fn game_of(a: &Track, b: &Track, chars: [u8; 2]) -> Game {
    let n = a.0.len().max(b.0.len());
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
                        post: get(&a.0, i, chars[0]),
                    }),
                    Some(PlayerFrame {
                        pre: Pre::default(),
                        post: get(&b.0, i, chars[1]),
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

/// Fox (port 0) vs Falcon (port 1).
fn game(a: &Track, b: &Track) -> Game {
    game_of(a, b, [FOX, FALCON])
}

/// Frame number of index `i` in a hand-built game.
fn f(i: usize) -> Frame {
    FIRST_FRAME + i as Frame
}

/// A one-hit conversion by `a` on `d` starting at index `i`.
fn conv(a: u8, d: u8, i: usize, move_id: u8, opening: OpeningType) -> Conversion {
    Conversion {
        combo: Combo {
            player_index: d,
            start_frame: f(i),
            end_frame: Some(f(i + 20)),
            start_percent: 0.0,
            current_percent: 10.0,
            end_percent: Some(10.0),
            moves: vec![MoveLanded {
                player_index: a,
                frame: f(i),
                move_id,
                hit_count: 1,
                damage: 10.0,
            }],
            did_kill: false,
            last_hit_by: a,
        },
        opening_type: opening,
    }
}

fn stats(conversions: Vec<Conversion>) -> Stats {
    Stats {
        game_complete: true,
        last_frame: 0,
        playable_frame_count: 0,
        stocks: Vec::new(),
        conversions,
        combos: Vec::new(),
        action_counts: Vec::new(),
        overall: Vec::new(),
    }
}

/// The class and detail of the one opening of a game where port 0 hits port 1 at index 30.
fn class_of(g: &Game, move_id: u8) -> (String, Option<String>) {
    let n = analyze(
        g,
        &stats(vec![conv(0, 1, 30, move_id, OpeningType::NeutralWin)]),
        &[],
    );
    assert_eq!(n.openings.len(), 1, "{:#?}", n.openings);
    let o = &n.openings[0];
    (o.class.clone(), o.detail.clone())
}

fn is(class: &str, detail: Option<&str>) -> (String, Option<String>) {
    (class.to_string(), detail.map(str::to_string))
}

/// Falcon hit at 30: standing at `x` until then, in tumble after.
fn hit_at_30(x: f32) -> Track {
    let mut t = Track::default();
    t.add(30, stand(x))
        .add(20, air(TUMBLE, x + 10.0, 10.0))
        .add(20, stand(x));
    t
}

// ---- Opening classes ----

#[test]
fn approaches_dash_in_and_aerial() {
    let mut fox = Track::default();
    fox.add(10, stand(-30.0))
        .slide(15, on(DASH, 0.0), -30.0, 0.0) // 10: dashes in
        .add(10, on(FTILT, 0.0)) // 25
        .add(30, stand(0.0));
    assert_eq!(
        class_of(&game(&fox, &hit_at_30(10.0)), FTILT_MOVE),
        is("approach", Some("dash-in"))
    );

    let mut fox = Track::default();
    fox.add(10, stand(-30.0))
        .slide(15, air(JUMP_F, 0.0, 10.0), -30.0, -5.0) // 10: jumps in …
        .slide(6, air(NAIR, 0.0, 10.0), -5.0, 0.0) // 25: … with a nair
        .add(4, on(NAIR_LANDING, 0.0))
        .add(30, stand(0.0));
    assert_eq!(
        class_of(&game(&fox, &hit_at_30(10.0)), NAIR_MOVE),
        is("approach", Some("aerial"))
    );
}

#[test]
fn ran_into_a_move_and_other() {
    // Fox's ftilt is out first; Falcon dashes into it.
    let mut fox = Track::default();
    fox.add(25, stand(0.0))
        .add(10, on(FTILT, 0.0))
        .add(30, stand(0.0));
    let mut falcon = Track::default();
    falcon
        .add(10, stand(40.0))
        .slide(
            20,
            Post {
                direction: -1.0,
                ..on(DASH, 0.0)
            },
            40.0,
            10.0,
        )
        .add(20, air(TUMBLE, 20.0, 10.0));
    assert_eq!(class_of(&game(&fox, &falcon), FTILT_MOVE), is("ran-into", None));

    // Falcon dash attacks into it, after Fox's ftilt started: not a whiff punish either.
    let mut falcon = Track::default();
    falcon
        .add(10, stand(40.0))
        .slide(
            17,
            Post {
                direction: -1.0,
                ..on(DASH, 0.0)
            },
            40.0,
            20.0,
        )
        .slide(3, on(DASH_ATTACK, 0.0), 20.0, 12.0) // 27
        .add(20, air(TUMBLE, 20.0, 10.0));
    assert_eq!(class_of(&game(&fox, &falcon), FTILT_MOVE), is("ran-into", None));

    // Neither moves: a poke.
    assert_eq!(
        class_of(&game(&fox, &hit_at_30(10.0)), FTILT_MOVE),
        is("other", None)
    );
}

#[test]
fn whiff_punishes() {
    // Falcon's fsmash (from 5) misses; Fox dashes in and ftilts him in its lag.
    let mut falcon = Track::default();
    falcon
        .add(5, stand(20.0))
        .add(25, on(FSMASH, 20.0))
        .add(20, air(TUMBLE, 30.0, 10.0));
    let mut fox = Track::default();
    fox.add(20, stand(-10.0))
        .slide(6, on(DASH, 0.0), -10.0, 10.0)
        .add(10, on(FTILT, 10.0)) // 26
        .add(20, stand(10.0));
    assert_eq!(
        class_of(&game(&fox, &falcon), FTILT_MOVE),
        is("whiff-punish", Some("attack"))
    );

    // Falcon's fair landing lag ends at 27; Fox's grab started at 26 connects at 30 anyway.
    let mut falcon = Track::default();
    falcon
        .add(10, stand(10.0))
        .add(17, on(FAIR_LANDING, 10.0)) // 10
        .add(3, stand(10.0)) // 27
        .add(20, air(TUMBLE, 10.0, 10.0));
    let mut fox = Track::default();
    fox.add(26, stand(0.0)).add(20, on(GRAB, 0.0)).add(20, stand(0.0));
    assert_eq!(
        class_of(&game(&fox, &falcon), FTHROW),
        is("whiff-punish", Some("aerial landing"))
    );
}

#[test]
fn a_special_state_is_a_commitment_but_puffs_jumps_arent() {
    let hovering = |state: u16| {
        let mut t = Track::default();
        t.add(30, air(state, 10.0, 15.0)).add(20, air(TUMBLE, 20.0, 10.0));
        t
    };
    let mut fox = Track::default();
    fox.add(10, stand(-30.0))
        .slide(15, air(JUMP_F, 0.0, 10.0), -30.0, -5.0)
        .slide(6, air(NAIR, 0.0, 12.0), -5.0, 5.0) // 25
        .add(30, stand(5.0));
    // Puff's first mid-air jump (0x155): Fox's nair is an approach.
    let g = game_of(&fox, &hovering(0x155), [FOX, PUFF]);
    assert_eq!(class_of(&g, NAIR_MOVE), is("approach", Some("aerial")));
    // Peach's float.
    let g = game_of(&fox, &hovering(0x155), [FOX, 0x09]);
    assert_eq!(class_of(&g, NAIR_MOVE), is("approach", Some("aerial")));
    // The same state for Falcon is a special move (his up-B): a whiff punish.
    let g = game_of(&fox, &hovering(0x155), [FOX, FALCON]);
    assert_eq!(class_of(&g, NAIR_MOVE), is("whiff-punish", Some("special")));
}

#[test]
fn out_of_shield_grab_and_attack() {
    // Falcon's ftilt hits Fox's shield (Falcon is still in it: out of shield beats whiff punish).
    let mut falcon = Track::default();
    falcon
        .add(10, stand(10.0))
        .add(20, on(FTILT, 10.0))
        .add(20, air(TUMBLE, 20.0, 10.0));
    let mut fox = Track::default();
    fox.add(20, on(GUARD, 0.0))
        .add(3, on(KNEE_BEND, 0.0)) // 20: jump-cancelled grab
        .add(20, on(GRAB, 0.0))
        .add(20, stand(0.0));
    assert_eq!(
        class_of(&game(&fox, &falcon), FTHROW),
        is("out-of-shield", Some("grab"))
    );

    let mut fox = Track::default();
    fox.add(20, on(GUARD, 0.0))
        .add(3, on(KNEE_BEND, 0.0))
        .add(20, on(USMASH, 0.0))
        .add(20, stand(0.0));
    assert_eq!(
        class_of(&game(&fox, &falcon), USMASH_MOVE),
        is("out-of-shield", Some("attack"))
    );

    // Shielding 16 frames before the hit is too long ago.
    let mut fox = Track::default();
    fox.add(14, on(GUARD, 0.0))
        .add(16, stand(0.0))
        .add(10, on(FTILT, 0.0));
    assert_ne!(class_of(&game(&fox, &falcon), FTILT_MOVE).0, "out-of-shield");
}

#[test]
fn projectiles_from_far_or_out_on_their_own() {
    let blaster = 0x157; // a Fox special state
    let mut fox = Track::default();
    fox.add(25, stand(-50.0))
        .add(20, on(blaster, -50.0))
        .add(10, stand(-50.0));
    assert_eq!(
        class_of(&game(&fox, &hit_at_30(10.0)), NEUTRAL_B),
        is("projectile", None)
    );

    // Close, but Fox is already dashing away when the laser hits.
    let mut fox = Track::default();
    fox.add(20, on(blaster, -10.0)).add(20, on(DASH, -10.0));
    assert_eq!(
        class_of(&game(&fox, &hit_at_30(5.0)), NEUTRAL_B),
        is("projectile", None)
    );

    // Close and still in the special: not a projectile (a side-B, a shine).
    let mut fox = Track::default();
    fox.add(10, stand(0.0)).add(30, on(blaster, 0.0));
    assert_ne!(class_of(&game(&fox, &hit_at_30(5.0)), NEUTRAL_B).0, "projectile");
}

#[test]
fn trades_are_one_opening_and_counter_hits_none() {
    let mut fox = Track::default();
    fox.add(25, stand(0.0))
        .add(10, on(FTILT, 0.0))
        .add(20, air(TUMBLE, -10.0, 10.0));
    let mut falcon = Track::default();
    falcon
        .add(25, stand(10.0))
        .add(10, on(FTILT, 10.0))
        .add(20, air(TUMBLE, 20.0, 10.0));
    let g = game(&fox, &falcon);
    let s = stats(vec![
        conv(1, 0, 30, FTILT_MOVE, OpeningType::Trade),
        conv(0, 1, 30, FTILT_MOVE, OpeningType::Trade),
        conv(0, 1, 60, FTILT_MOVE, OpeningType::CounterAttack),
    ]);
    let n = analyze(&g, &s, &[]);
    assert_eq!(n.openings.len(), 1);
    let o = &n.openings[0];
    assert_eq!(
        (o.attacker, o.defender, o.trade, o.class.as_str()),
        (0, 1, true, "trade")
    );
    assert_eq!(o.winner(), None);
    assert_eq!(
        (o.first_move.as_str(), o.hits, o.damage),
        ("Forward Tilt", 1, 10.0)
    );
}

// ---- Situations ----

#[test]
fn positions_on_the_stage() {
    let mut fox = Track::default();
    fox.add(1, stand(0.0)) // 0
        .add(1, stand(-40.0)) // 1
        .add(1, stand(70.0)) // 2
        .add(1, on(WAIT, 30.0)) // 3: a platform
        .add(1, air(JUMP_F, 70.0, 40.0)) // 4: in the air above the ledge zone
        .add(1, air(JUMP_F, 100.0, 0.0)) // 5
        .add(1, air(JUMP_F, 0.0, -30.0)); // 6: under the stage
    fox.0[3].y = 27.0;
    let g = game(&fox, &hit_at_30(0.0));
    let t = EventThresholds::default();
    let cx = Ctx::new(&g, &t);
    let got: Vec<_> = (0..7).map(|i| position(&cx, 0, i)).collect();
    assert_eq!(
        got,
        [
            "centre", "middle", "ledge", "platform", "ledge", "offstage", "offstage"
        ]
    );
    let mut other = g.clone();
    other.stage = 84;
    assert_eq!(position(&Ctx::new(&other, &t), 0, 0), "unknown");
}

fn event(kind: &'static str, start: usize, end: Option<usize>) -> GameEvent {
    NewEvent {
        kind,
        start: f(start),
        end: end.map(f),
        actor: Some(0),
        target: None,
        label: String::new(),
        data: serde_json::Value::Null,
    }
    .into()
}

#[test]
fn resets_are_what_happened_since_the_last_conversion() {
    let mut killed = conv(0, 1, 280, FTILT_MOVE, OpeningType::NeutralWin);
    killed.combo.did_kill = true; // ends at 300
    let s = stats(vec![conv(0, 1, 80, FTILT_MOVE, OpeningType::NeutralWin), killed]); // first ends at 100
    let ev = [
        event("ledge-option", 150, None),
        event("recovery", 160, Some(200)),
        event("tech-chase", 350, Some(380)),
        event("punish", 352, Some(370)),
    ];
    let got: Vec<_> = [50, 120, 180, 250, 320, 400]
        .map(|i| reset(&s, &ev, f(i)))
        .to_vec();
    assert_eq!(
        got,
        [
            "game start",
            "punish ended",
            "ledge",
            "recovery",
            "respawn",
            "tech"
        ]
    );
}

#[test]
fn openings_carry_both_sides_situation() {
    let mut fox = Track::default();
    fox.add(10, stand(40.0))
        .slide(15, air(JUMP_F, 0.0, 10.0), 40.0, 55.0)
        .add(10, air(NAIR, 60.0, 10.0))
        .add(30, stand(60.0));
    let falcon = hit_at_30(70.0);
    let g = game(&fox, &falcon);
    let n = analyze(
        &g,
        &stats(vec![conv(0, 1, 30, NAIR_MOVE, OpeningType::NeutralWin)]),
        &[],
    );
    let o = &n.openings[0];
    let side = |s: &Side| (s.position.clone(), s.airborne);
    assert_eq!(side(&o.attacker_side), ("ledge".to_string(), true));
    assert_eq!(side(&o.defender_side), ("ledge".to_string(), false));
    assert_eq!(o.side(1), Some(&o.defender_side));
    assert_eq!(o.side(2), None);
    assert_eq!((o.reset.as_str(), o.winner()), ("game start", Some(0)));
}

// ---- Win rates ----

fn opening(attacker: u8, class: &str, positions: [&str; 2], air: [bool; 2], trade: bool) -> Opening {
    Opening {
        frame: 0,
        attacker,
        defender: 1 - attacker,
        trade,
        class: class.to_string(),
        detail: None,
        first_move: "Forward Tilt".to_string(),
        hits: 1,
        damage: 10.0,
        kill: false,
        attacker_side: Side {
            position: positions[0].to_string(),
            airborne: air[0],
        },
        defender_side: Side {
            position: positions[1].to_string(),
            airborne: air[1],
        },
        reset: "punish ended".to_string(),
    }
}

#[test]
fn win_rates_by_situation() {
    let openings = [
        opening(0, "approach", ["centre", "ledge"], [true, false], false),
        opening(0, "whiff-punish", ["centre", "middle"], [false, false], false),
        opening(1, "approach", ["ledge", "centre"], [false, false], false),
        opening(0, "trade", ["middle", "middle"], [false, false], true),
    ];
    let rows = win_rates(&openings);
    let get = |player: u8, dimension: &str, value: &str| {
        rows.iter()
            .find(|r| r.player == player && r.dimension == dimension && r.value == value)
            .map(|r| (r.wins, r.losses, r.trades))
    };
    assert_eq!(get(0, "all", "all"), Some((2, 1, 1)));
    assert_eq!(get(1, "all", "all"), Some((1, 2, 1)));
    assert_eq!(get(0, "position", "centre"), Some((2, 1, 0))); // won twice there, lost once
    assert_eq!(get(1, "opponent position", "centre"), Some((1, 2, 0)));
    assert_eq!(get(0, "class", "approach"), Some((1, 1, 0)));
    assert_eq!(get(0, "air", "in the air"), Some((1, 0, 0)));
    assert_eq!(get(1, "air", "opponent in the air"), Some((0, 1, 0)));
    assert_eq!(get(0, "air", "both grounded"), Some((1, 1, 1)));
    assert_eq!(get(0, "reset", "punish ended"), Some((2, 1, 1)));
    let all = rows.iter().find(|r| r.player == 0 && r.dimension == "all");
    assert!(all.is_some_and(|r| (r.rate - 2.0 / 3.0).abs() < 1e-9));
    // Sorted by player, then dimension order.
    let dims: Vec<_> = rows
        .iter()
        .filter(|r| r.player == 0)
        .map(|r| r.dimension.as_str())
        .collect();
    assert_eq!(dims.first(), Some(&"all"));
    assert_eq!(dims.last(), Some(&"reset"));
    assert!(rows.iter().position(|r| r.player == 1) > rows.iter().rposition(|r| r.player == 0));

    // Across games by connect code.
    let by = win_rates_by(openings.iter().map(|o| {
        (
            o,
            ["A#1", "B#2"][usize::from(o.attacker)],
            ["A#1", "B#2"][usize::from(o.defender)],
        )
    }));
    assert!(
        by.iter()
            .any(|r| r.player == "A#1" && r.dimension == "all" && (r.wins, r.losses) == (2, 1))
    );
    assert!(win_rates(&[]).is_empty());
}

// ---- Stage control ----

#[test]
fn corners_and_how_they_end() {
    let mut fox = Track::default();
    let mut falcon = Track::default();
    fox.add(10, stand(-20.0)); // 0: level
    falcon.add(10, stand(20.0));
    fox.add(30, stand(70.0)); // 10: cornered by Falcon at 40 …
    falcon.add(30, stand(40.0));
    fox.add(5, air(JUMP_F, 35.0, 20.0)); // 40: … jumps over him
    falcon.add(5, stand(40.0));
    fox.add(20, stand(65.0)); // 45: cornered …
    falcon.add(20, stand(50.0));
    fox.add(10, air(TUMBLE, 70.0, 10.0)); // 65: … and hit
    falcon.add(10, stand(50.0));
    fox.add(5, stand(0.0)); // 75
    falcon.add(5, stand(50.0));
    fox.add(10, stand(-70.0)); // 80: cornered 10 frames only
    falcon.add(10, stand(-40.0));
    fox.add(20, stand(-70.0)); // 90: Falcon on the other side
    falcon.add(20, stand(30.0));
    fox.add(20, stand(-70.0)); // 110: cornered …
    falcon.add(20, stand(-60.0));
    fox.add(10, stand(-70.0)); // 130: … until Falcon goes off the stage
    falcon.add(10, air(JUMP_F, -100.0, 0.0));
    let g = game(&fox, &falcon);
    let n = analyze(&g, &stats(Vec::new()), &[]);
    let corners: Vec<_> = n
        .corners
        .iter()
        .map(|c| (c.port, c.frame, c.frame_end, c.exit.as_str(), c.how.as_deref()))
        .collect();
    assert_eq!(
        corners,
        [
            (0, f(10), f(40), "escaped", Some("jumped over")),
            (0, f(45), f(65), "hit", None),
            (0, f(110), f(130), "escaped", Some("opponent backed off")),
        ]
    );
    let c = &n.control;
    assert_eq!(c.len(), 2);
    assert_eq!(
        (
            c[0].port,
            c[0].neutral_frames,
            c[0].centre_frames,
            c[0].cornered_frames,
            c[0].corners,
            c[0].escapes
        ),
        (0, 120, 10, 80, 3, 2)
    );
    assert_eq!(
        (c[1].centre_frames, c[1].cornered_frames, c[1].corners),
        (100, 0, 0)
    );
}

#[test]
fn walking_out_and_running_past() {
    let mut fox = Track::default();
    let mut falcon = Track::default();
    fox.add(20, stand(70.0))
        .slide(10, on(DASH, 0.0), 70.0, 50.0)
        .add(10, stand(50.0)); // walks out at 50
    falcon.add(40, stand(30.0));
    fox.add(20, stand(-75.0))
        .slide(10, on(DASH, 0.0), -75.0, -30.0)
        .add(10, stand(-30.0)); // runs past Falcon
    falcon.add(40, stand(-60.0)); // still in the ledge zone
    let n = analyze(&game(&fox, &falcon), &stats(Vec::new()), &[]);
    let hows: Vec<_> = n.corners.iter().map(|c| (c.port, c.how.as_deref())).collect();
    // … and then Falcon is the cornered one until the end.
    assert_eq!(hows, [(0, Some("walked out")), (0, Some("ran past")), (1, None)]);
    assert_eq!(n.corners.last().map(|c| c.exit.as_str()), Some("game end"));
}

#[test]
fn no_stage_control_off_legal_stages_or_in_doubles() {
    let mut g = game(&hit_at_30(0.0), &hit_at_30(50.0));
    g.stage = 84;
    let n = analyze(&g, &stats(Vec::new()), &[]);
    assert!(n.control.is_empty() && n.corners.is_empty());
}

#[test]
fn every_class_is_registered_once() {
    let mut ids: Vec<_> = CLASSES.iter().map(|c| c.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), CLASSES.len());
    assert!(class("whiff-punish").is_some() && class("nope").is_none());
}

// ---- Fixtures ----

fn fixture(name: &str) -> Neutral {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/fixtures")
        .join(name);
    let replay = svr_replay::read_frames(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    analyze_replay(&replay)
}

/// (frame, attacker port, class, detail) of every opening.
fn classes(n: &Neutral) -> Vec<(Frame, u8, &str, Option<&str>)> {
    n.openings
        .iter()
        .map(|o| (o.frame, o.attacker, o.class.as_str(), o.detail.as_deref()))
        .collect()
}

#[test]
fn fd_puff_falcon_every_opening_classified_by_hand() {
    // P1 Puff, P2 Falcon; each checked frame by frame (see test/fixtures/README.md).
    let n = fixture("ko-fd-puff-falcon-v3.20.slp");
    assert_eq!(
        classes(&n),
        [
            (131, 1, "approach", Some("aerial")),
            (675, 0, "whiff-punish", Some("aerial landing")), // grab from Falcon's bair lag
            (961, 1, "approach", Some("aerial")),
            (1403, 1, "whiff-punish", Some("grab")), // Puff's missed shield grab
            (1694, 1, "whiff-punish", Some("special")), // Rest
            (2001, 1, "whiff-punish", Some("special")), // Falcon Punch on Rest
            (2211, 0, "approach", Some("aerial")),
            (2273, 0, "approach", Some("aerial")),
            (2854, 1, "approach", Some("aerial")),
            (3589, 1, "approach", Some("aerial")),
            (3851, 1, "whiff-punish", Some("aerial landing")), // dair from Puff's fair lag
            (4465, 1, "whiff-punish", Some("roll")),
            (4780, 1, "whiff-punish", Some("special")), // Falcon Punch on Rest
            (5141, 0, "approach", Some("aerial")),
            (5470, 1, "approach", Some("aerial")),
        ]
    );
    let rest = n.openings.iter().find(|o| o.frame == 4780);
    assert!(rest.is_some_and(|o| o.kill && o.first_move == "Neutral B"));
    let resets: Vec<_> = n.openings.iter().map(|o| o.reset.as_str()).take(2).collect();
    assert_eq!(resets, ["game start", "punish ended"]);
    let rates = win_rates(&n.openings);
    let all = rates.iter().find(|r| r.player == 1 && r.dimension == "all");
    assert!(all.is_some_and(|r| (r.wins, r.losses) == (11, 4)));
}

#[test]
fn dl_ditto_every_opening_classified_by_hand() {
    let n = fixture("timeout-dl-puff-ditto-v3.19.1.slp");
    assert_eq!(
        classes(&n),
        [
            (21019, 1, "approach", Some("aerial")),
            (23808, 0, "approach", Some("aerial")), // Pound through P2's mid-air jump
            (24250, 0, "approach", Some("aerial")),
            (25865, 1, "whiff-punish", Some("special")), // nair on Sing
            (26043, 1, "approach", Some("aerial")),
            (28159, 1, "approach", Some("aerial")),
        ]
    );
    // P2 planks: cornered far more often than P1.
    let c = &n.control;
    assert!(c[1].corners > 10 * c[0].corners.max(1), "{c:#?}");
    assert!(c[0].centre_frames > c[1].centre_frames);
}

#[test]
fn ps_roy_up_b_beside_or_after_a_run() {
    // Puff stands still all game; Roy up-Bs right beside her twice, after running in twice.
    let n = fixture("ko-ps-roy-puff-v3.19.1.slp");
    assert_eq!(
        classes(&n),
        [
            (89, 0, "other", None),
            (776, 0, "other", None),
            (1438, 0, "approach", Some("dash-in")),
            (2295, 0, "approach", Some("dash-in")),
        ]
    );
    let resets: Vec<_> = n.openings.iter().map(|o| o.reset.as_str()).collect();
    assert_eq!(resets, ["game start", "respawn", "ledge", "respawn"]);
    assert_eq!(n.openings[0].attacker_side.position, "platform");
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
            let n = analyze_replay(&replay);
            let _ = win_rates(&n.openings);
            if name.starts_with("doubles") {
                assert!(n.control.is_empty() && n.openings.is_empty());
            }
        }
    }
}
