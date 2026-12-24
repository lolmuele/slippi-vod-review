//! Tests: hand-built games for the benchmark, dropped punishes, missed kill confirms and DI; the
//! dropped punishes and DI of two fixtures reviewed by hand (`test/fixtures/README.md`).

use super::*;
use crate::events::states;
use crate::stats::{Combo, GameFrame, MoveLanded, OpeningType, Player, PlayerFrame, Post, Pre};
use std::path::Path;
use svr_core::consts::FIRST_FRAME;

// ---- Building games ----

const FOX: u8 = 0x01; // internal ids
const FALCON: u8 = 0x02;
const FOX_EXT: u8 = 2; // external ids
const FALCON_EXT: u8 = 0;

const WAIT: u16 = 0x0e;
const FALL: u16 = 0x1d;
const TUMBLE: u16 = 0x57;
const GRAB: u16 = 0xd4;
const CAPTURED: u16 = 0xdf;
const DEAD: u16 = 0x00;

const FSMASH: u8 = 10;
const NAIR: u8 = 13;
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
        hitlag: Some(0.0),
        knockback: Some([0.0, 0.0]),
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

/// A player's frames (post and stick).
#[derive(Default)]
struct Track(Vec<(Post, [f32; 2])>);

impl Track {
    fn add(&mut self, n: usize, p: Post) -> &mut Self {
        self.0.extend(std::iter::repeat_n((p, [0.0, 0.0]), n));
        self
    }

    /// From frame index `i` on: `pct` percent, last hit by port `by`.
    fn hit_at(&mut self, i: usize, pct: f32, by: u8) -> &mut Self {
        for (p, _) in self.0.iter_mut().skip(i) {
            p.percent = pct;
            p.last_hit_by = Some(by);
        }
        self
    }

    /// A hit at the current end: `lag` frames of hitlag in `TUMBLE` (the stick held on the last),
    /// then the launch at `knockback` for `n` frames.
    fn launched(
        &mut self,
        x: f32,
        y: f32,
        lag: usize,
        stick: [f32; 2],
        knockback: [f32; 2],
        n: usize,
    ) -> &mut Self {
        for k in 0..lag {
            let left = (lag - k) as f32;
            let p = Post {
                hitlag: Some(left),
                ..air(TUMBLE, x, y, 1)
            };
            self.0.push((p, if k + 1 == lag { stick } else { [0.0, 0.0] }));
        }
        for k in 0..n {
            let decay = 1.0 - k as f32 * 0.02;
            let p = Post {
                knockback: Some([knockback[0] * decay, knockback[1] * decay]),
                ..air(
                    TUMBLE,
                    x + knockback[0] * k as f32,
                    y + knockback[1] * k as f32,
                    1,
                )
            };
            self.0.push((p, [0.0, 0.0]));
        }
        self
    }

    fn len(&self) -> usize {
        self.0.len()
    }
}

/// A 1v1 on Final Destination: Fox (port 0) vs Falcon (port 1).
fn game(a: &Track, b: &Track) -> Game {
    let n = a.len().max(b.len());
    let get = |v: &[(Post, [f32; 2])], i: usize, ch: u8| -> PlayerFrame {
        let (mut post, stick) = *v.get(i).or(v.last()).unwrap_or(&(Post::default(), [0.0, 0.0]));
        post.character = ch;
        PlayerFrame {
            pre: Pre {
                joystick: stick,
                ..Pre::default()
            },
            post,
        }
    };
    Game {
        players: vec![Player { index: 0, team: None }, Player { index: 1, team: None }],
        is_teams: false,
        stage: 32,
        frames: (0..n)
            .map(|i| GameFrame {
                frame: FIRST_FRAME + i as Frame,
                players: [Some(get(&a.0, i, FOX)), Some(get(&b.0, i, FALCON)), None, None],
            })
            .collect(),
        latest_frame: FIRST_FRAME + n as Frame - 1,
        complete: true,
    }
}

fn f(i: usize) -> Frame {
    FIRST_FRAME + i as Frame
}

