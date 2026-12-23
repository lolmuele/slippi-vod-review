//! Hand-built games for the rules, verdicts on the fixtures that were checked by hand, and the agreement with the
//! coach's labels (R4 §7) once there are any.

use super::*;
use crate::execution::{HOP, L_CANCEL, SHIELD_DROP, TECH as TECH_CHECK, WAVEDASH};
use crate::neutral::Side;
use crate::stats::{Combo, GameFrame, Player, PlayerFrame, Post};
use std::collections::BTreeMap;
use std::path::Path;

const WAIT: u16 = 0x0e;
const WALK: u16 = 0x0f;
const DASH: u16 = 0x14;
const JUMPSQUAT: u16 = 0x18;
const SPECIAL_LANDING: u16 = 0x2b;
const SPOT_DODGE: u16 = 0xeb;
const AIR_DODGE: u16 = 0xec;
const SPECIAL: u16 = 0x155;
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
    data: Option<FrameData>,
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
        data: None,
        hit,
    }
}

impl Scene {
    fn change(&mut self, i: usize, port: usize, f: impl FnOnce(&mut Post)) {
        f(&mut self.game.frames[i].players[port].as_mut().unwrap().post);
    }

    /// With Fox's forward smash hitting on 12-21 and Falcon's jab on 3-8.
    fn with_disc(mut self) -> Scene {
        self.data = Some(FrameData::made_up(&[(1, FSMASH, 12, 21), (2, JAB, 3, 8)]));
        self
    }

