//! Hand-built games for the rules, verdicts on the fixtures that were checked by hand, and the agreement with the
//! coach's labels (R4 §7) once there are any.

use super::*;
use crate::execution::{HOP, L_CANCEL, TECH as TECH_CHECK, WAVEDASH};
use crate::stats::{Combo, GameFrame, Player, PlayerFrame, Post};
use std::collections::BTreeMap;
use std::path::Path;

const WAIT: u16 = 0x0e;
const WALK: u16 = 0x0f;
const JUMP: u16 = 0x19;
const JAB: u16 = 0x2c;
const FSMASH: u16 = 0x3c;
const NAIR: u16 = 0x41;
const NAIR_LANDING: u16 = 0x46;
const HURT: u16 = 0x4b;
const SHIELD: u16 = 0xb3;
const STUNNED: u16 = 0xb5;
const DOWN: u16 = 0xb7;
const GRABBED: u16 = 0xdf;
const ROLL: u16 = 0xe9;

/// Player 1 (Fox) is the one punished, player 2 (Falcon) punishes; each is given as runs of (state, frames).
struct Scene {
    game: Game,
    attempts: Vec<Attempt>,
    openings: Vec<Opening>,
    /// The frame index of the hit.
    hit: usize,
}

fn run(character: u8, runs: &[(u16, usize)]) -> Vec<Post> {
    let mut out = Vec::new();
    for &(state, n) in runs {
        out.extend((0..n).map(|i| Post {
            state,
            state_age: Some(i as f32 + 1.0),
            stocks: 4,
            direction: 1.0,
            character,
            airborne: Some(false),
            shield: 60.0,
            hurtbox: Some(0),
            hitlag: Some(0.0),
            ..Post::default()
        }));
    }
    out
}

fn scene(punished: &[(u16, usize)], other: &[(u16, usize)]) -> Scene {
    let (d, a) = (run(1, punished), run(2, other));
    assert_eq!(d.len(), a.len());
    let hit = d.len() - 1;
    let frames = d.into_iter().zip(a).enumerate().map(|(i, (d, a))| {
        let player = |post| {
            Some(PlayerFrame {
                post,
                ..PlayerFrame::default()
            })
        };
        GameFrame {
            frame: i as Frame,
            players: [player(d), player(a), None, None],
        }
    });
    let player = |index| Player { index, team: None };
    Scene {
        game: Game {
            players: vec![player(0), player(1)],
            frames: frames.collect(),
            ..Game::default()
        },
        attempts: Vec::new(),
        openings: Vec::new(),
        hit,
    }
}

impl Scene {
    fn change(&mut self, i: usize, port: usize, f: impl FnOnce(&mut Post)) {
        f(&mut self.game.frames[i].players[port].as_mut().unwrap().post);
    }

    fn missed(mut self, check: &str, miss: &str, frame: usize) -> Scene {
        self.attempts.push(Attempt {
            check: check.into(),
            port: 0,
            frame: frame as Frame,
            frame_end: None,
            success: false,
            miss: Some(miss.into()),
            off_by: None,
            input_frame: None,
            confident: true,
            text: "Fox missed it".into(),
            data: Default::default(),
        });
        self
    }

    fn judge(&self, opening_type: OpeningType) -> Attribution {
        let conversions = [Conversion {
            combo: Combo {
                player_index: 0,
                start_frame: self.hit as Frame,
                end_frame: None,
                start_percent: 10.0,
                current_percent: 22.0,
                end_percent: None,
                moves: Vec::new(),
                did_kill: false,
                last_hit_by: 1,
            },
            opening_type,
        }];
        let x = Inputs {
            game: &self.game,
            conversions: &conversions,
            events: &[],
            attempts: &self.attempts,
            choices: &[],
            openings: &self.openings,
            quit: None,
            frame_data: None,
        };
        let mut all = analyze(&x, &EventThresholds::default());
        assert_eq!(all.len(), 1);
        all.remove(0)
    }

    /// (class, subcategory, frame of the mistake)
    fn verdict(&self) -> (String, String, Option<Frame>) {
        let v = self.judge(OpeningType::NeutralWin);
        assert_eq!((v.port, v.by, v.damage), (0, Some(1), 12.0));
        assert!(v.text.contains("Fox"), "{}", v.text);
        (v.class, v.subcategory.unwrap_or_default(), v.mistake_frame)
    }
}

fn is(class: &str, sub: &str, frame: impl Into<Option<Frame>>) -> (String, String, Option<Frame>) {
    (class.into(), sub.into(), frame.into())
}

#[test]
fn every_id_is_in_its_registry_once() {
    for (i, s) in SUBCATEGORIES.iter().enumerate() {
        assert!(CLASSES.iter().any(|c| c.0 == s.class), "{}", s.id);
        assert_eq!(SUBCATEGORIES.iter().position(|o| o.id == s.id), Some(i));
        assert_eq!(subcategory(s.id), Some(s));
    }
}

#[test]
fn a_trade_is_nobodys_mistake() {
    let v = scene(&[(FSMASH, 40), (HURT, 1)], &[(WAIT, 30), (JAB, 11)]).judge(OpeningType::Trade);
    assert_eq!((v.class.as_str(), v.event.as_deref()), (TRADE, Some("trade")));
    assert_eq!(v.confidence, Confidence::High);
}

