use super::*;
use serde_json::Value;
use std::path::PathBuf;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures")
}

fn stats_of(name: &str) -> Stats {
    // A complete replay: the stats as the app computes them.
    let replay = svr_replay::read_frames(&fixtures().join(format!("{name}.slp"))).unwrap();
    compute(&Game::from_replay(&replay))
}

fn expected(name: &str) -> Value {
    let p = fixtures().join(format!("expected/stats/{name}.json"));
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

/// Every difference between two JSON values, as `path: ours vs slippi-js`. Numbers match within
/// float rounding (both sides compute in f64 from the replay's f32 values).
fn diff(path: &str, ours: &Value, theirs: &Value, out: &mut Vec<String>) {
    match (ours, theirs) {
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            if (a - b).abs() > 1e-9 * a.abs().max(1.0) {
                out.push(format!("{path}: {a} vs {b}"));
            }
        }
        (Value::Object(a), Value::Object(b)) => {
            // `_…` keys are notes from the reference script, not stats.
            let keys = a.keys().chain(b.keys().filter(|k| !a.contains_key(*k)));
            for k in keys.filter(|k| !k.starts_with('_')) {
                let null = Value::Null;
                diff(
                    &format!("{path}.{k}"),
                    a.get(k).unwrap_or(&null),
                    b.get(k).unwrap_or(&null),
                    out,
                );
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                out.push(format!("{path}: {} entries vs {}", a.len(), b.len()));
            }
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                diff(&format!("{path}[{i}]"), x, y, out);
            }
        }
        _ if ours == theirs => {}
        _ => out.push(format!("{path}: {ours} vs {theirs}")),
    }
}

/// Differences between our stats and slippi-js's.
///
/// Without a Game End event slippi-js only computes stats on frames it considers final, which
/// stops ~8 frames before the end of a damaged replay; we use every complete frame (a deliberate
/// difference, see plan.md 5.0 notes). To still compare every stat on those replays, the game is
/// cut where slippi-js stopped, and given slippi-js's `lastFrame` (which on a corrupt replay
/// counts a half-written frame the replay reader drops).
fn differences(name: &str) -> Vec<String> {
    let theirs = expected(name);
    let replay = svr_replay::read_frames(&fixtures().join(format!("{name}.slp"))).unwrap();
    let mut game = Game::from_replay(&replay);
    if !game.complete {
        let processed = theirs["_lastProcessedFrame"].as_i64().unwrap();
        game.frames.retain(|f| i64::from(f.frame) <= processed);
        assert_eq!(
            game.frames.last().map(|f| i64::from(f.frame)),
            Some(processed),
            "{name}: we have fewer complete frames than slippi-js processed"
        );
        game.latest_frame = Frame::try_from(theirs["lastFrame"].as_i64().unwrap()).unwrap();
    }
    let ours = serde_json::to_value(compute(&game)).unwrap();
    let mut out = Vec::new();
    diff(name, &ours, &theirs, &mut out);
    out
}

/// Every fixture slippi-js reads frame numbers from correctly (not `broken-peppi-panic`, where it
/// reads garbage frame numbers; see `damaged_replays_use_every_complete_frame`).
const FIXTURES: [&str; 8] = [
    "ko-fd-puff-falcon-v3.20",
    "ko-ps-roy-puff-v3.19.1",
    "lras-fod-fox-puff-v3.19.0",
    "timeout-dl-puff-ditto-v3.19.1",
    "doubles-lras-v3.19.1",
    "broken-truncated",
    "broken-corrupt-unknown-event",
    "broken-end-method-9",
];

#[test]
fn every_stat_matches_slippi_js() {
    let mut all = Vec::new();
    for name in FIXTURES {
        all.extend(differences(name));
    }
    assert!(all.is_empty(), "{} differences:\n{}", all.len(), all.join("\n"));
}

#[test]
fn damaged_replays_use_every_complete_frame() {
    for name in [
        "broken-truncated",
        "broken-corrupt-unknown-event",
        "broken-peppi-panic",
    ] {
        let replay = svr_replay::read_frames(&fixtures().join(format!("{name}.slp"))).unwrap();
        let game = Game::from_replay(&replay);
        let last = replay.last_frame().unwrap();
        assert!(!game.complete, "{name}");
        assert_eq!(game.frames.last().map(|f| f.frame), Some(last), "{name}");
        let s = compute(&game);
        assert_eq!(s.last_frame, last, "{name}");
        assert_eq!(s.playable_frame_count, last + 39, "{name}");
        // At least what slippi-js counted on its shorter range.
        let theirs = expected(name);
        for (o, t) in s.overall.iter().zip(theirs["overall"].as_array().unwrap()) {
            assert!(
                i64::from(o.input_counts.total) >= t["inputCounts"]["total"].as_i64().unwrap(),
                "{name}"
            );
        }
    }
}

