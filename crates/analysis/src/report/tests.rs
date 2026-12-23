use super::*;
use crate::attribution::{Attribution, Confidence, DECISION, EXECUTION};
use crate::execution::{ACCIDENTAL, Attempt, L_CANCEL};
use crate::habits::{Choice, LEDGE};
use crate::punish_quality::{Benchmark, ConversionQuality};
use crate::stats::Game;
use std::path::PathBuf;
use svr_core::settings::EventThresholds;
use svr_core::types::{ReviewStatus, VerdictReview};

fn attempt(check: &str, frame: Frame, miss: Option<&str>) -> Attempt {
    Attempt {
        check: check.into(),
        port: 0,
        frame,
        frame_end: None,
        success: miss.is_none(),
        miss: miss.map(str::to_string),
        off_by: None,
        input_frame: None,
        confident: true,
        text: format!("{check} at {frame}"),
        data: serde_json::Map::new(),
    }
}

fn verdict(frame: Frame, class: &str, sub: &str) -> Attribution {
    Attribution {
        event: None,
        frame,
        port: 0,
        by: Some(1),
        damage: 10.0,
        stock: false,
        class: class.into(),
        subcategory: Some(sub.into()),
        mistake_frame: Some(frame - 10),
        evidence: Vec::new(),
        confidence: Confidence::High,
        text: format!("{sub} at {frame}"),
    }
}

fn punish(frame: Frame, damage: f64, expected: Option<f64>, kill: bool) -> ConversionQuality {
    ConversionQuality {
        frame,
        attacker: 0,
        defender: 1,
        start_percent: 20.0,
        damage,
        hits: 2,
        kill,
        expected,
        samples: 9,
    }
}

/// Game `n` of the student's.
fn game(n: i64) -> GameFacts {
    GameFacts {
        info: GameInfo {
            path: format!("{n}.slp").into(),
            played_at_ms: n,
            label: format!("game {n}"),
            port: 0,
            won: Some(n % 2 == 0),
        },
        ..GameFacts::default()
    }
}

fn section<'a>(r: &'a Report, title: &str) -> &'a Section {
    r.sections
        .iter()
        .find(|s| s.title == title)
        .unwrap_or_else(|| panic!("no {title}"))
}

fn row<'a>(s: &'a Section, name: &str) -> &'a Row {
    s.rows
        .iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no {name}: {:?}", s.rows))
}

/// Every row has as many cells as there are columns, and moments in games that exist.
fn well_formed(r: &Report) {
    for s in &r.sections {
        assert!(!s.rows.is_empty(), "{} is empty", s.title);
        assert!(!s.rows[0].part, "{} begins with a part", s.title);
        for row in &s.rows {
            assert_eq!(row.cells.len(), s.columns.len(), "{}: {}", s.title, row.name);
            assert!(
                !row.moments.is_empty(),
                "{}: {} has no example",
                s.title,
                row.name
            );
            assert!(row.moments.iter().all(|m| m.game < r.games.len()));
            let order = |m: &Moment| (m.game, m.frame);
            assert!(row.moments.is_sorted_by_key(order), "{}", row.name);
        }
    }
    for t in &r.trends {
        assert_eq!(t.points.len(), r.games.len(), "{}", t.name);
    }
}

#[test]
fn adds_up_games_in_the_order_they_were_played() {
    let mut a = game(1);
    a.verdicts = vec![
        verdict(500, EXECUTION, "missed-l-cancel"),
        verdict(900, DECISION, "whiffed-move"),
    ];
    a.attempts = vec![
        attempt(L_CANCEL, 100, None),
        attempt(L_CANCEL, 490, Some("no-input")),
        attempt(ACCIDENTAL, 700, Some("self-destruct")),
    ];
    let mut b = game(2);
    b.verdicts = vec![verdict(300, EXECUTION, "missed-l-cancel")];
    b.attempts = vec![attempt(L_CANCEL, 290, Some("early")), attempt(L_CANCEL, 50, None)];
    let r = build(vec![b, a], 0);
    well_formed(&r);
    let labels: Vec<_> = r.games.iter().map(|g| g.label.as_str()).collect();
    assert_eq!(labels, ["game 1", "game 2"]);
    assert_eq!(row(section(&r, "Games"), "Won").cells, ["1", "50%"]);

    let why = section(&r, "Why they were punished");
    let missed = row(why, "Missed L-cancel");
    assert!(missed.part);
    assert_eq!(missed.cells, ["2", "1.0", "–"], "too few games to compare");
    let at: Vec<_> = missed.moments.iter().map(|m| (m.game, m.frame)).collect();
    assert_eq!(at, [(0, 490), (1, 290)], "where each began");
    assert_eq!(row(why, "Execution").cells[0], "2");

    let technique = section(&r, "Technique");
    let cancels = row(technique, "L-cancel");
    assert_eq!(cancels.cells[..2], ["50%", "2 of 4"]);
    assert_eq!(cancels.moments.len(), 2, "the misses");
    assert_eq!(row(technique, "No input").cells[..2], ["25%", "1"]);
    assert_eq!(row(technique, "Accidental action").cells[..2], ["–", "1"]);
}