/// A conversion by `a` on `d` with these (index, move) hits.
fn conv(a: u8, d: u8, hits: &[(usize, u8)], start_percent: f64, damage: f64, kill: bool) -> Conversion {
    let first = hits.first().map_or(0, |h| h.0);
    let last = hits.last().map_or(0, |h| h.0);
    Conversion {
        combo: Combo {
            player_index: d,
            start_frame: f(first),
            end_frame: Some(f(last + 30)),
            start_percent,
            current_percent: start_percent + damage,
            end_percent: Some(start_percent + damage),
            moves: hits
                .iter()
                .map(|&(i, move_id)| MoveLanded {
                    player_index: a,
                    frame: f(i),
                    move_id,
                    hit_count: 1,
                    damage: damage / hits.len() as f64,
                })
                .collect(),
            did_kill: kill,
            last_hit_by: a,
        },
        opening_type: OpeningType::NeutralWin,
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

fn falcon_at(x: f32, n: usize) -> Track {
    let mut t = Track::default();
    t.add(n, stand(x));
    t
}

// ---- Benchmark and conversion quality ----

#[test]
fn benchmark_averages_damage_by_matchup_and_starting_percent() {
    let g = game(&falcon_at(0.0, 200), &falcon_at(20.0, 200));
    let mut bench = Benchmark::default();
    let convs: Vec<Conversion> = (0..5)
        .map(|k| {
            conv(
                1,
                0,
                &[(10 + k * 10, NAIR)],
                5.0 + k as f64,
                20.0 + 10.0 * k as f64,
                false,
            )
        })
        .chain([
            conv(1, 0, &[(150, NAIR)], 50.0, 99.0, false),
            conv(0, 1, &[(160, NAIR)], 0.0, 5.0, false),
        ])
        .collect();
    bench.add(&g, &stats(convs));
    assert_eq!(bench.games, 1);
    let cell = bench.damage(FALCON_EXT, FOX_EXT, 12.0);
    assert_eq!(
        cell.map(|c| (c.from_percent, c.count, c.total)),
        Some((0, 5, 200.0))
    );
    assert_eq!(bench.damage(FALCON_EXT, FOX_EXT, 45.0).map(|c| c.count), Some(1));
    assert!(bench.damage(FOX_EXT, FALCON_EXT, 40.0).is_none());

    // A Falcon conversion from 10% did 25%: the usual is 40% (5 samples); Fox's has too few.
    let s = stats(vec![
        conv(1, 0, &[(30, NAIR)], 10.0, 25.0, false),
        conv(0, 1, &[(60, NAIR)], 0.0, 5.0, false),
    ]);
    let r = analyze(&g, &s, &bench);
    let q: Vec<_> = r
        .conversions
        .iter()
        .map(|c| (c.attacker, c.damage, c.expected, c.samples))
        .collect();
    assert_eq!(q, [(1, 25.0, Some(40.0), 5), (0, 5.0, None, 1)]);

    // Serialisable for 9.8.
    let json = serde_json::to_string(&bench).unwrap_or_default();
    let back: Benchmark = serde_json::from_str(&json).unwrap_or_default();
    assert_eq!(back, bench);
}

#[test]
fn missed_kill_confirms_need_kill_percent_and_a_kill_move() {
    // Falcon has killed Fox three times: fsmash at 90, 100 and 130 (nair before the last).
    let mut fox = Track::default();
    fox.add(400, stand(0.0));
    for (i, pct) in [(9, 90.0), (49, 100.0), (99, 130.0), (199, 120.0), (299, 60.0)] {
        fox.hit_at(i, pct, 1);
    }
    let g = game(&fox, &falcon_at(20.0, 400));
    let kills = vec![
        conv(1, 0, &[(10, FSMASH)], 90.0, 20.0, true),
        conv(1, 0, &[(50, FSMASH)], 100.0, 20.0, true),
        conv(1, 0, &[(95, NAIR), (100, FSMASH)], 130.0, 20.0, true),
    ];
    let mut bench = Benchmark::default();
    bench.add(&g, &stats(kills));
    let cell = bench.kills(FALCON_EXT, FOX_EXT);
    assert_eq!(
        cell.map(|k| (
            k.count(),
            k.median_percent(),
            k.move_count(FSMASH),
            k.move_count(NAIR)
        )),
        Some((3, Some(100.0), 3, 1))
    );

    // An fsmash at 120 % that didn't kill: missed. A nair there (killed with once) and an fsmash
    // at 60 % aren't.
    let s = stats(vec![
        conv(1, 0, &[(200, FSMASH)], 120.0, 20.0, false),
        conv(1, 0, &[(200, NAIR)], 120.0, 10.0, false),
        conv(1, 0, &[(300, FSMASH)], 60.0, 20.0, false),
    ]);
    let r = analyze(&g, &s, &bench);
    let m: Vec<_> = r
        .missed_kills
        .iter()
        .map(|m| (m.frame, m.move_name.as_str(), m.percent, m.kill_percent, m.kills))
        .collect();
    assert_eq!(m, [(f(200), "Forward Smash", 120.0, 100.0, 3)]);
    // No benchmark, no missed kills.
    assert!(analyze(&g, &s, &Benchmark::default()).missed_kills.is_empty());
}

// ---- Dropped punishes ----

#[test]
fn missed_tech_left_alone_is_dropped_followed_up_isnt() {
    let mk = |follow: Option<usize>| {
        let mut fox = Track::default();
        fox.add(10, stand(0.0))
            .add(30, air(TUMBLE, 0.0, 20.0, 1)) // 10: hit
            .add(5, on(states::DOWN_UP, 0.0)) // 40: missed tech
            .add(25, on(0xb8, 0.0))
            .add(15, on(0xba, 0.0)) // 70: gets up
            .add(60, stand(0.0)); // 85
        fox.hit_at(10, 12.0, 1);
        if let Some(i) = follow {
            fox.hit_at(i, 25.0, 1);
        }
        let g = game(&fox, &falcon_at(30.0, 1));
        analyze(
            &g,
            &stats(vec![conv(1, 0, &[(10, NAIR)], 0.0, 12.0, false)]),
            &Benchmark::default(),
        )
        .dropped
    };
    let d = mk(None);
    assert_eq!(d.len(), 1, "{d:#?}");
    assert_eq!(
        (
            d[0].kind.as_str(),
            d[0].at,
            d[0].until,
            d[0].last_hit,
            d[0].percent
        ),
        ("missed tech", f(40), f(85), f(10), 12.0)
    );
    assert!(mk(Some(60)).is_empty(), "hit while lying");
    assert!(mk(Some(100)).is_empty(), "hit right after getting up");
    assert_eq!(mk(Some(110)).len(), 1, "too late");
}

#[test]
fn helpless_offstage_and_back_untouched_is_dropped() {
    let mk = |end: Post, hit: Option<usize>| {
        let mut fox = Track::default();
        fox.add(10, stand(80.0))
            .add(20, air(TUMBLE, 100.0, 10.0, 1)) // 10: knocked off
            .add(10, air(states::DOUBLE_JUMP_FORWARD, 100.0, 0.0, 0)) // 30: last jump
            .add(30, air(states::SPECIAL_FALL_FIRST, 95.0, -5.0, 0)) // 40
            .add(30, end); // 70
        fox.hit_at(10, 15.0, 1);
        if let Some(i) = hit {
            fox.hit_at(i, 30.0, 1);
        }
        let g = game(&fox, &falcon_at(0.0, 1));
        analyze(
            &g,
            &stats(vec![conv(1, 0, &[(10, NAIR)], 0.0, 15.0, false)]),
            &Benchmark::default(),
        )
        .dropped
    };
    let d = mk(air(states::LEDGE_HANG, 90.0, -9.0, 2), None);
    assert_eq!(
        d.iter()
            .map(|d| (d.kind.as_str(), d.at, d.until))
            .collect::<Vec<_>>(),
        [("offstage", f(30), f(70))]
    );
    assert!(
        mk(air(states::LEDGE_HANG, 90.0, -9.0, 2), Some(50)).is_empty(),
        "edgeguarded"
    );
    assert!(mk(air(DEAD, 100.0, -150.0, 0), None).is_empty(), "died");
    // A kill isn't a dropped punish either.
    let mut fox = Track::default();
    fox.add(10, stand(80.0))
        .add(60, air(FALL, 100.0, -5.0, 0))
        .add(10, stand(80.0));
    let g = game(&fox, &falcon_at(0.0, 1));
    let killed = conv(1, 0, &[(10, NAIR)], 0.0, 15.0, true);
    assert!(
        analyze(&g, &stats(vec![killed]), &Benchmark::default())
            .dropped
            .is_empty()
    );
}

#[test]
fn a_regrab_that_misses_is_dropped() {
    let mk = |caught: bool| {
        let mut falcon = Track::default();
        falcon
            .add(20, stand(20.0))
            .add(10, on(GRAB, 20.0))
            .add(40, stand(20.0)); // 20: regrab
        let mut fox = Track::default();
        fox.add(10, on(CAPTURED, 10.0))
            .add(10, air(TUMBLE, 0.0, 10.0, 1))
            .add(50, stand(0.0));
        if caught {
            fox.0[25] = (on(CAPTURED, 10.0), [0.0, 0.0]);
        }
        fox.hit_at(10, 10.0, 1);
        let g = game(&fox, &falcon);
        analyze(
            &g,
            &stats(vec![conv(1, 0, &[(10, FTHROW)], 0.0, 10.0, false)]),
            &Benchmark::default(),
        )
        .dropped
    };
    let d = mk(false);
    assert_eq!(
        d.iter().map(|d| (d.kind.as_str(), d.at)).collect::<Vec<_>>(),
        [("regrab missed", f(20))]
    );
    assert!(mk(true).is_empty());
}

// ---- DI ----

/// Fox hit by Falcon at index 10 at (x, y), hitlag 4, the stick on the last hitlag frame, then
/// launched; Fox's stock ends at `dies_at` if given.
fn di_game(x: f32, y: f32, stick: [f32; 2], kb: [f32; 2], dies_at: Option<usize>) -> Game {
    let mut fox = Track::default();
    fox.add(10, stand(x)).launched(x, y, 4, stick, kb, 20);
    match dies_at {
        Some(i) => {
            while fox.len() < i {
                fox.add(1, air(TUMBLE, x + kb[0] * 20.0, y + kb[1] * 20.0, 1));
            }
            fox.add(10, air(DEAD, 0.0, 300.0, 1));
        }
        None => {
            fox.add(20, stand(x));
        }
    }
    fox.hit_at(10, 50.0, 1);
    game(&fox, &falcon_at(x - 10.0, 1))
}

fn one_hit(g: &Game, s: &Stats) -> HitDi {
    let r = analyze(g, s, &Benchmark::default());
    assert_eq!(r.hits.len(), 1, "{:#?}", r.hits);
    r.hits[0].clone()
}

#[test]
fn di_is_read_on_the_last_hitlag_frame_and_named() {
    let none = stats(Vec::new());
    // Launched right at 45° from x 20; the stick at (0.7, 0.7) is along it: no DI.
    let h = one_hit(&di_game(20.0, 0.0, [0.7, 0.7], [2.0, 2.0], None), &none);
    assert_eq!((h.frame, h.di_frame, h.di.as_str()), (f(10), f(13), "none"));
    assert!((h.angle - 45.0).abs() < 0.01 && (h.base_angle - 45.0).abs() < 0.01);
    assert_eq!(
        (h.outcome.as_str(), h.could_have_helped.clone()),
        ("escaped", None)
    );
    // A replay from before hitlag was recorded: unknown, not read on the wrong frame.
    let mut old = di_game(20.0, 0.0, [-1.0, 0.0], [1.0, 2.0], None);
    for p in old.frames.iter_mut().flat_map(|f| &mut f.players).flatten() {
        p.post.hitlag = None;
        p.post.knockback = Some([1.0, 2.0]); // there from the hit on
    }
    assert!(analyze(&old, &none, &Benchmark::default()).hits.is_empty());
    // Neutral stick: none.
    assert_eq!(
        one_hit(&di_game(20.0, 0.0, [0.0, 0.0], [2.0, 2.0], None), &none).di,
        "none"
    );
    // Launched up-right from x 20 with the stick left: turned counter-clockwise (more up, to the
    // left): towards the middle? No: x 20 is right of the middle, so towards it is left: in.
    let h = one_hit(&di_game(20.0, 0.0, [-1.0, 0.0], [1.0, 2.0], None), &none);
    assert_eq!(h.di, "in");
    assert!(h.base_angle < h.angle, "{h:?}");
    // The stick right: out.
    assert_eq!(
        one_hit(&di_game(20.0, 0.0, [1.0, 0.0], [1.0, 2.0], None), &none).di,
        "out"
    );
    // A strong launch up-right from x 20 at 75°, turned down towards the corner (226, 188): survival.
    let kb = [4.0 * 75f32.to_radians().cos(), 4.0 * 75f32.to_radians().sin()];
    let h = one_hit(&di_game(20.0, 0.0, [1.0, 0.0], kb, None), &none);
    assert_eq!((h.di.as_str(), h.strong), ("survival", true));
    // The same launch weak: just out.
    let weak = [kb[0] / 2.0, kb[1] / 2.0];
    assert_eq!(
        one_hit(&di_game(20.0, 0.0, [1.0, 0.0], weak, None), &none).di,
        "out"
    );
    // Inside the deadzone: none.
    assert_eq!(
        one_hit(&di_game(20.0, 0.0, [0.2, 0.0], [1.0, 2.0], None), &none).di,
        "none"
    );
}

#[test]
fn flinches_without_knockback_arent_hits() {
    let g = di_game(20.0, 0.0, [0.0, 0.0], [0.1, 0.1], None);
    assert!(
        analyze(&g, &stats(Vec::new()), &Benchmark::default())
            .hits
            .is_empty()
    );
}

#[test]
fn a_death_the_best_di_would_have_survived_is_a_mechanical_or_knowledge_mistake() {
    // Launched right-and-up (20°) from x 120 at 3.9 u/f: ~149 units of knockback, 14 past the
    // right blast zone (246); turned 18° up it ends inside. Fox dies.
    let kb = [3.9 * 20f32.to_radians().cos(), 3.9 * 20f32.to_radians().sin()];
    let none = stats(Vec::new());
    let h = one_hit(&di_game(120.0, 0.0, [0.0, 0.0], kb, Some(60)), &none);
    assert_eq!(h.outcome, "died");
    assert_eq!(
        (h.could_have_helped.as_deref(), h.mistake.as_deref()),
        (Some("stock"), Some("mechanical"))
    );
    // Held down-left (turning it down): wrong DI.
    let h = one_hit(&di_game(120.0, 0.0, [-0.7, -0.7], kb, Some(60)), &none);
    assert_eq!(
        (h.could_have_helped.as_deref(), h.mistake.as_deref()),
        (Some("stock"), Some("knowledge"))
    );
    // Far too strong to survive any DI: no "could have helped".
    let h = one_hit(&di_game(100.0, 0.0, [0.0, 0.0], [12.0, 4.0], Some(60)), &none);
    assert_eq!((h.outcome.as_str(), h.could_have_helped), ("died", None));
}

#[test]
fn comboed_after_di_that_wasnt_away_could_have_helped() {
    // Falcon (at x 10) hits Fox (x 20) up-right; hit again at 40 in the same conversion.
    let s = stats(vec![conv(1, 0, &[(10, NAIR), (40, NAIR)], 0.0, 20.0, false)]);
    let mut fox = Track::default();
    fox.add(10, stand(20.0))
        .launched(20.0, 0.0, 4, [0.0, 0.0], [1.0, 2.0], 26)
        .add(20, stand(20.0));
    fox.hit_at(10, 10.0, 1);
    fox.hit_at(40, 20.0, 1);
    // The second hit's launch: a flinch, not counted.
    for k in 40..44 {
        fox.0[k].0.hitlag = Some((44 - k) as f32);
    }
    for k in 44..fox.len() {
        fox.0[k].0.knockback = Some([0.0, 0.0]);
    }
    let g = game(&fox, &falcon_at(10.0, 1));
    let h = one_hit(&g, &s);
    assert_eq!((h.outcome.as_str(), h.away), ("combo", false));
    assert_eq!(
        (h.could_have_helped.as_deref(), h.mistake.as_deref()),
        (Some("combo"), Some("mechanical"))
    );

    // DI'd right (out, away from Falcon on the left): no "could have helped".
    fox.0[13].1 = [1.0, 0.0];
    let h = one_hit(&game(&fox, &falcon_at(10.0, 1)), &s);
    assert_eq!((h.di.as_str(), h.away, h.could_have_helped), ("out", true, None));
}

#[test]
fn blast_zones_and_the_knockback_model() {
    let fd = blast_zones(32);
    assert_eq!(
        fd.map(|z| (z.left, z.right, z.top, z.bottom)),
        Some((-246.0, 246.0, 188.0, -140.0))
    );
    assert!(blast_zones(84).is_none());
    for id in [2, 3, 8, 28, 31] {
        assert!(blast_zones(id).is_some());
    }
    let z = fd.unwrap_or(BlastZones {
        left: 0.0,
        right: 0.0,
        top: 0.0,
        bottom: 0.0,
    });
    // 3 u/f: 3² / (2 · 0.051) ≈ 88 units.
    let d = 9.0 / (2.0 * KNOCKBACK_DECAY);
    // The signed distance past the nearest blast zone: from (100, 50) to the right, the right one.
    assert!((z.overshoot(100.0, 50.0, 3.0, 0.0) - (100.0 + d - 246.0)).abs() < 0.01);
    assert!((z.overshoot(200.0, 50.0, 3.0, 0.0) - (200.0 + d - 246.0)).abs() < 0.01);
    assert!((z.overshoot(0.0, 150.0, 3.0, 90.0) - (150.0 + d - 188.0)).abs() < 0.01);
    // From the middle of the stage the bottom (140 below) is the nearest.
    assert!((z.overshoot(0.0, 0.0, 3.0, 0.0) + 140.0).abs() < 0.01);
}

// ---- Fixtures ----

fn fixture(name: &str) -> (Game, Stats) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/fixtures")
        .join(name);
    let replay = svr_replay::read_frames(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
    let game = Game::from_replay(&replay);
    let stats = crate::stats::compute(&game);
    (game, stats)
}

fn hit_at(r: &Report, frame: Frame) -> &HitDi {
    let found: Vec<_> = r.hits.iter().filter(|h| h.frame == frame).collect();
    assert_eq!(found.len(), 1, "hit at {frame}: {found:#?}");
    found[0]
}

#[test]
fn fd_puff_falcon_reviewed_by_hand() {
    let (g, s) = fixture("ko-fd-puff-falcon-v3.20.slp");
    let r = analyze(&g, &s, &Benchmark::default());
    // Dropped: Puff recovers from 977 with all five jumps (the last at 1199) and Falcon stays on
    // the stage; Puff misses a tech at 4506 after Falcon's fair and rolls away untouched.
    let d: Vec<_> = r
        .dropped
        .iter()
        .map(|d| (d.frame, d.attacker, d.kind.as_str(), d.at, d.until))
        .collect();
    assert_eq!(
        d,
        [
            (961, 1, "offstage", 1199, 1218),
            (4465, 1, "missed tech", 4506, 4567)
        ]
    );
    // Every hit with knockback (28): each stick and launch checked on the frames.
    assert_eq!(r.hits.len(), 28);
    let di = |f: Frame| {
        let h = hit_at(&r, f);
        (
            h.di.as_str(),
            h.outcome.as_str(),
            h.could_have_helped.as_deref(),
            h.mistake.as_deref(),
        )
    };
    // Falcon Punch at 80 % with no DI: dead whatever she held.
    assert_eq!(di(2001), ("none", "died", None, None));
    // Dair spikes offstage DI'd towards the stage (in), dead anyway.
    assert_eq!(di(2962), ("in", "died", None, None));
    assert_eq!(di(5798), ("in", "died", None, None));
    // Down throws not DI'd, then regrabbed or juggled: mechanical.
    for f in [1426, 2344, 2605] {
        assert_eq!(di(f), ("none", "combo", Some("combo"), Some("mechanical")), "{f}");
    }
    // A down throw DI'd away (right, Falcon on the left) and one DI'd towards him.
    assert_eq!(di(5573), ("out", "combo", None, None));
    assert_eq!(di(5627), ("in", "combo", Some("combo"), Some("knowledge")));
    // Up-air at 58 % DI'd left from x −41: towards the top-left corner.
    assert_eq!(di(2907), ("survival", "combo", None, None));
    // Base angles: Falcon's down throw is 65° (115° facing left) and his up-air 130°: the estimates
    // with DI held land within 2°.
    for (f, base) in [
        (5573, 65.0),
        (5627, 65.0),
        (2644, 130.0),
        (2907, 130.0),
        (4465, 130.0),
    ] {
        let b = hit_at(&r, f).base_angle;
        assert!((b - base).abs() < 2.0, "{f}: {b}");
    }
    let mechanical = r
        .hits
        .iter()
        .filter(|h| h.mistake.as_deref() == Some("mechanical"))
        .count();
    let knowledge = r
        .hits
        .iter()
        .filter(|h| h.mistake.as_deref() == Some("knowledge"))
        .count();
    assert_eq!((mechanical, knowledge), (4, 5));
}

#[test]
fn dl_ditto_and_ps_reviewed_by_hand() {
    // DL: six one-hit conversions; each defender lands, shields or recovers with jumps left.
    let (g, s) = fixture("timeout-dl-puff-ditto-v3.19.1.slp");
    let r = analyze(&g, &s, &Benchmark::default());
    assert!(r.dropped.is_empty(), "{:#?}", r.dropped);
    let hits: Vec<_> = r.hits.iter().map(|h| (h.frame, h.di.as_str())).collect();
    assert_eq!(
        hits,
        [
            (21019, "none"),
            (23808, "out"),
            (24250, "none"),
            (25865, "none"),
            (26043, "none")
        ]
    );
    // PS: Puff stands still; Roy's up-B kills her at 4 % four times with no DI (5.8 u/f: nothing
    // would have saved her).
    let (g, s) = fixture("ko-ps-roy-puff-v3.19.1.slp");
    let r = analyze(&g, &s, &Benchmark::default());
    let hits: Vec<_> = r
        .hits
        .iter()
        .map(|h| (h.di.as_str(), h.outcome.as_str(), h.could_have_helped.as_deref()))
        .collect();
    assert_eq!(hits, [("none", "died", None); 4]);
}

#[test]
fn a_benchmark_from_several_fixtures_and_broken_ones_dont_fail() {
    let mut bench = Benchmark::default();
    for name in [
        "ko-fd-puff-falcon-v3.20.slp",
        "ko-ps-roy-puff-v3.19.1.slp",
        "timeout-dl-puff-ditto-v3.19.1.slp",
        "lras-fod-fox-puff-v3.19.0.slp",
    ] {
        let (g, s) = fixture(name);
        bench.add(&g, &s);
    }
    assert_eq!(bench.games, 4);
    // Roy killed Puff four times with up-B at ~4 %.
    let roy = svr_core::melee::CHARACTERS
        .iter()
        .position(|c| c.0.contains("Roy"));
    let puff = svr_core::melee::CHARACTERS
        .iter()
        .position(|c| c.0.contains("Jigglypuff"));
    if let (Some(roy), Some(puff)) = (roy, puff) {
        let k = bench.kills(roy as u8, puff as u8);
        assert_eq!(k.map(|k| (k.count(), k.move_count(20))), Some((4, 4)));
    }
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
            let _ = analyze_replay(&replay, &bench);
        }
    }
}
