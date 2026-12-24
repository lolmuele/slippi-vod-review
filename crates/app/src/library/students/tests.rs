use super::*;
use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
use jiff::tz::TimeZone;
use std::path::Path;
use svr_core::msg::IndexEvent;
use svr_core::session::{self, SCHEMA_VERSION, SessionFile};
use svr_core::types::{ReplayRef, ViewState, ViewerTabState};
use svr_indexer::read_entry;
use svr_indexer::walk::FoundReplay;

const GAMES: [&str; 3] = [
    "ko-fd-puff-falcon-v3.20.slp",
    "ko-ps-roy-puff-v3.19.1.slp",
    "lras-fod-fox-puff-v3.19.0.slp",
];

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/fixtures")
        .join(name)
}

fn library() -> Library {
    let mut lib = Library::new(TimeZone::UTC, None);
    let entries = GAMES.map(|g| {
        read_entry(&FoundReplay {
            path: fixture(g),
            size: std::fs::metadata(fixture(g)).unwrap().len(),
            mtime_ms: 0,
        })
    });
    lib.apply(IndexEvent::Reset(entries.to_vec()));
    lib
}

/// A connect code in the first game (and maybe others), and that player's name.
fn somebody(lib: &Library) -> (String, String) {
    let label = &lib.rows()[0].players[0].label;
    let (name, code) = label.rsplit_once(" (").expect("an online game");
    (name.to_string(), code.trim_end_matches(')').to_string())
}

struct Harness {
    ctx: egui::Context,
    view: StudentsView,
    library: Library,
    filter: String,
    known: Vec<PathBuf>,
    opened: bool,
    time: f64,
}

impl Harness {
    fn new(file: &Path) -> Self {
        let ctx = egui::Context::default();
        let view = StudentsView::new(&ctx, Some(file.to_path_buf()));
        let mut h = Self {
            ctx,
            view,
            library: library(),
            filter: String::new(),
            known: Vec::new(),
            opened: false,
            time: 0.0,
        };
        h.until(|h| h.view.students.is_some());
        h
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<StudentAction> {
        self.time += 1.0 / 60.0;
        let raw = RawInput {
            time: Some(self.time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 1000.0))),
            events,
            ..Default::default()
        };
        let mut action = None;
        self.opened = false;
        let mut out = self.ctx.run_ui(raw, |ui| {
            let ctx = ui.ctx().clone();
            self.view.update(&ctx);
            egui::Panel::right("side").show(ui, |ui| {
                self.opened |= self.view.section(ui, &self.library, &self.filter);
            });
            egui::CentralPanel::default().show(ui, |ui| {
                if self.view.is_open() {
                    action = self.view.show(ui, &self.library, &self.known).or(action.take());
                }
            });
        });
        out.textures_delta.clear();
        action
    }

    fn until(&mut self, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(5));
            self.frame(Vec::new());
        }
        self.frame(Vec::new());
    }

    fn click(&mut self, name: &str) -> Option<StudentAction> {
        self.frame(Vec::new());
        let rect: Rect = self
            .ctx
            .data(|d| d.get_temp(button_id(name)))
            .unwrap_or_else(|| panic!("no button {name}"));
        let pos = rect.center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)])
    }

    fn type_in(&mut self, field: &str, text: &str) {
        let id = self.view.page.as_ref().unwrap().student;
        self.ctx.memory_mut(|m| m.request_focus(field_id(field, id)));
        self.frame(Vec::new());
        self.frame(vec![Event::Text(text.into())]);
    }

    fn student(&self) -> &Student {
        &self.view.students().unwrap().students[0]
    }

    fn line(&self) -> String {
        let page = self.view.page.as_ref().unwrap();
        page.games.as_ref().map(|g| g.line.clone()).unwrap_or_default()
    }
}

#[test]
fn a_student_made_from_the_filter_leads_to_their_games_and_report() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("students.json");
    let mut h = Harness::new(&file);
    let (name, code) = somebody(&h.library);
    h.filter = code.to_lowercase();
    h.click("add");
    assert!(h.opened || h.view.is_open());
    assert_eq!(h.student().name, name, "as in the replays");
    assert_eq!(h.student().players, std::slice::from_ref(&code));
    h.frame(Vec::new());
    let (_, theirs) = games(&h.library, &code);
    assert!(!theirs.is_empty());
    assert!(
        h.line().starts_with(&plural(theirs.len(), "game", "games")),
        "{}",
        h.line()
    );

    h.type_in("notes", "holds shield too long");
    match h.click("report") {
        Some(StudentAction::Report(job)) => assert_eq!(job.games.len(), theirs.len()),
        other => panic!("{other:?}"),
    }
    assert!(h.view.is_open(), "still there when the report is closed");
    assert_eq!(h.click("replays"), Some(StudentAction::Replays(code.clone())));
    assert!(!h.view.is_open());

    // Everything is there after a restart, also what was typed last.
    h.view.on_exit();
    let mut h = Harness::new(&file);
    assert_eq!(h.student().notes, "holds shield too long");
    let id = h.student().id.to_string();
    h.click(&id);
    assert!(h.view.is_open());
    h.click("back");
    assert!(!h.view.is_open());
}

