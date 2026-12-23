use super::*;
use crate::library::browser::model::tests::{player, row, summary};
use crate::library::browser::model::{Filter, Sort, build_view};
use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
use jiff::tz::TimeZone;
use std::time::{Duration, Instant};
use worker::{Progress, make};

const FOX: u8 = 2;
const MARTH: u8 = 9;
const PUFF: u8 = 15;

fn rows() -> Vec<LibraryRow> {
    let game = |path: &str, date: i64, a: (u8, &str), b: (u8, &str), won: u8| {
        let players = vec![player(0, a.0, Some(a.1)), player(1, b.0, Some(b.1))];
        let mut s = summary(players, vec![won], Some(2));
        s.played_at_ms = Some(date);
        row(path, s)
    };
    let mut teams = summary(
        vec![player(0, FOX, Some("STU#1")), player(1, MARTH, Some("OPP#2"))],
        vec![],
        None,
    );
    teams.is_teams = true;
    vec![
        game("old.slp", 1_000, (FOX, "STU#1"), (MARTH, "OPP#2"), 0),
        game("new.slp", 9_000, (MARTH, "OPP#2"), (FOX, "STU#1"), 0),
        game("same-matchup.slp", 5_000, (MARTH, "AAA#1"), (FOX, "BBB#2"), 0),
        game("other-matchup.slp", 6_000, (PUFF, "AAA#1"), (FOX, "BBB#2"), 0),
        row("teams.slp", teams),
    ]
}

fn view(rows: &[LibraryRow], who: &str) -> Vec<ViewItem> {
    let filter = Filter {
        player: who.into(),
        ..Filter::default()
    };
    build_view(rows, &filter.compile(&TimeZone::UTC).0, Sort::default())
}

#[test]
fn picks_the_listed_games_of_the_player_and_others_to_compare_with() {
    let rows = rows();
    let j = job(&rows, &view(&rows, "stu#1"), " stu#1 ").unwrap();
    assert!(j.player.contains("STU#1"), "{}", j.player);
    let picked: Vec<_> = j
        .games
        .iter()
        .map(|g| (g.path.to_str().unwrap(), g.port, g.won))
        .collect();
    assert_eq!(picked, [("new.slp", 1, Some(false)), ("old.slp", 0, Some(true))]);
    let label = &j.games[0].label;
    assert!(
        label.contains("Fox vs Marth") && label.contains("OPP#2"),
        "{label}"
    );
    assert_eq!(j.compare, [PathBuf::from("same-matchup.slp")]);

    assert!(job(&rows, &view(&rows, ""), "").is_err(), "nobody chosen");
    assert!(job(&rows, &view(&rows, "nobody"), "nobody").is_err());
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/fixtures")
        .join(name)
}

fn real_job() -> Job {
    let game = |name: &str, port, n: i64| GameInfo {
        path: fixture(name),
        port,
        played_at_ms: n,
        label: format!("<b>game {n}</b>"),
        won: Some(true),
    };
    Job {
        player: "Stu & <i>co</i>".into(),
        games: vec![
            game("ko-fd-puff-falcon-v3.20.slp", 0, 1),
            game("ko-ps-roy-puff-v3.19.1.slp", 1, 2),
            game("timeout-dl-puff-ditto-v3.19.1.slp", 0, 3),
            game("doubles-lras-v3.19.1.slp", 0, 4),
            game("gone.slp", 0, 5),
        ],
        compare: vec![
            fixture("ko-fd-puff-falcon-v3.20.slp"),
            fixture("ko-ps-roy-puff-v3.19.1.slp"),
        ],
        left_out: 0,
    }
}

fn made() -> Finished {
    make(real_job(), &Extras::default(), &Progress::default(), &|| {}).unwrap()
}

#[test]
fn games_that_cant_be_used_are_named_and_the_rest_reported() {
    let f = made();
    assert_eq!(f.report.games.len(), 3);
    assert_eq!(f.skipped.len(), 2, "{:?}", f.skipped);
    assert_eq!(f.report.compared_with, 2);
}

#[test]
fn cancelling_stops_it() {
    let p = Progress::default();
    p.cancel();
    assert!(make(real_job(), &Extras::default(), &p, &|| {}).is_none());
}

