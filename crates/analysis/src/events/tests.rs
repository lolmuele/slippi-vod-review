//! Tests: hand-checked frames on the fixtures (listed in `test/fixtures/README.md`), and hand-built
//! games for what the fixtures don't show (tech chases, shield pressure, trades, ledgedashes …).

use super::*;
use crate::stats::{Combo, Conversion, GameFrame, MoveLanded, OpeningType, Player, PlayerFrame, Pre};
use std::path::Path;
use std::sync::Arc;
use svr_core::consts::FIRST_FRAME;

// ---- Fixtures ----

fn fixture(name: &str) -> Vec<GameEvent> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/fixtures")
        .join(name);
    let replay = svr_replay::read_frames(&path).unwrap();
    detect_replay(&replay, &EventThresholds::default())
}

/// The one event of `kind` starting at `frame`.
fn at<'a>(events: &'a [GameEvent], kind: &str, frame: Frame) -> &'a GameEvent {
    let found: Vec<_> = events
        .iter()
        .filter(|e| e.kind == kind && e.frame_start == frame)
        .collect();
    assert_eq!(found.len(), 1, "{kind} at {frame}: {found:#?}");
    found[0]
}

fn of_kind<'a>(events: &'a [GameEvent], kind: &str) -> Vec<&'a GameEvent> {
    events.iter().filter(|e| e.kind == kind).collect()
}

fn data<'a>(e: &'a GameEvent, key: &str) -> &'a serde_json::Value {
    e.data.get(key).unwrap_or(&serde_json::Value::Null)
}

#[test]
fn fd_puff_falcon_hand_checked_events() {
    // P1 (port 0) Jigglypuff, P2 (port 1) Captain Falcon.
    let ev = fixture("ko-fd-puff-falcon-v3.20.slp");

    // Falcon Punch (state 0x15b, move 18) launches Puff at 2010; right blast zone at 2055.
    let e = at(&ev, "stock-taken", 2055);
    assert_eq!((e.actor_port, e.target_port), (Some(1), Some(0)));
    assert_eq!(data(e, "move"), "Neutral B");
    assert_eq!(e.label, "Falcon takes a stock from Puff (Neutral B, 80%)");

    // Puff's bair hits Falcon at 5145 (52 → 64%); he misses the tech at the edge (5170), slides
    // off, air-dodges offstage and falls. Never safe after the hit: Puff's kill, not a self-destruct
    // (slippi-js's conversion counts it as a kill too).
    let e = at(&ev, "stock-taken", 5260);
    assert_eq!((e.actor_port, e.target_port), (Some(0), Some(1)));
    assert_eq!(data(e, "move"), "Back Air");
    assert!(of_kind(&ev, "self-destruct").is_empty());
    let e = at(&ev, "missed-tech", 5170);
    assert_eq!((e.target_port, data(e, "option")), (Some(1), &"fell off".into()));

    // Puff is knocked offstage (crosses the ledge at x 85.57 around 5690) and floats back; Falcon
    // jumps out and his dair hits her at 5797 (44 → 60%); she dies at the bottom at 5840.
    let e = at(&ev, "edgeguard", 5690);
    assert_eq!(
        (e.actor_port, e.target_port, e.frame_end),
        (Some(1), Some(0), Some(5840))
    );
    assert_eq!(
        (data(e, "result"), data(e, "hits")),
        (&"success".into(), &1.into())
    );
    assert_eq!(e.label, "Falcon edgeguards Puff — success, 1 hit, 16%");

    // Knocked off at 977 (23%), Puff floats back with her jumps and catches the ledge at 1218.
    let e = at(&ev, "recovery", 977);
    assert_eq!(
        (e.actor_port, e.frame_end, data(e, "to")),
        (Some(0), Some(1218), &"ledge".into())
    );

    // Missed tech (face up) at 4506, then the face-down backward roll at 4531.
    let e = at(&ev, "missed-tech", 4506);
    assert_eq!(
        (e.target_port, data(e, "option")),
        (Some(0), &"roll backward".into())
    );

    // Ledge hang until 189, ledge attack (0x101) from 190.
    let e = at(&ev, "ledge-option", 190);
    assert_eq!(
        (e.actor_port, data(e, "option"), data(e, "slow")),
        (Some(0), &"get-up attack".into(), &false.into())
    );

    // The stats' conversions (checked against slippi-js in 5.0).
    let e = at(&ev, "long-punish", 2326);
    assert_eq!(
        (e.actor_port, e.target_port, e.frame_end),
        (Some(1), Some(0), Some(2791))
    );
    assert_eq!(data(e, "hits"), 4);
    assert_eq!(at(&ev, "counter-hit", 2326).actor_port, Some(1));
    assert_eq!(at(&ev, "counter-hit", 1255).actor_port, Some(0));
}

