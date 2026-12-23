use super::model::{ClassCount, counts};
use super::*;
use crate::viewer::sources::twod;
use std::path::PathBuf;
use svr_analysis::attribution::{Evidence, UNCLEAR};
use svr_core::settings::EventThresholds;

fn verdict(frame: Frame, port: u8, class: &str, sub: Option<&str>, mistake: Option<Frame>) -> Attribution {
    Attribution {
        event: Some("neutral-win".into()),
        frame,
        port,
        by: Some(1 - port),
        damage: 20.0,
        stock: false,
        class: class.into(),
        subcategory: sub.map(str::to_string),
        mistake_frame: mistake,
        evidence: mistake
            .map(|f| Evidence {
                frame: f + 2,
                note: "L pressed 9 frames early".into(),
            })
            .into_iter()
            .collect(),
        confidence: Confidence::High,
        text: format!("what happened at {frame}"),
    }
}

fn sample() -> TabAnalysis {
    let mut t = TabAnalysis::new(Vec::new());
    let found = GameAnalysis {
        verdicts: vec![
            verdict(100, 0, EXECUTION, Some("missed-l-cancel"), Some(80)),
            verdict(300, 1, DECISION, Some("whiffed-move"), Some(290)),
            verdict(500, 0, UNCLEAR, None, None),
            verdict(700, 0, EXECUTION, Some("missed-tech"), Some(690)),
            verdict(900, 0, OUTPLAYED, Some("beaten-in-neutral"), None),
        ],
        ..GameAnalysis::default()
    };
    let r = Request {
        path: PathBuf::new(),
        prefs: Prefs::default(),
    };
    t.state = State::Ready(r, Arc::new(found));
    t
}

fn frames(list: &[Judged]) -> Vec<Frame> {
    list.iter().map(|j| j.found.frame).collect()
}

type Row = (String, Vec<(Frame, Option<Frame>)>);

fn rows(t: &TabAnalysis) -> Vec<Row> {
    let players = [
        Track::new("stocks.p1", "P1 Roy"),
        Track::new("stocks.p2", "P2 Puff"),
    ];
    t.tracks(&players)
        .into_iter()
        .map(|t| (t.id, t.items.iter().map(|i| (i.start, i.end)).collect()))
        .collect()
}

#[test]
fn rows_run_from_the_mistake_to_the_hit_and_click_to_the_mistake() {
    let mut t = sample();
    assert_eq!(
        rows(&t),
        [
            ("mistakes.p1".into(), vec![(80, Some(100)), (690, Some(700))]),
            ("mistakes.p2".into(), vec![(290, Some(300))]),
        ]
    );
    let mut players = vec![
        Track::new("stocks.p1", "P1 Roy"),
        Track::new("stocks.p2", "P2 Puff"),
    ];
    let items = &t.tracks(&players)[0].items;
    assert_eq!(items[0].seek, Some(80), "where it began, not the hit");
    assert_eq!(items[0].color, color32(EXECUTION));
    let tip = items[0].tooltip.as_deref().unwrap();
    assert!(
        tip.contains("Missed L-cancel") && tip.contains("9 frames early"),
        "{tip}"
    );
    t.rows = false;
    assert!(rows(&t).is_empty());
    // Both rows are there before anything is found, so that nothing moves when it is.
    let ids = |t: &[Track]| -> Vec<String> { t.iter().map(|t| t.id.clone()).collect() };
    let empty = TabAnalysis::default();
    assert_eq!(ids(&empty.tracks(&players)), ["mistakes.p1", "mistakes.p2"]);
    players.push(Track::new("stocks.p3", "P3 Fox"));
    assert!(empty.tracks(&players).is_empty(), "games of two only");
}