#[test]
fn compares_the_earlier_with_the_later_games() {
    let games = |n: i64| -> Vec<GameFacts> {
        (0..n)
            .map(|i| {
                let mut g = game(i);
                let good = i >= n / 2;
                g.attempts = vec![attempt(L_CANCEL, 10, (!good).then_some("early"))];
                g.conversions = vec![punish(10, if good { 30.0 } else { 10.0 }, Some(20.0), good)];
                if !good {
                    g.verdicts = vec![verdict(500, DECISION, "held-shield")];
                }
                g
            })
            .collect()
    };
    let r = build(games(8), 40);
    well_formed(&r);
    assert_eq!(row(section(&r, "Technique"), "L-cancel").cells[2], "0% to 100%");
    let why = section(&r, "Why they were punished");
    assert_eq!(row(why, "Held shield too long").cells, ["4", "0.5", "1.0 to 0.0"]);
    let punishes = section(&r, "Punishes");
    assert_eq!(
        row(punishes, "Damage per punish").cells,
        ["20%", "8 punishes", "10% to 30%"]
    );
    let usual = row(punishes, "Compared with the usual");
    assert_eq!(usual.cells, ["+0%", "8 compared, 40 other games", "-50% to +50%"]);
    assert_eq!(usual.moments.len(), 4, "those that got less");
    assert_eq!(row(punishes, "Punishes per stock taken").cells[0], "2.0");

    let few = build(games(MIN_TREND_GAMES as i64 - 1), 0);
    assert_eq!(row(section(&few, "Technique"), "L-cancel").cells[2], "–");
}

#[test]
fn habits_are_tables_over_all_games() {
    let choice = |frame, option: &str, punished: bool| Choice {
        situation: LEDGE.into(),
        port: 0,
        frame,
        option: option.into(),
        punished_by: punished.then_some(1),
        punished_at: punished.then_some(frame + 20),
    };
    let mut a = game(1);
    a.choices = vec![choice(10, "roll", true), choice(600, "roll", false)];
    let mut b = game(2);
    b.choices = vec![choice(10, "roll", true), choice(50, "drop-jump", false)];
    let r = build(vec![a, b], 0);
    well_formed(&r);
    let habits = section(&r, "Habits");
    assert_eq!(row(habits, "Ledge option").cells, ["", "4", "2"]);
    assert_eq!(row(habits, "Roll").cells, ["75%", "3", "2"]);
    assert_eq!(row(habits, "Drop jump").cells, ["25%", "1", "–"]);
}

#[test]
fn no_games_is_an_empty_report() {
    let r = build(Vec::new(), 0);
    assert!(r.games.is_empty() && r.sections.is_empty());
}

fn fixture(name: &str) -> svr_replay::Replay {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures");
    svr_replay::read_frames(&dir.join(name)).unwrap()
}

#[test]
fn a_real_game_seen_from_both_sides_and_with_the_coachs_word() {
    let replay = fixture("ko-fd-puff-falcon-v3.20.slp");
    let settings = EventThresholds::default();
    let of = |port, reviews: &[VerdictReview]| {
        let info = GameInfo {
            port,
            ..GameInfo::default()
        };
        facts(info, &replay, &settings, None, &Benchmark::default(), reviews).unwrap()
    };
    let (puff, falcon) = (of(0, &[]), of(1, &[]));
    for (f, port) in [(&puff, 0), (&falcon, 1)] {
        assert!(f.verdicts.iter().all(|v| v.port == port));
        assert!(f.attempts.iter().all(|a| a.port == port));
        assert!(f.conversions.iter().all(|c| c.attacker == port));
        let r = build(vec![f.clone()], 0);
        well_formed(&r);
        assert!(r.sections.len() >= 6, "{:?}", r.sections.len());
    }
    assert!(
        falcon.conversions.len() > puff.conversions.len(),
        "Falcon won this one"
    );

    // 3851: Puff missed an L-cancel (R4's own example). The coach saw it otherwise, and dismissed another.
    let missed = puff.verdicts.iter().find(|v| v.frame == 3851).unwrap();
    assert_eq!(missed.subcategory.as_deref(), Some("missed-l-cancel"));
    let review = |frame, status, class: &str| VerdictReview {
        frame,
        port: 0,
        status,
        class: class.into(),
        subcategory: None,
    };
    let reviews = [
        review(3851, ReviewStatus::Changed, DECISION),
        review(1403, ReviewStatus::Dismissed, DECISION),
    ];
    let again = of(0, &reviews);
    assert_eq!(again.verdicts.len(), puff.verdicts.len() - 1);
    let changed = again.verdicts.iter().find(|v| v.frame == 3851).unwrap();
    assert_eq!((changed.class.as_str(), &changed.subcategory), (DECISION, &None));
}

#[test]
fn only_games_of_two() {
    let replay = fixture("doubles-lras-v3.19.1.slp");
    let settings = EventThresholds::default();
    let r = facts(
        GameInfo::default(),
        &replay,
        &settings,
        None,
        &Benchmark::default(),
        &[],
    );
    assert!(r.is_err());
}

#[test]
fn benchmarks_of_two_threads_are_the_one_of_both() {
    let games = [
        "ko-fd-puff-falcon-v3.20.slp",
        "ko-ps-roy-puff-v3.19.1.slp",
        "ko-fd-puff-falcon-v3.20.slp",
    ]
    .map(|n| Game::from_replay(&fixture(n)));
    let add = |b: &mut Benchmark, g: &Game| b.add(g, &crate::stats::compute(g));
    let mut all = Benchmark::default();
    let mut merged = Benchmark::default();
    for g in &games {
        add(&mut all, g);
        let mut one = Benchmark::default();
        add(&mut one, g);
        merged.merge(one);
    }
    assert_eq!(merged, all);
}