#[test]
fn ps_roy_puff_stocks_are_roys_up_b() {
    // Roy's up-B (move 20) launches Puff at 5% at frame 92; star KO at 134. Four times.
    let ev = fixture("ko-ps-roy-puff-v3.19.1.slp");
    let stocks = of_kind(&ev, "stock-taken");
    assert_eq!(
        stocks.iter().map(|e| e.frame_start).collect::<Vec<_>>(),
        [134, 833, 1495, 2352]
    );
    for e in stocks {
        assert_eq!(
            (e.actor_port, e.target_port, data(e, "move")),
            (Some(0), Some(1), &"Up B".into())
        );
    }
}

#[test]
fn fod_quits_are_self_destructs() {
    // Before the LRAS both players roll/run off at 0%: Puff's Rollout off the right side from
    // 932 (dead at 974), Fox at 1147, Puff again at 1344.
    let ev = fixture("lras-fod-fox-puff-v3.19.0.slp");
    let e = at(&ev, "self-destruct", 932);
    assert_eq!((e.actor_port, e.frame_end), (Some(1), Some(974)));
    let stocks = of_kind(&ev, "stock-taken");
    assert_eq!(
        stocks.iter().map(|e| e.frame_start).collect::<Vec<_>>(),
        [974, 1147, 1344]
    );
    assert!(
        stocks
            .iter()
            .all(|e| e.actor_port.is_none() && data(e, "self_destruct") == true)
    );
    assert_eq!(of_kind(&ev, "self-destruct").len(), 3);
}

#[test]
fn dl_ditto_shield_break_kills_and_a_rollout_self_destruct() {
    let ev = fixture("timeout-dl-puff-ditto-v3.19.1.slp");
    // P1's shield breaks at 8389; Jigglypuff flies off the top and dies at 8412: P2's stock.
    let e = at(&ev, "shield-break", 8389);
    assert_eq!(
        (e.actor_port, e.target_port, data(e, "died")),
        (Some(1), Some(0), &true.into())
    );
    let e = at(&ev, "stock-taken", 8412);
    assert_eq!((e.actor_port, data(e, "move")), (Some(1), &"Shield Break".into()));
    // P2 jumps off at 25315 and rolls out (0x16c, 0x172) under the ledge, falling to 25499.
    let e = at(&ev, "self-destruct", 25315);
    assert_eq!((e.actor_port, e.frame_end), (Some(1), Some(25499)));
}

#[test]
fn broken_and_doubles_fixtures_dont_fail() {
    for name in [
        "doubles-lras-v3.19.1.slp",
        "broken-truncated.slp",
        "broken-corrupt-unknown-event.slp",
        "broken-peppi-panic.slp",
        "broken-end-method-9.slp",
    ] {
        let ev = fixture(name);
        assert!(
            ev.windows(2).all(|w| w[0].frame_start <= w[1].frame_start),
            "{name}"
        );
        assert!(ev.iter().all(|e| event_type(&e.kind).is_some()), "{name}");
    }
}

// ---- Hand-built games ----

const FOX: u8 = 0x01; // internal ids
const FALCON: u8 = 0x02;