#[test]
fn the_coachs_word_stands_and_can_be_taken_back() {
    let mut t = sample();
    let key = t.tracks_key();
    t.confirm((100, 0));
    t.change((300, 1), EXECUTION, Some("wrong-input"));
    t.dismiss((700, 0));
    t.change((500, 0), DECISION, Some("other-decision"));
    assert_ne!(t.tracks_key(), key, "the rows are made again");
    let status =
        |t: &TabAnalysis| -> Vec<Option<ReviewStatus>> { t.judged().iter().map(|j| j.review).collect() };
    use ReviewStatus::*;
    assert_eq!(
        status(&t),
        [
            Some(Confirmed),
            Some(Changed),
            Some(Changed),
            Some(Dismissed),
            None
        ]
    );
    // An unclear one the coach settled is a mistake now; the dismissed one isn't.
    assert_eq!(
        rows(&t),
        [
            ("mistakes.p1".into(), vec![(80, Some(100)), (500, None)]),
            ("mistakes.p2".into(), vec![(290, Some(300))]),
        ]
    );
    let judged = t.judged();
    assert_eq!(judged[1].name(), "Wrong input");
    let text = describe(&judged[1]);
    assert!(text.contains("found: Whiffed move"), "{text}");
    let total = |c: &str| -> Vec<u32> {
        let all: Vec<ClassCount> = counts(&judged, &[0, 1]);
        all.into_iter().find(|x| x.class == c).unwrap().total
    };
    assert_eq!(total(EXECUTION), [1, 1]);
    assert_eq!(total(DECISION), [1, 0]);
    assert_eq!(total(UNCLEAR), [0, 0]);

    // Changing it back to what was found is confirming it; undoing leaves no review.
    t.change((300, 1), DECISION, Some("whiffed-move"));
    assert_eq!(status(&t)[1], Some(Confirmed));
    t.reset((300, 1));
    t.reset((700, 0));
    assert_eq!(status(&t)[1], None);
    assert_eq!(t.reviews().len(), 2);
    // Dismissing a changed one keeps what it was changed to.
    t.dismiss((500, 0));
    assert_eq!(t.judged()[2].class, DECISION);
}

#[test]
fn reviews_outlive_other_verdicts() {
    let mut t = sample();
    t.dismiss((100, 0));
    t.change((300, 1), EXECUTION, None);
    let mut reviews = t.reviews().to_vec();
    reviews.push(VerdictReview {
        frame: 5000,
        port: 0,
        status: ReviewStatus::Confirmed,
        class: "from-the-future".into(),
        subcategory: Some("who-knows".into()),
    });
    // Opened again, with rules that say something else about the second punish.
    let mut again = TabAnalysis::new(reviews.clone());
    let State::Ready(r, a) = sample().state else {
        unreachable!()
    };
    let mut other = (*a).clone();
    other.verdicts[1].class = UNCLEAR.into();
    other.verdicts[1].subcategory = None;
    again.state = State::Ready(r, Arc::new(other));
    let judged = again.judged();
    assert!(judged[0].dismissed());
    assert_eq!((judged[1].class, judged[1].subcategory), (EXECUTION, None));
    assert_eq!(judged[1].name(), "Execution");
    assert_eq!(
        again.reviews(),
        reviews,
        "one of a punish that isn't found is kept"
    );
}

#[test]
fn the_list_filters_and_steps() {
    let mut t = sample();
    assert_eq!(frames(&t.listed()), [100, 300, 700], "mistakes");
    t.filter.port = Some(0);
    assert_eq!(frames(&t.listed()), [100, 700]);
    t.filter.which = Which::Class(OUTPLAYED);
    assert_eq!(frames(&t.listed()), [900]);
    t.filter = Filter::default();
    let to = |t: &TabAnalysis, f, at| t.step(f, at).map(|j| j.found.frame);
    assert_eq!(to(&t, true, 200), Some(300), "from the playhead");
    assert_eq!(to(&t, false, 200), Some(100));
    t.selected = Some((300, 1));
    assert_eq!(to(&t, true, 0), Some(700), "from the opened one");
    assert_eq!(to(&t, false, 0), Some(100));
    // The opened one stays in the list when it no longer fits; the next step leaves it behind.
    t.filter.open = true;
    t.dismiss((300, 1));
    assert_eq!(frames(&t.listed()), [100, 300, 700]);
    assert_eq!(to(&t, true, 0), Some(700));
    t.selected = Some((700, 0));
    assert_eq!(frames(&t.listed()), [100, 700]);
    assert_eq!(to(&t, true, 0), None);
    assert_eq!(t.progress(), (1, 3));
}