#[test]
fn stats_round_trip_through_json() {
    let s = stats_of("ko-fd-puff-falcon-v3.20");
    let back: Stats = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    assert_eq!(back, s);
}

// ---- Hand-built games, for what the fixtures don't show ----

use super::state::*;

/// A 1v1 game (P1 vs P2) from per-frame posts, starting at the first frame.
fn game(frames: &[(Post, Post)]) -> Game {
    Game {
        players: vec![Player { index: 0, team: None }, Player { index: 1, team: None }],
        is_teams: false,
        stage: 32,
        frames: frames
            .iter()
            .enumerate()
            .map(|(i, &(a, b))| GameFrame {
                frame: svr_core::consts::FIRST_FRAME + i as Frame,
                players: [
                    Some(PlayerFrame {
                        pre: Pre::default(),
                        post: a,
                    }),
                    Some(PlayerFrame {
                        pre: Pre::default(),
                        post: b,
                    }),
                    None,
                    None,
                ],
            })
            .collect(),
        latest_frame: svr_core::consts::FIRST_FRAME + frames.len() as Frame - 1,
        complete: true,
    }
}

fn post(state: u16) -> Post {
    Post {
        state,
        state_age: Some(0.0),
        stocks: 4,
        direction: 1.0,
        character: 0x01, // Fox
        ..Post::default()
    }
}

/// `n` frames of `state` for P1 (P2 standing), with the frame counter running.
fn run(state: u16, n: usize, y: f32) -> Vec<(Post, Post)> {
    (0..n)
        .map(|i| {
            let mut p = post(state);
            p.state_age = Some(i as f32);
            p.y = y;
            (p, post(ACTION_WAIT))
        })
        .collect()
}

fn p1_actions(frames: Vec<(Post, Post)>) -> ActionCounts {
    let s = compute(&game(&frames));
    s.action_counts[0]
}

#[test]
fn wavedash_waveland_and_air_dodge() {
    // Jump squat, one airborne frame, air dodge, special landing: a wavedash (its air dodge isn't counted).
    let wd = [
        run(ACTION_WAIT, 3, 0.0),
        run(ACTION_KNEE_BEND, 3, 0.0),
        run(JUMP_FORWARD, 1, 1.0),
        run(AIR_DODGE, 1, 0.0),
        run(LANDING_FALL_SPECIAL, 3, 0.0),
    ]
    .concat();
    let c = p1_actions(wd.clone());
    assert_eq!((c.wavedash_count, c.waveland_count, c.air_dodge_count), (1, 0, 0));

    // Falling onto a platform: no jump in the last 15 frames, so a waveland.
    let wl = [
        run(FALL, 20, 30.0),
        run(AIR_DODGE, 2, 20.0),
        run(LANDING_FALL_SPECIAL, 3, 20.0),
    ]
    .concat();
    let c = p1_actions(wl);
    assert_eq!((c.wavedash_count, c.waveland_count, c.air_dodge_count), (0, 1, 0));

    // Jumping up to a platform (5+ airborne frames, height changed) and wavelanding there.
    let up = [
        run(ACTION_WAIT, 3, 0.0),
        run(ACTION_KNEE_BEND, 3, 0.0),
        run(JUMP_FORWARD, 6, 10.0),
        run(AIR_DODGE, 1, 20.0),
        run(LANDING_FALL_SPECIAL, 3, 20.0),
    ]
    .concat();
    let c = p1_actions(up);
    assert_eq!((c.wavedash_count, c.waveland_count), (0, 1));

    // A plain air dodge stays an air dodge.
    let c = p1_actions([run(FALL, 5, 30.0), run(AIR_DODGE, 30, 30.0), run(FALL, 5, 30.0)].concat());
    assert_eq!((c.air_dodge_count, c.wavedash_count, c.waveland_count), (1, 0, 0));
}