#[test]
fn an_l_cancel_counts_when_it_would_have_saved_them() {
    // Fox's nair lands on 20 with 15 frames of lag, 7 with an L-cancel
    let hit_after = |lag: usize| {
        scene(
            &[(NAIR, 20), (NAIR_LANDING, lag), (HURT, 1)],
            &[(WAIT, 15 + lag), (JAB, 6)],
        )
        .missed(L_CANCEL, "early", 20)
    };
    assert_eq!(hit_after(10).verdict(), is(EXECUTION, "missed-l-cancel", 20));
    assert_eq!(
        hit_after(10).judge(OpeningType::NeutralWin).confidence,
        Confidence::High
    );
    // hit so early that an L-cancel wouldn't have helped: the move was the mistake
    assert_eq!(hit_after(5).verdict(), is(DECISION, "whiffed-move", 0));
}

#[test]
fn a_miss_that_cost_nothing_is_no_reason() {
    // the wavedash failed, but they were back on the ground long before the hit
    let s = scene(
        &[(WAIT, 10), (JUMP, 5), (WALK, 30), (HURT, 1)],
        &[(WAIT, 40), (JAB, 6)],
    )
    .missed(WAVEDASH, "jumpsquat", 10);
    assert_eq!(s.verdict(), is(OUTPLAYED, "beaten-in-neutral", None));
    let s = scene(&[(WAIT, 30), (JUMP, 5), (HURT, 1)], &[(WAIT, 30), (JAB, 6)]);
    assert_eq!(
        s.missed(WAVEDASH, "jumpsquat", 30).verdict(),
        is(EXECUTION, "failed-wavedash", 30)
    );
    // a full hop is no different from a short hop in its first frames
    for (up, sub) in [(5, "beaten-in-neutral"), (20, "failed-technique")] {
        let s = scene(&[(WAIT, 30), (JUMP, up), (HURT, 1)], &[(WAIT, 25 + up), (JAB, 6)]);
        assert_eq!(s.missed(HOP, "full-hop", 30).verdict().1, sub);
    }
}

#[test]
fn missed_techs() {
    for (miss, sub) in [("no-input", "missed-tech"), ("lockout", "tech-lockout")] {
        let s = scene(&[(WAIT, 10), (DOWN, 45), (HURT, 1)], &[(WAIT, 50), (JAB, 6)]);
        // (45 frames: more than the window, but they never got up)
        assert_eq!(s.missed(TECH_CHECK, miss, 10).verdict(), is(EXECUTION, sub, 10));
    }
}

#[test]
fn moves_that_hit_nothing_or_a_shield() {
    let whiff = |s: &Scene| s.verdict();
    let mut s = scene(
        &[(WAIT, 10), (FSMASH, 30), (HURT, 1)],
        &[(WAIT, 20), (SHIELD, 10), (JAB, 11)],
    );
    assert_eq!(whiff(&s), is(DECISION, "whiffed-move", 10));
    // the same with the shield hit on 22
    for i in 22..26 {
        s.change(i, 0, |p| p.hitlag = Some(4.0));
        s.change(i, 1, |p| {
            p.state = STUNNED;
            p.shield = 50.0;
        });
    }
    assert_eq!(s.verdict(), is(DECISION, "unsafe-on-shield", 10));
    // punished after the lag, by a move that started in it
    let s = scene(&[(FSMASH, 30), (WAIT, 3), (HURT, 1)], &[(WAIT, 28), (JAB, 6)]);
    assert_eq!(s.verdict(), is(DECISION, "whiffed-move", 0));
    // long over
    let s = scene(&[(FSMASH, 30), (WAIT, 40), (HURT, 1)], &[(WAIT, 65), (JAB, 6)]);
    assert_eq!(s.verdict(), is(OUTPLAYED, "beaten-in-neutral", None));
}

#[test]
fn shields_and_dodges() {
    let s = scene(
        &[(WAIT, 10), (SHIELD, 25), (GRABBED, 1)],
        &[(WAIT, 30), (0xd4, 6)],
    );
    let v = s.judge(OpeningType::NeutralWin);
    assert_eq!(v.subcategory.as_deref(), Some("held-shield"));
    assert_eq!((v.mistake_frame, v.confidence), (Some(10), Confidence::High));
    assert!(
        v.text.contains("grabbed after holding shield for 25 frames"),
        "{}",
        v.text
    );
    let s = scene(&[(WAIT, 10), (ROLL, 25), (HURT, 1)], &[(WAIT, 30), (JAB, 6)]);
    assert_eq!(s.verdict(), is(DECISION, "committal-option-read", 10));
}