fn stand(x: f32) -> Post {
    Post {
        state: 0x0e,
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

fn air(state: u16, x: f32, y: f32, jumps: u8) -> Post {
    Post {
        state,
        y,
        airborne: Some(true),
        jumps_left: Some(jumps),
        ..stand(x)
    }
}

fn with(p: Post, f: impl FnOnce(&mut Post)) -> Post {
    let mut p = p;
    f(&mut p);
    p
}

/// `n` copies of `p`.
fn hold(n: usize, p: Post) -> Vec<Post> {
    vec![p; n]
}

/// A 1v1 on Final Destination (ledges at ±85.57): Fox (port 0) vs Falcon (port 1).
fn game(a: Vec<Post>, b: Vec<Post>) -> Game {
    let n = a.len().max(b.len());
    let get = |v: &[Post], i: usize| -> Post {
        let mut p = *v.get(i).or(v.last()).unwrap_or(&Post::default());
        p.character = if std::ptr::eq(v, a.as_slice()) {
            FOX
        } else {
            FALCON
        };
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
                        post: get(&a, i),
                    }),
                    Some(PlayerFrame {
                        pre: Pre::default(),
                        post: get(&b, i),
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

fn run(a: Vec<Post>, b: Vec<Post>) -> Vec<GameEvent> {
    detect(&game(a, b), &no_stats(), &EventThresholds::default())
}

fn run_with(a: Vec<Post>, b: Vec<Post>, t: &EventThresholds) -> Vec<GameEvent> {
    detect(&game(a, b), &no_stats(), t)
}

/// Frame number of index `i` in a hand-built game.
fn f(i: usize) -> Frame {
    FIRST_FRAME + i as Frame
}

const DAMAGED: u16 = 0x57; // Launched (high)
const SPECIAL_FALL: u16 = 0x23;
const FALL: u16 = 0x1d;
const DEAD: u16 = 0x00;

#[test]
fn a_kill_goes_to_the_last_hitter_and_walking_off_later_is_a_self_destruct() {
    // Falcon hits Fox at index 10 (20%, move 13), Fox flies off and dies at 40.
    let mut fox = hold(10, stand(0.0));
    fox.push(with(air(DAMAGED, 10.0, 10.0, 1), |p| {
        p.percent = 20.0;
        p.last_hit_by = Some(1);
    }));
    let launched = *fox.last().unwrap();
    fox.extend(hold(29, Post { x: 150.0, ..launched }));
    fox.push(Post {
        state: DEAD,
        ..launched
    });
    // Respawned: stands at 0% (60–69), then walks off and falls (70–99), dies at 100.
    fox.extend(hold(
        19,
        Post {
            state: 0x0c,
            percent: 0.0,
            stocks: 3,
            ..launched
        },
    ));
    fox.extend(hold(10, with(stand(0.0), |p| p.stocks = 3)));
    fox.extend(hold(30, with(air(FALL, 100.0, -50.0, 0), |p| p.stocks = 3)));
    fox.push(with(air(DEAD, 100.0, -150.0, 0), |p| p.stocks = 3));
    let falcon = hold(fox.len(), with(stand(-20.0), |p| p.last_attack_landed = 13));

    let ev = run(fox, falcon);
    let kill = at(&ev, "stock-taken", f(40));
    assert_eq!((kill.actor_port, kill.target_port), (Some(1), Some(0)));
    assert_eq!(kill.label, "Falcon takes a stock from Fox (Neutral Air, 20%)");
    assert_eq!(data(kill, "stocks_left"), 3);

    let sd = at(&ev, "stock-taken", f(100));
    assert_eq!((sd.actor_port, data(sd, "self_destruct")), (None, &true.into()));
    let sd = at(&ev, "self-destruct", f(70));
    assert_eq!((sd.actor_port, sd.frame_end), (Some(0), Some(f(100))));
}

/// Fox knocked off at index 10, offstage from 11, uses up-B (special fall) from 20; `hit` makes
/// Falcon hit him offstage at 25; he either dies at 60 or grabs the ledge at 60.
fn offstage_fox(hit: bool, grabs_ledge: bool) -> Vec<Post> {
    let mut fox = hold(10, stand(80.0));
    fox.push(with(air(DAMAGED, 84.0, 10.0, 1), |p| p.percent = 30.0));
    fox.extend(hold(9, with(air(DAMAGED, 100.0, 5.0, 1), |p| p.percent = 30.0)));
    fox.extend(hold(
        5,
        with(air(SPECIAL_FALL, 100.0, -20.0, 0), |p| p.percent = 30.0),
    ));
    let after = if hit { 45.0 } else { 30.0 };
    fox.extend(hold(
        35,
        with(air(SPECIAL_FALL, 100.0, -40.0, 0), |p| {
            p.percent = after;
            p.last_hit_by = hit.then_some(1);
        }),
    ));
    if grabs_ledge {
        fox.extend(hold(
            10,
            with(air(states::LEDGE_HANG, 90.0, -9.0, 2), |p| p.percent = after),
        ));
    } else {
        fox.push(with(air(DEAD, 100.0, -150.0, 0), |p| p.percent = after));
    }
    fox
}

#[test]
fn edgeguards_need_a_hit_offstage_or_a_ledgehog() {
    let falcon = || hold(80, stand(60.0));

    // Hit while recovering, then dies: success; the stock is Falcon's.
    let ev = run(offstage_fox(true, false), falcon());
    let e = at(&ev, "edgeguard", f(11));
    assert_eq!(
        (e.actor_port, e.target_port, e.frame_end),
        (Some(1), Some(0), Some(f(60)))
    );
    assert_eq!(e.label, "Falcon edgeguards Fox — success, 1 hit, 15%");
    assert_eq!(at(&ev, "stock-taken", f(60)).actor_port, Some(1));
    assert!(of_kind(&ev, "recovery").is_empty());

    // Hit, but makes it to the ledge: fail, and a recovery through the edgeguard.
    let ev = run(offstage_fox(true, true), falcon());
    let e = at(&ev, "edgeguard", f(11));
    assert_eq!(
        (data(e, "result"), data(e, "back_to")),
        (&"fail".into(), &"ledge".into())
    );
    let r = at(&ev, "recovery", f(11));
    assert_eq!(
        (r.actor_port, r.label.as_str()),
        (Some(0), "Fox recovers to the ledge, through an edgeguard")
    );

    // Nobody touches him and he makes it: a recovery, no edgeguard.
    let ev = run(offstage_fox(false, true), falcon());
    assert!(of_kind(&ev, "edgeguard").is_empty());
    assert_eq!(at(&ev, "recovery", f(11)).label, "Fox recovers to the ledge");

    // Falls without being hit while Falcon hangs on the ledge: a ledgehog, not a self-destruct.
    let hogging = hold(80, air(states::LEDGE_HANG, 90.0, -9.0, 2));
    let ev = run(offstage_fox(false, false), hogging);
    let e = at(&ev, "edgeguard", f(11));
    assert_eq!(
        (e.actor_port, data(e, "ledgehog"), data(e, "result")),
        (Some(1), &true.into(), &"success".into())
    );
    assert_eq!(at(&ev, "stock-taken", f(60)).actor_port, Some(1));
    assert!(of_kind(&ev, "self-destruct").is_empty());

    // On the other ledge it isn't one.
    let far = hold(80, air(states::LEDGE_HANG, -90.0, -9.0, 2));
    let ev = run(offstage_fox(false, false), far);
    assert!(of_kind(&ev, "edgeguard").is_empty());
    assert_eq!(at(&ev, "stock-taken", f(60)).actor_port, None);
    assert_eq!(of_kind(&ev, "self-destruct").len(), 1);

    // The knock-off had no hitter, nobody hits him offstage or holds the ledge: a self-destruct.
    let ev = run(offstage_fox(false, false), falcon());
    assert!(of_kind(&ev, "edgeguard").is_empty());
    assert_eq!(of_kind(&ev, "self-destruct").len(), 1);
}

#[test]
fn hit_offstage_with_a_jump_left_and_no_recovery_move_isnt_an_edgeguard() {
    let mut fox = hold(10, stand(80.0));
    fox.extend(hold(20, air(FALL, 100.0, 10.0, 1)));
    fox.push(with(air(DAMAGED, 100.0, 10.0, 1), |p| {
        p.percent = 12.0;
        p.last_hit_by = Some(1);
    }));
    fox.extend(hold(20, with(air(FALL, 90.0, 10.0, 1), |p| p.percent = 12.0)));
    fox.extend(hold(5, with(stand(80.0), |p| p.percent = 12.0)));
    let ev = run(fox, hold(60, stand(60.0)));
    assert!(of_kind(&ev, "edgeguard").is_empty(), "{ev:#?}");
}

#[test]
fn tech_chases_and_missed_techs() {
    // Fox techs in place at 10; Falcon grabs him at 30 (within 60 frames).
    let mut fox = hold(10, stand(0.0));
    fox.extend(hold(
        20,
        Post {
            state: states::TECH_IN_PLACE,
            ..stand(0.0)
        },
    ));
    fox.extend(hold(
        10,
        Post {
            state: 0xdf,
            ..stand(0.0)
        },
    )); // captured
    // Misses a tech at 40 (face down), lies, then a get-up attack; nobody follows up.
    fox.extend(hold(
        5,
        Post {
            state: states::DOWN_DOWN,
            ..stand(0.0)
        },
    ));
    fox.extend(hold(
        20,
        Post {
            state: 0xc0,
            ..stand(0.0)
        },
    ));
    fox.extend(hold(
        10,
        Post {
            state: 0xc3,
            ..stand(0.0)
        },
    ));
    fox.extend(hold(80, stand(0.0)));
    // Techs backward at 155; Falcon hits him 61 frames later: too late for the default 60.
    fox.extend(hold(
        61,
        Post {
            state: states::TECH_BACKWARD,
            ..stand(0.0)
        },
    ));
    fox.push(with(
        Post {
            state: DAMAGED,
            ..stand(0.0)
        },
        |p| {
            p.percent = 10.0;
            p.last_hit_by = Some(1);
        },
    ));
    let n = fox.len();
    let ev = run(fox.clone(), hold(n, stand(10.0)));

    let e = at(&ev, "tech-chase", f(10));
    assert_eq!(
        (e.actor_port, e.target_port, e.frame_end),
        (Some(1), Some(0), Some(f(30)))
    );
    assert_eq!(
        e.label,
        "Falcon tech-chases Fox (tech in place → grab after 20 frames)"
    );
    let m = at(&ev, "missed-tech", f(40));
    assert_eq!(
        (data(m, "option"), data(m, "face")),
        (&"get-up attack".into(), &"down".into())
    );
    assert_eq!(m.frame_end, Some(f(74)));
    assert_eq!(of_kind(&ev, "tech-chase").len(), 1, "{ev:#?}");

    // A longer window catches the late hit.
    let t = EventThresholds {
        tech_chase_frames: 61,
        ..EventThresholds::default()
    };
    let ev = run_with(fox, hold(n, stand(10.0)), &t);
    let e = at(&ev, "tech-chase", f(155));
    assert_eq!(
        (data(e, "tech"), data(e, "by")),
        (&"backward".into(), &"hit".into())
    );
}

#[test]
fn ledge_options() {
    use states::*;
    let hang = || hold(5, air(LEDGE_HANG, -90.0, -9.0, 2));
    let mut fox = hang();
    fox.extend(hold(10, air(LEDGE_ROLL_SLOW, -85.0, 0.0, 2))); // 5: slow roll
    fox.extend(hold(5, stand(-70.0)));
    fox.extend(hang()); // 20
    fox.extend(hold(2, air(FALL, -88.0, -12.0, 2))); // 25: drop …
    fox.extend(hold(3, air(DOUBLE_JUMP_FORWARD, -86.0, -8.0, 1))); // … jump …
    fox.extend(hold(4, air(AIR_DODGE, -80.0, -1.0, 1))); // … air dodge …
    fox.extend(hold(
        5,
        Post {
            state: 0x2b,
            ..stand(-75.0)
        },
    )); // … landing: ledgedash
    fox.extend(hang()); // 39
    fox.extend(hold(30, air(FALL, -95.0, -40.0, 2))); // 44: just a drop
    fox.extend(hang()); // 74
    fox.extend(hold(5, air(DAMAGED, -95.0, 0.0, 2))); // 79: hit off the ledge, not an option
    let n = fox.len();
    let ev = run(fox, hold(n, stand(60.0)));
    let opts: Vec<_> = of_kind(&ev, "ledge-option")
        .iter()
        .map(|e| {
            (
                e.frame_start,
                data(e, "option").as_str().unwrap_or(""),
                data(e, "slow") == true,
            )
        })
        .collect();
    assert_eq!(
        opts,
        [
            (f(5), "roll", true),
            (f(25), "ledgedash", false),
            (f(44), "drop", false)
        ]
    );
    assert_eq!(
        at(&ev, "ledge-option", f(5)).label,
        "Fox from the ledge: roll (slow)"
    );
}

/// Fox shields; Falcon hits the shield at the given indexes (shieldstun restarts each time).
fn shield_hits(hits: &[usize], len: usize) -> Vec<Post> {
    let shield = Post {
        state: 0xb3,
        ..stand(0.0)
    };
    (0..len)
        .map(|i| match hits.iter().rev().find(|&&h| h <= i && i < h + 8) {
            Some(&h) => Post {
                state: states::SHIELDSTUN,
                state_age: Some((i - h) as f32),
                shield: 50.0 - hits.iter().filter(|&&x| x <= i).count() as f32,
                ..stand(0.0)
            },
            None => shield,
        })
        .collect()
}

#[test]
fn shield_pressure_is_hits_close_together() {
    // Three hits (the second restarts the stun before it ends), a 31-frame gap, then two more.
    let fox = shield_hits(&[10, 14, 30, 61, 70], 90);
    let ev = run(fox.clone(), hold(90, stand(10.0)));
    let p = of_kind(&ev, "shield-pressure");
    assert_eq!(p.len(), 1, "{ev:#?}");
    let e = p[0];
    assert_eq!(
        (e.frame_start, e.frame_end, e.actor_port),
        (f(10), Some(f(30)), Some(1))
    );
    assert_eq!(e.label, "Falcon pressures Fox's shield — 3 hits");
    assert_eq!(
        (data(e, "shield_before"), data(e, "shield_lowest")),
        (&60.0.into(), &47.0.into())
    );

    let t = EventThresholds {
        shield_pressure_min_hits: 2,
        ..EventThresholds::default()
    };
    assert_eq!(
        of_kind(&run_with(fox, hold(90, stand(10.0)), &t), "shield-pressure").len(),
        2
    );
}

#[test]
fn shield_breaks_and_whether_they_were_punished() {
    let mut fox = shield_hits(&[10], 15);
    fox.extend(hold(10, air(states::SHIELD_BREAK_FLY, 0.0, 20.0, 2))); // 15
    fox.extend(hold(
        20,
        Post {
            state: states::SHIELD_BREAK_LAST,
            ..stand(0.0)
        },
    ));
    fox.push(with(air(DAMAGED, 0.0, 5.0, 2), |p| {
        p.percent = 22.0;
        p.last_hit_by = Some(1);
    }));
    fox.extend(hold(5, with(air(DAMAGED, 0.0, 5.0, 2), |p| p.percent = 22.0)));
    let n = fox.len();
    let ev = run(fox, hold(n, stand(10.0)));
    let e = at(&ev, "shield-break", f(15));
    assert_eq!((e.actor_port, e.frame_end), (Some(1), Some(f(44))));
    assert_eq!(e.label, "Falcon breaks Fox's shield — punished for 22%");
}

fn conversion(
    attacker: u8,
    target: u8,
    start: Frame,
    hits: u8,
    damage: f64,
    opening: OpeningType,
) -> Conversion {
    Conversion {
        combo: Combo {
            player_index: target,
            start_frame: start,
            end_frame: Some(start + 100),
            start_percent: 10.0,
            current_percent: 10.0 + damage,
            end_percent: Some(10.0 + damage),
            moves: (0..hits)
                .map(|k| MoveLanded {
                    player_index: attacker,
                    frame: start + Frame::from(k) * 10,
                    move_id: 13,
                    hit_count: 1,
                    damage: damage / f64::from(hits),
                })
                .collect(),
            did_kill: false,
            last_hit_by: attacker,
        },
        opening_type: opening,
    }
}

#[test]
fn punishes_and_openings_from_conversions() {
    use OpeningType::*;
    let mut stats = no_stats();
    stats.conversions = vec![
        conversion(1, 0, 100, 4, 30.0, NeutralWin),    // long by hits
        conversion(0, 1, 300, 2, 45.0, CounterAttack), // long by damage
        conversion(1, 0, 500, 2, 12.0, NeutralWin),    // punish
        conversion(1, 0, 700, 1, 9.0, NeutralWin),     // only an opening
        conversion(0, 1, 900, 1, 5.0, Trade),          // a trade: both sides …
        conversion(1, 0, 900, 1, 7.0, Trade),          // … one event
    ];
    let g = game(hold(5, stand(-10.0)), hold(5, stand(10.0)));
    let ev = detect(&g, &stats, &EventThresholds::default());
    let kinds: Vec<_> = ev.iter().map(|e| (e.frame_start, e.kind.as_str())).collect();
    assert_eq!(
        kinds,
        [
            (100, "long-punish"),
            (100, "neutral-win"),
            (300, "long-punish"),
            (300, "counter-hit"),
            (500, "punish"),
            (500, "neutral-win"),
            (700, "neutral-win"),
            (900, "trade"),
        ]
    );
    let e = at(&ev, "long-punish", 100);
    assert_eq!(e.label, "Falcon punishes Fox — 4 hits, 30%");
    assert_eq!(
        (e.frame_end, data(e, "opening")),
        (Some(200), &"neutral-win".into())
    );
    let e = at(&ev, "trade", 900);
    assert_eq!(
        (e.actor_port, e.target_port, e.label.as_str()),
        (Some(0), Some(1), "Fox and Falcon trade")
    );
}

#[test]
fn registry_ids_are_unique_and_cover_every_detector() {
    let ids: Vec<_> = EVENT_TYPES.iter().map(|t| t.id).collect();
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), ids.len());
    assert_eq!(event_type("edgeguard").map(|t| t.name), Some("Edgeguard"));
    assert_eq!(event_type("nope"), None);
    assert_eq!(
        default_enabled(),
        [
            "stock-taken",
            "long-punish",
            "edgeguard",
            "tech-chase",
            "shield-break",
            "self-destruct"
        ]
    );
}

#[test]
fn ditto_names_say_the_port() {
    let mut g = game(hold(2, stand(0.0)), hold(2, stand(1.0)));
    for f in &mut g.frames {
        for p in f.players.iter_mut().flatten() {
            p.post.character = FOX;
        }
    }
    let t = EventThresholds::default();
    let cx = Ctx::new(&g, &t);
    assert_eq!((cx.name(0), cx.name(1)), ("Fox (P1)", "Fox (P2)"));
}

// ---- Cache and worker ----

#[test]
fn cache_is_keyed_by_hash_and_thresholds_and_keeps_the_newest() {
    let mut c = worker::Cache::default();
    let t = EventThresholds::default();
    let other = EventThresholds {
        long_punish_min_hits: 6,
        ..t.clone()
    };
    let ev = Arc::new(Vec::new());
    c.put("a".into(), t.clone(), ev.clone());
    assert!(c.get("a", &t).is_some_and(|e| Arc::ptr_eq(&e, &ev)));
    assert!(c.get("a", &other).is_none() && c.get("b", &t).is_none());
    for i in 0..40 {
        c.put(format!("x{i}"), t.clone(), Arc::new(Vec::new()));
    }
    assert_eq!(c.len(), 32);
    assert!(c.get("a", &t).is_none(), "the oldest went first");
    assert!(c.get("x39", &t).is_some() && c.get("x8", &t).is_some());
}

#[test]
fn worker_answers_from_a_thread_and_caches_by_content() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/ko-ps-roy-puff-v3.19.1.slp");
    let (tx, rx) = std::sync::mpsc::channel();
    let w = Worker::start(move || {
        let _ = tx.send(());
    })
    .unwrap();
    let wait = || {
        rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        w.try_recv().unwrap()
    };
    let t = EventThresholds::default();
    w.request(path.clone(), t.clone());
    let first = wait();
    let (sha, events) = first.result.unwrap();
    assert_eq!(sha.len(), 64);
    assert_eq!(of_kind(&events, "stock-taken").len(), 4);

    // The same bytes under another name come from the cache.
    let dir = std::env::temp_dir().join(format!("svr-events-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let copy = dir.join("renamed.slp");
    std::fs::copy(&path, &copy).unwrap();
    w.request(copy.clone(), t.clone());
    let second = wait();
    let (sha2, events2) = second.result.unwrap();
    assert_eq!((second.path, sha2), (copy, sha));
    assert!(Arc::ptr_eq(&events, &events2));

    w.request(dir.join("missing.slp"), t);
    assert!(wait().result.unwrap_err().starts_with("can't read"));
    let _ = std::fs::remove_dir_all(&dir);
}