#[test]
fn dash_dance_and_repeated_actions() {
    let c = p1_actions(
        [
            run(DASH, 3, 0.0),
            run(TURN, 1, 0.0),
            run(DASH, 3, 0.0),
            run(TURN, 1, 0.0),
            run(DASH, 2, 0.0),
        ]
        .concat(),
    );
    assert_eq!(c.dash_dance_count, 2);
    // The same attack twice in a row: the frame counter starts over, so it counts twice.
    let c = p1_actions([run(ATTACK_DTILT, 10, 0.0), run(ATTACK_DTILT, 10, 0.0)].concat());
    assert_eq!(c.attack_count.dtilt, 2);
}

#[test]
fn l_cancels_and_edge_cancels() {
    let landing = |status: u8, n: usize| {
        let mut f = run(AERIAL_DAIR_LANDING, n, 0.0);
        for (p, _) in &mut f {
            p.l_cancel = Some(status);
        }
        f
    };
    // Fox dair: 18 frames landing lag, 9 L-cancelled.
    let c = p1_actions([run(AERIAL_DAIR, 5, 5.0), landing(1, 9), run(ACTION_WAIT, 2, 0.0)].concat());
    assert_eq!((c.l_cancel_count.success, c.l_cancel_count.fail), (1, 0));
    // Missed L-cancel, but slid off the edge after 3 frames: an edge cancel, not a missed L-cancel.
    let c = p1_actions([run(AERIAL_DAIR, 5, 5.0), landing(2, 3), run(FALL, 5, 0.0)].concat());
    assert_eq!(
        (
            c.l_cancel_count.fail,
            c.edge_cancel_count.success,
            c.edge_cancel_count.slow
        ),
        (0, 1, 0)
    );
    // Slid off after 12 frames: slower than an L-cancel would have been.
    let c = p1_actions([run(AERIAL_DAIR, 5, 5.0), landing(2, 12), run(FALL, 5, 0.0)].concat());
    assert_eq!((c.l_cancel_count.fail, c.edge_cancel_count.slow), (1, 1));
}

#[test]
fn game_and_watch_and_peach_have_their_own_attack_ids() {
    let mut f = run(GNW_UAIR, 3, 0.0);
    f.iter_mut()
        .for_each(|(p, _)| p.character = INTERNAL_GAME_AND_WATCH);
    assert_eq!(p1_actions(f.clone()).attack_count.uair, 1);
    f.iter_mut().for_each(|(p, _)| p.character = INTERNAL_PEACH);
    // The same id is Peach's golf club forward smash.
    let c = p1_actions(f);
    assert_eq!((c.attack_count.uair, c.attack_count.fsmash), (0, 1));
}

/// P1 hits P2 on `hits` frames (P2 in hitstun from then on for `stun` frames, then standing).
fn hits(start: usize, at: &[usize], stun: usize, len: usize, p2_attacks: &[usize]) -> Vec<(Post, Post)> {
    let mut percent = 0.0;
    (0..len)
        .map(|i| {
            let mut a = post(ACTION_WAIT);
            let mut b = post(ACTION_WAIT);
            a.state_age = Some(i as f32);
            // The attack starts a few frames before it connects (slippi-js tells moves apart by
            // the attacker's state on the frame before the hit).
            if at.iter().any(|&h| (h.saturating_sub(3)..=h).contains(&i)) {
                a.state = ATTACK_FTILT_START;
                a.last_attack_landed = 7;
            }
            if at.contains(&i) {
                percent += 10.0;
            }
            let last = at.iter().rev().find(|&&h| h <= i);
            if i >= start && last.is_some_and(|&h| i < h + stun) {
                b.state = DAMAGE_START;
            }
            if p2_attacks.contains(&i) {
                // P2 hits P1 back.
                a.state = DAMAGE_START;
                a.percent = 10.0;
            }
            b.percent = percent;
            (a, b)
        })
        .collect()
}

#[test]
fn conversions_end_after_45_actionable_frames_and_count_moves() {
    let s = compute(&game(&hits(10, &[10, 30, 31], 15, 200, &[])));
    let c = &s.conversions;
    assert_eq!(c.len(), 1);
    let c = &c[0].combo;
    assert_eq!((c.player_index, c.last_hit_by), (1, 0));
    // Hits on frames 10, 30 and 31 of the same attack: the frame-31 hit continues the frame-30 move.
    assert_eq!(c.moves.len(), 2);
    assert_eq!((c.moves[1].hit_count, c.moves[1].damage), (2, 20.0));
    // P2 is actionable from frame 46 (31 + 15); the conversion ends on the 46th actionable frame.
    assert_eq!(c.end_frame, Some(svr_core::consts::FIRST_FRAME + 46 + 45));
    assert_eq!(s.conversions[0].opening_type, OpeningType::NeutralWin);
    assert_eq!(s.overall[0].total_damage, 30.0);
}