#[test]
fn no_verdict_rather_than_a_wrong_one() {
    let whiff = scene(&[(WAIT, 10), (FSMASH, 30), (HURT, 1)], &[(WAIT, 35), (JAB, 6)]);
    let v = whiff.judge(OpeningType::CounterAttack);
    assert_eq!((v.class.as_str(), v.subcategory), (UNCLEAR, None));
    assert!(v.text.contains("forward smash that missed"), "{}", v.text);
    // free again when hit, but busy shortly before
    let s = scene(&[(ROLL, 30), (WAIT, 20), (HURT, 1)], &[(WAIT, 45), (JAB, 6)]);
    assert_eq!(s.verdict(), is(UNCLEAR, "", None));
}

#[test]
fn nothing_breaks_at_the_edges() {
    // hit on the first frame, and by somebody who isn't there
    let mut s = scene(&[(HURT, 1)], &[(JAB, 1)]);
    let empty = Inputs {
        game: &Game::default(),
        conversions: &[],
        events: &[],
        attempts: &[],
        choices: &[],
        openings: &[],
        quit: None,
        frame_data: None,
    };
    assert_eq!(analyze(&empty, &EventThresholds::default()), []);
    s.game.frames[0].players[1] = None;
    let x = Inputs {
        game: &s.game,
        ..empty
    };
    assert_eq!(analyze(&x, &EventThresholds::default()), []);
}

// ---- Real replays ----

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/fixtures")
        .join(name)
}

fn of(name: &str, data: Option<&FrameData>) -> Vec<Attribution> {
    let replay = svr_replay::read_frames(&fixture(name)).unwrap();
    analyze_replay(&replay, &EventThresholds::default(), data)
}

/// Checked by hand; what they say is the same with and without the disc.
#[test]
fn verdicts_on_the_fixtures() {
    let puff_falcon = of("ko-fd-puff-falcon-v3.20.slp", None);
    let at = |frame: Frame| {
        let v = puff_falcon.iter().find(|v| v.frame == frame).unwrap();
        (v.port, v.subcategory.as_deref().unwrap_or("-"), v.mistake_frame)
    };
    // Falcon's fair misses and Puff grabs him as he has landed
    assert_eq!(at(675), (1, "whiffed-move", Some(642)));
    // Puff's grab misses
    assert_eq!(at(1403), (0, "whiffed-move", Some(1376)));
    // R4's example: no L-cancel on the fair at 3825; Falcon's dair starts as an L-cancelled landing would have ended
    assert_eq!(at(3851), (0, "missed-l-cancel", Some(3825)));
    assert_eq!(at(2326), (0, "held-shield", Some(2312)));
    assert_eq!(at(4465), (0, "committal-option-read", Some(4426)));
    // two players quitting
    let quit = of("lras-fod-fox-puff-v3.19.0.slp", None);
    assert_eq!(quit.len(), 3);
    assert!(
        quit.iter()
            .all(|v| v.subcategory.as_deref() == Some("intentional"))
    );
    // broken files and doubles don't make it fall over
    assert_eq!(
        of("doubles-lras-v3.19.1.slp", None)
            .iter()
            .filter(|v| v.by.is_some())
            .count(),
        0
    );
}

/// The agreement R4 asks for: prints how the verdicts compare with the coach's labels, and once there are
/// enough of them holds the classes R4 calls reliable to its target.
#[test]
fn agreement_with_the_labels() {
    let text = std::fs::read_to_string(fixture("R4-labels.csv")).unwrap();
    let mut lines = text.lines().map(cells);
    let header = lines.next().unwrap();
    let col = |name: &str| header.iter().position(|h| h == name).unwrap();
    let (file, frame, defender, class) = (col("file"), col("frame"), col("defender"), col("class"));
    let mut files: BTreeMap<String, Vec<Attribution>> = BTreeMap::new();
    let data = svr_render3d::iso::GameFiles::from_env().map(|mut f| FrameData::load(&mut f).unwrap());
    // [label][verdict]
    let mut table: BTreeMap<(String, String), u32> = BTreeMap::new();
    let (mut rows, mut found) = (0, 0);
    for row in lines {
        rows += 1;
        let verdicts = files
            .entry(row[file].clone())
            .or_insert_with(|| of(&row[file], data.as_ref()));
        let f: Frame = row[frame].parse().unwrap();
        let port = row[defender][1..2].parse::<u8>().unwrap() - 1;
        let Some(v) = verdicts.iter().find(|v| v.frame == f && v.port == port) else {
            continue;
        };
        found += 1;
        if !row[class].is_empty() {
            *table.entry((row[class].clone(), v.class.clone())).or_default() += 1;
        }
    }
    assert_eq!(found, rows, "every row of the sheet has a verdict");
    for ((label, ours), n) in &table {
        println!("{label:>10} labelled, {ours:>10} here: {n}");
    }
    for (class, _) in &CLASSES[..2] {
        // (`unclear` is no decision, not a wrong one)
        let of_class = table.iter().filter(|((l, v), _)| l == class && v != UNCLEAR);
        let (right, all) = of_class.fold((0, 0), |(r, a), ((_, v), n)| {
            (r + if v == class { *n } else { 0 }, a + n)
        });
        if all >= 20 {
            assert!(right * 5 >= all * 4, "{class}: {right} of {all}");
        }
    }
}

/// One line of the sheet.
fn cells(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(String::new()),
            c => out.last_mut().unwrap().push(c),
        }
    }
    out
}