#[test]
fn several_codes_are_one_student() {
    let t = tempfile::tempdir().unwrap();
    let mut h = Harness::new(&t.path().join("students.json"));
    h.click("add");
    assert_eq!((h.student().name.as_str(), h.line().as_str()), ("", "0 games"));
    let codes: Vec<String> = h.library.rows()[1]
        .players
        .iter()
        .filter_map(|p| Some(p.label.rsplit_once(" (")?.1.trim_end_matches(')').to_string()))
        .collect();
    for c in &codes {
        h.type_in("player", c);
        h.click("player-add");
    }
    assert_eq!(h.student().players, codes);
    h.frame(Vec::new());
    let either = |lib: &Library| {
        let has = |r: &&Row| {
            r.players
                .iter()
                .any(|p| codes.iter().any(|c| p.label.contains(c)))
        };
        lib.rows().iter().filter(has).count()
    };
    let n = either(&h.library);
    assert!(n > 0);
    assert!(h.line().starts_with(&plural(n, "game", "games")), "{}", h.line());
}

#[test]
fn the_sessions_with_their_games_are_listed_and_open() {
    let t = tempfile::tempdir().unwrap();
    let mut h = Harness::new(&t.path().join("students.json"));
    // (only the doubles game has a third player; the 1v1s share their two codes)
    let code = "TEST#003".to_string();
    let theirs = fixture("doubles-lras-v3.19.1.slp");
    let tab = |path: PathBuf| ViewerTabState {
        id: Uuid::new_v4(),
        title: "t".into(),
        custom_title: false,
        replay: ReplayRef {
            path,
            sha256: String::new(),
            size: 0,
        },
        markers: Vec::new(),
        layers: Vec::new(),
        reviews: Vec::new(),
        view: ViewState::default(),
    };
    let save = |name: &str, replays: Vec<PathBuf>, day: &str| {
        let file = SessionFile {
            schema_version: SCHEMA_VERSION,
            name: name.into(),
            tabs: replays.into_iter().map(tab).collect(),
            active_tab: None,
            created_at: format!("{day}T10:00:00Z"),
            updated_at: format!("{day}T10:00:00Z"),
        };
        let path = t.path().join(format!("{name}.svrsession"));
        session::write(&path, &file).unwrap();
        path
    };
    let gone = t.path().join("gone.slp");
    let old = save("old", vec![theirs.clone()], "2026-12-01");
    let new = save("new", vec![theirs, gone.clone()], "2026-12-20");
    let others = save("others", vec![gone, fixture(GAMES[0])], "2026-12-21");
    let broken = t.path().join("broken.svrsession");
    std::fs::write(&broken, "{").unwrap();
    h.known = vec![
        broken,
        others,
        old.clone(),
        new.clone(),
        t.path().join("deleted.svrsession"),
    ];

    h.filter = code;
    h.click("add");
    let found = |h: &Harness| match h.view.page.as_ref().and_then(|p| p.sessions.as_ref()) {
        Some((_, Search::Done(found))) => found.clone(),
        _ => Vec::new(),
    };
    h.until(|h| !found(h).is_empty());
    let list: Vec<_> = found(&h)
        .into_iter()
        .map(|a| (a.name, a.saved, a.theirs, a.tabs))
        .collect();
    let row = |n: &str, d: &str, tabs| (n.to_string(), d.to_string(), 1, tabs);
    assert_eq!(list, [row("new", "2026-12-20", 2), row("old", "2026-12-01", 1)]);
    assert_eq!(h.click("session-1"), Some(StudentAction::OpenSession(old)));
}

#[test]
fn deleting_asks_first() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("students.json");
    let mut h = Harness::new(&file);
    h.click("add");
    h.click("delete");
    assert_eq!(h.view.students().unwrap().students.len(), 1);
    h.click("delete-yes");
    assert!(h.view.students().unwrap().students.is_empty());
    assert!(!h.view.is_open());
    h.view.on_exit();
    assert!(Harness::new(&file).view.students().unwrap().students.is_empty());
}

#[test]
fn changes_are_written_a_moment_later_without_closing() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("students.json");
    let mut h = Harness::new(&file);
    h.click("add");
    h.type_in("notes", "tech more");
    h.until(|_| std::fs::read_to_string(&file).is_ok_and(|s| s.contains("tech more")));
}

#[test]
fn a_new_student_gets_the_code_only_if_it_is_one_player() {
    let lib = library();
    let (name, code) = somebody(&lib);
    assert_eq!(who(&lib, &name), (name, code));
    let both = ("test#".to_string(), "test#".to_string());
    assert_eq!(who(&lib, "test#"), both);
    assert_eq!(who(&lib, "nobody"), ("nobody".into(), "nobody".into()));
    assert_eq!(who(&lib, ""), (String::new(), String::new()));
}

#[test]
fn undo_in_the_notes_doesnt_bring_in_somebody_elses() {
    let t = tempfile::tempdir().unwrap();
    let mut h = Harness::new(&t.path().join("students.json"));
    for (code, notes) in [("AAA#1", "about A"), ("BBB#2", "about B")] {
        h.filter = code.into();
        h.click("add");
        h.frame(Vec::new());
        h.type_in("notes", notes);
        // Long enough to be an undo step of its own.
        h.time += 5.0;
        h.frame(Vec::new());
        h.click("back");
    }
    let second = h.view.students().unwrap().students[1].id;
    h.view.page = Some(Page::new(second));
    h.frame(Vec::new());
    h.ctx.memory_mut(|m| m.request_focus(field_id("notes", second)));
    h.frame(Vec::new());
    for _ in 0..4 {
        h.frame(vec![Event::Key {
            key: egui::Key::Z,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }]);
    }
    let students = &h.view.students().unwrap().students;
    assert_eq!(students[0].notes, "about A");
    assert!(!students[1].notes.contains("about A"), "{}", students[1].notes);
}