/// Writes a page to look at: `SVR_REPORT_PAGE=/tmp/x.html cargo test -p app the_page_stands_alone`.
#[test]
fn the_page_stands_alone_and_shows_names_as_text() {
    let f = made();
    let page = page::page(&f);
    if let Some(to) = std::env::var_os("SVR_REPORT_PAGE") {
        std::fs::write(to, &page).unwrap();
    }
    assert!(page.starts_with("<!DOCTYPE html>") && page.ends_with("</html>\n"));
    assert!(page.contains("Stu &amp; &lt;i&gt;co&lt;/i&gt;"));
    assert!(!page.contains("<i>") && !page.contains("<b>"));
    assert!(
        !page.contains("http") && !page.contains("src="),
        "nothing to load"
    );
    let dir = fixture("");
    assert!(!page.contains(dir.to_str().unwrap()), "no paths of this computer");
    for s in &f.report.sections {
        assert!(page.contains(s.title), "{}", s.title);
    }
    assert_eq!(
        page.matches("<details>").count(),
        page.matches("</details>").count()
    );
    assert!(page.contains("<polyline"), "three games make a chart");
}

#[test]
fn a_trend_needs_three_games_and_averages_the_last_five() {
    let t = |points: Vec<Option<f64>>| svr_analysis::report::Trend {
        name: "x",
        unit: "%",
        points,
    };
    assert!(trend::Plot::new(&t(vec![Some(1.0), None, Some(2.0)])).is_none());
    let mut points = vec![Some(100.0); 3];
    points.push(None);
    points.extend([Some(0.0); 5]);
    let p = trend::Plot::new(&t(points)).unwrap();
    assert_eq!(p.dots.len(), 8);
    assert_eq!(p.dots[3].game, 4, "the game without a value has no dot");
    assert_eq!(p.last, "0%");
    assert_eq!(p.line[2], (0.25, 1.0));
    let all_zero = trend::Plot::new(&t(vec![Some(0.0); 3])).unwrap();
    assert!(all_zero.line.iter().all(|p| p.1 == 0.0));
}

/// (the fonts have no arrows, for one)
#[test]
fn the_fonts_have_every_character_of_it() {
    let report = made().report;
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(RawInput::default(), |_| {});
    out.textures_delta.clear();
    let font = FontId::proportional(14.0);
    let check = |t: &str| assert!(ctx.fonts_mut(|f| f.has_glyphs(&font, t)), "{t}");
    for s in &report.sections {
        check(s.title);
        check(s.about);
        s.columns.iter().for_each(|c| check(c));
        for r in &s.rows {
            check(&r.name);
            r.cells.iter().for_each(|c| check(c));
            r.moments.iter().for_each(|m| check(&m.text));
        }
    }
}

struct Harness {
    ctx: egui::Context,
    view: ReportView,
    time: f64,
}

impl Harness {
    fn frame(&mut self, events: Vec<Event>) -> Option<ReportAction> {
        self.time += 1.0 / 60.0;
        let raw = RawInput {
            time: Some(self.time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 6000.0))),
            events,
            ..Default::default()
        };
        let mut action = None;
        let mut out = self.ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| action = self.view.show(ui).or(action.take()));
        });
        out.textures_delta.clear();
        action
    }

    fn click(&mut self, at: Pos2) -> Option<ReportAction> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        let out = self.frame(vec![button(false)]);
        self.time += 1.0;
        self.frame(Vec::new());
        out
    }
}

/// The step's "done when": made in the background, and every row opens its examples.
#[test]
fn every_row_opens_its_examples() {
    let ctx = egui::Context::default();
    let mut h = Harness {
        view: ReportView::default(),
        ctx: ctx.clone(),
        time: 0.0,
    };
    assert!(!h.view.is_open());
    h.view.start(&ctx, real_job(), Extras::default());
    let start = Instant::now();
    while h.view.finished().is_none() {
        assert!(h.view.is_open() && start.elapsed() < Duration::from_secs(60));
        h.frame(Vec::new());
        std::thread::sleep(Duration::from_millis(5));
    }
    h.frame(Vec::new());
    let report = h.view.finished().unwrap().report.clone();
    let mut opened = 0;
    for (i, s) in report.sections.iter().enumerate() {
        for (j, row) in s.rows.iter().enumerate() {
            let at = h.ctx.read_response(row_id(i, j)).expect("the row").rect;
            assert_eq!(h.click(at.left_center() + vec2(40.0, 0.0)), None);
            let newest = row.moments.last().unwrap();
            let rect: Rect = h.ctx.data(|d| d.get_temp(moment_id(0))).expect("an example");
            let expected = ReportAction::Open {
                path: report.games[newest.game].path.clone(),
                frame: newest.frame,
            };
            let got = h.click(rect.left_center() + vec2(20.0, 0.0));
            assert_eq!(got, Some(expected), "{}: {}", s.title, row.name);
            opened += 1;
        }
    }
    assert!(opened > 30, "{opened}");
}