#[test]
fn markers_have_the_evidence() {
    let t = sample();
    let judged = t.judged();
    let m = marker_for(&judged[0], true);
    assert_eq!((m.frame, m.label.as_str()), (80, "P1: Missed L-cancel"));
    assert_eq!(m.color, color(EXECUTION));
    assert!(!m.actions.is_empty(), "it pauses");
    let note = m.note.unwrap();
    assert!(note.contains("9 frames early"), "{note}");
    assert_eq!(
        marker_for(&judged[4], false).frame,
        900,
        "no start known: the hit"
    );
}

#[test]
fn the_evidence_shows_from_the_mistake_to_the_hit() {
    let t = sample();
    let judged = t.judged();
    let at = |f, chosen| evidence::active(&judged, chosen, f).map(|j| j.found.frame);
    assert_eq!(at(79, None), None);
    assert_eq!(at(80, None), Some(100));
    assert_eq!(at(100, None), Some(100));
    assert_eq!(at(101, None), None);
    assert_eq!(at(900, None), None, "not a mistake");
    assert_eq!(at(900, Some((900, 0))), Some(900), "unless it's the opened one");
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/fixtures")
        .join(name)
}

#[test]
fn a_real_game() {
    let path = fixture("ko-fd-puff-falcon-v3.20.slp");
    let replay = svr_replay::read_frames(&path).unwrap();
    let a = service::analyse_replay(&replay, &Prefs::default()).unwrap();
    assert_eq!(a.no_frame_data, None);
    assert_eq!(
        a.verdicts,
        svr_analysis::attribution::analyze_replay(&replay, &EventThresholds::default(), None),
        "9.2's own"
    );
    assert_eq!(a.players.iter().map(|p| p.port).collect::<Vec<_>>().len(), 2);
    let punished: u32 = a.players.iter().map(|p| p.punishes).sum();
    assert!(punished > 10, "{punished}");
    for p in &a.players {
        assert!(p.kills <= p.punishes && p.damage > 0.0, "{p:?}");
        for h in &p.habits {
            assert!(h.count <= h.total && h.punished <= h.count, "{h:?}");
        }
    }

    // A disc that can't be read costs the frame data only.
    let prefs = Prefs {
        iso: Some(fixture("no-such-disc.iso")),
        ..Prefs::default()
    };
    let b = service::analyse_replay(&replay, &prefs).unwrap();
    assert!(b.no_frame_data.is_some());
    assert_eq!(b.verdicts, a.verdicts);
}

/// The controller on the card is the replay's: somebody presses every button in a game.
#[test]
fn the_controllers_inputs_are_read() {
    let l = twod::load(&fixture("ko-fd-puff-falcon-v3.20.slp")).unwrap();
    let mut held = 0;
    let (mut trigger, mut stick) = (0.0_f32, 0.0_f32);
    for t in &l.game.players {
        for s in (0..t.len()).filter_map(|i| t.at(i)) {
            held |= s.buttons;
            trigger = trigger.max(s.triggers[0]).max(s.triggers[1]);
            stick = stick.max(s.cstick[0].abs());
        }
    }
    let of = |name: &str| evidence::BUTTONS.iter().find(|b| b.0 == name).unwrap().1;
    for name in ["A", "B"] {
        assert!(held & of(name) != 0, "{name} is never held");
    }
    assert!(held & (of("X") | of("Y")) != 0, "nobody jumps");
    assert!(
        trigger > 0.0 && trigger <= 1.0 && stick <= 1.0,
        "{trigger} {stick}"
    );
}