#[test]
fn simultaneous_hits_are_a_trade() {
    let s = compute(&game(&hits(10, &[10], 15, 100, &[10])));
    assert_eq!(s.conversions.len(), 2);
    assert!(s.conversions.iter().all(|c| c.opening_type == OpeningType::Trade));
}

#[test]
fn hand_built_conversion_kill_and_stocks() {
    let mut f = hits(10, &[10], 30, 60, &[]);
    // P2 loses a stock on frame 30 while still in hitstun.
    for (i, (_, b)) in f.iter_mut().enumerate() {
        if i >= 30 {
            b.stocks = 3;
            b.percent = 0.0;
            if i < 35 {
                b.state = 0x2; // dying: blast zone 2
            }
        }
    }
    let s = compute(&game(&f));
    let c = &s.conversions[0].combo;
    assert!(c.did_kill);
    assert_eq!(c.end_frame, Some(svr_core::consts::FIRST_FRAME + 30));
    assert_eq!(c.end_percent, Some(10.0));
    assert_eq!(s.overall[0].kill_count, 1);
    let p2: Vec<&Stock> = s.stocks.iter().filter(|s| s.player_index == 1).collect();
    assert_eq!(p2.len(), 2);
    assert_eq!(
        (p2[0].end_frame, p2[0].death_animation, p2[0].count),
        (Some(svr_core::consts::FIRST_FRAME + 30), Some(2), 4)
    );
    // The next stock starts once the player isn't dying any more.
    assert_eq!(
        (p2[1].start_frame, p2[1].count),
        (svr_core::consts::FIRST_FRAME + 35, 3)
    );
}

/// A replay (v3.17) of `players` players in the first ports; port 2 has no frames from 0 on, as when a player
/// is out of stocks. The last frame is 200.
fn one_leaves(players: u8) -> Game {
    let sizes: [(u8, u16); 6] = [
        (0x36, 760),
        (0x37, 66),
        (0x38, 84),
        (0x39, 2),
        (0x3a, 12),
        (0x3c, 8),
    ];
    let mut raw = vec![0x35u8, 19];
    for (code, size) in sizes {
        raw.push(code);
        raw.extend(size.to_be_bytes());
    }
    let mut event = |code: u8, head: &[u8]| {
        let size = sizes.iter().find(|s| s.0 == code).unwrap().1 as usize;
        let mut payload = vec![0u8; size];
        payload[..head.len()].copy_from_slice(head);
        raw.push(code);
        raw.extend(payload);
    };
    let mut start = vec![0u8; 760];
    start[..3].copy_from_slice(&[3, 17, 0]);
    for i in 0..4u8 {
        let at = 0x64 + 0x24 * usize::from(i);
        start[at] = 2;
        start[at + 1] = if i < players { 0 } else { 3 };
    }
    event(0x36, &start);
    for id in svr_core::consts::FIRST_FRAME..=200 {
        let f = id.to_be_bytes();
        event(0x3a, &f);
        for code in [0x37, 0x38] {
            for port in (0..players).filter(|&p| id < 0 || p != players - 1) {
                event(code, &[&f[..], &[port, 0]].concat());
            }
        }
        event(0x3c, &[&f[..], &f[..]].concat());
    }
    event(0x39, &[2]);
    let mut file = b"{U\x03raw[$U#l".to_vec();
    file.extend((raw.len() as u32).to_be_bytes());
    file.extend(&raw);
    file.push(b'}');
    Game::from_replay(&svr_replay::read_frames_from_bytes(&file).unwrap())
}

#[test]
fn the_game_goes_on_when_one_of_three_is_out() {
    let g = one_leaves(3);
    let last = g.frames.last().unwrap();
    assert_eq!(last.frame, 200);
    assert!(last.players[0].is_some() && last.players[2].is_none());
    // Nothing trips over the missing player.
    let events = crate::events::detect(&g, &compute(&g), &Default::default());
    assert!(!events.iter().any(|e| e.label.contains("NaN")));
    // With two players the game is over.
    assert_eq!(one_leaves(2).frames.last().unwrap().frame, -1);
}