    fn opening(mut self, class: &str) -> Scene {
        let side = Side {
            position: String::new(),
            airborne: false,
        };
        self.openings.push(Opening {
            frame: self.hit as Frame,
            attacker: 1,
            defender: 0,
            trade: false,
            class: class.into(),
            detail: None,
            first_move: String::new(),
            hits: 1,
            damage: 12.0,
            kill: false,
            attacker_side: side.clone(),
            defender_side: side,
            reset: String::new(),
        });
        self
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
            frame_data: self.data.as_ref(),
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

// The next ones come from the owner's reviews (R4 §7).

#[test]
fn a_whiff_is_punished_after_it_missed() {
    // the jab starts 5 frames into the smash, which hits from frame 12 on: nobody had seen it miss
    let early = [(WAIT, 15), (JAB, 16)];
    let late = [(WAIT, 25), (JAB, 6)];
    let punished = [(WAIT, 10), (FSMASH, 20), (HURT, 1)];
    let s = scene(&punished, &early).with_disc();
    assert_eq!(s.verdict(), is(OUTPLAYED, "beaten-in-neutral", None));
    let s = scene(&punished, &late).with_disc();
    assert_eq!(s.verdict(), is(DECISION, "whiffed-move", 10));
    // without the disc nobody knows when it hits
    assert_eq!(
        scene(&punished, &early).verdict(),
        is(DECISION, "whiffed-move", 10)
    );
}

#[test]
fn projectiles_hit_whoever_is_in_the_way() {
    let other = [(SPECIAL, 20), (WAIT, 21)];
    let hit_in = |smash: usize| {
        scene(&[(WAIT, 40 - smash), (FSMASH, smash), (HURT, 1)], &other)
            .with_disc()
            .opening("projectile")
    };
    assert_eq!(hit_in(3).verdict(), is(OUTPLAYED, "projectile", None));
    assert_eq!(hit_in(0).verdict(), is(OUTPLAYED, "projectile", None));
    // in the lag of a move that had missed
    assert_ne!(hit_in(30).verdict().1, "projectile");
}

#[test]
fn leaving_the_shield_too_late_is_holding_it() {
    let other = [(WAIT, 34), (JAB, 7)];
    let caught = |out: u16, n: usize| scene(&[(WAIT, 10), (SHIELD, 30 - n), (out, n), (HURT, 1)], &other);
    for (out, n) in [(ROLL, 1), (JUMPSQUAT, 3)] {
        let s = caught(out, n);
        assert_eq!(s.verdict(), is(DECISION, "held-shield", 10));
        let text = s.judge(OpeningType::NeutralWin).text;
        assert!(text.contains("was caught leaving the shield"), "{text}");
    }
    // rolled before the opponent moved: that is what they were ready for
    assert_eq!(
        caught(ROLL, 15).verdict(),
        is(DECISION, "committal-option-read", 25)
    );
    // a shield that only came up when the attack was on its way
    let s = scene(&[(WAIT, 39), (SHIELD, 1), (HURT, 1)], &other);
    assert_ne!(s.verdict().1, "held-shield");
}

#[test]
fn a_wavedash_that_worked_is_movement() {
    let runs = [
        (WAIT, 10),
        (JUMPSQUAT, 3),
        (AIR_DODGE, 1),
        (SPECIAL_LANDING, 10),
        (WAIT, 6),
        (HURT, 1),
    ];
    let mut s = scene(&runs, &[(WAIT, 20), (JAB, 11)]).missed(WAVEDASH, "", 14);
    s.attempts[0].success = true;
    s.attempts[0].input_frame = Some(13);
    s.attempts[0].frame_end = Some(23);
    assert_eq!(s.verdict(), is(OUTPLAYED, "beaten-in-neutral", None));
    // the same without a wavedash: an air dodge the opponent waited for
    s.attempts.clear();
    assert_eq!(s.verdict(), is(DECISION, "committal-option-read", 13));
}

#[test]
fn a_failed_wavedash_costs_until_they_can_act_again() {
    let dodged = |n: usize, free: usize, jab: usize| {
        let punished = [
            (WAIT, 10),
            (AIR_DODGE, n),
            (SPECIAL_LANDING, 10),
            (WAIT, free),
            (HURT, 1),
        ];
        scene(&punished, &[(WAIT, 21 + n + free - jab), (JAB, jab)]).missed(WAVEDASH, "air", 10)
    };
    // longer ago than the window, but still in its landing
    assert_eq!(dodged(40, 0, 6).verdict(), is(EXECUTION, "failed-wavedash", 10));
    // out of it, but the opponent went for its landing
    assert_eq!(dodged(40, 3, 8).verdict(), is(EXECUTION, "failed-wavedash", 10));
    // the opponent moved after it was over
    assert_ne!(dodged(40, 8, 6).verdict().1, "failed-wavedash");
    // hit at once: a clean one would have been hit as well
    let s = scene(&[(WAIT, 30), (AIR_DODGE, 1), (HURT, 1)], &[(WAIT, 26), (JAB, 6)]);
    assert_ne!(s.missed(WAVEDASH, "air", 30).verdict().0, EXECUTION);
}

#[test]
fn a_spot_dodge_for_a_shield_drop_counts_when_the_opponent_went_for_it() {
    let punished = [(SHIELD, 10), (SPOT_DODGE, 32), (SHIELD, 1), (HURT, 1)];
    let s = scene(&punished, &[(WAIT, 36), (JAB, 8)]).missed(SHIELD_DROP, "spot-dodge", 10);
    assert_eq!(s.verdict(), is(EXECUTION, "failed-technique", 10));
}

#[test]
fn only_who_chose_to_go_there_ran_into_it() {
    // Falcon's jab hits from its frame 3, for 5 frames when Fox gets there
    let ran = |dash: usize| {
        let mut s = scene(
            &[(WAIT, 40 - dash), (DASH, dash), (HURT, 1)],
            &[(WAIT, 33), (JAB, 8)],
        )
        .with_disc();
        for i in 0..=s.hit {
            s.change(i, 1, |p| p.x = 40.0);
            s.change(i, 0, |p| p.x = i as f32);
        }
        s.verdict()
    };
    assert_eq!(ran(3).1, "ran-into-hitbox");
    assert_eq!(ran(12), is(OUTPLAYED, "beaten-in-neutral", None));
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
