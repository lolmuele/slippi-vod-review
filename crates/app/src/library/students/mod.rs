//! Student profiles (plan 10.2): a list beside the library, and a page per student in place of the replay list, with
//! their games, their report (9.8), the sessions they appear in ([`sessions`]) and the coach's notes. Kept in a file
//! of their own ([`store`]), written a moment after the last change.

pub mod sessions;
pub mod store;
#[cfg(test)]
mod tests;

use crate::library::Library;
use crate::library::browser::model::{Filter, Row, Sort, ViewItem, build_view};
use crate::library::report::{self, worker::Job};
use crate::library::settings::{background, format_count};
use crossbeam_channel::Receiver;
use eframe::egui::{self, Id, Response, RichText, TextEdit, Ui};
use sessions::Appearance;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use store::{Reply, Store};
use svr_core::students::{Student, Students};
use uuid::Uuid;

/// Changes are written this long after the last one, not at every key.
const SAVE_AFTER: Duration = Duration::from_millis(800);

#[derive(Clone, Debug, PartialEq)]
pub enum StudentAction {
    /// Show the replays this player filter finds.
    Replays(String),
    Report(Box<Job>),
    NoReport(String),
    OpenSession(PathBuf),
}

/// What the library has of the student.
struct Games {
    key: (u64, String),
    view: Vec<ViewItem>,
    line: String,
}

enum Search {
    Running(Receiver<Vec<Appearance>>),
    Done(Vec<Appearance>),
}

/// The open student's page.
struct Page {
    student: Uuid,
    /// The connect code being typed.
    player: String,
    games: Option<Games>,
    /// The sessions, for this filter and these known ones.
    sessions: Option<((String, Vec<PathBuf>), Search)>,
    /// "Delete…" was clicked: asked once more.
    deleting: bool,
}

impl Page {
    fn new(student: Uuid) -> Self {
        Self {
            student,
            player: String::new(),
            games: None,
            sessions: None,
            deleting: false,
        }
    }
}

pub struct StudentsView {
    store: Store,
    /// `None` until the file is read.
    students: Option<Students>,
    page: Option<Page>,
    changed: Option<Instant>,
    problem: Option<String>,
}

/// The id of one of this view's buttons, so tests can click it.
pub fn button_id(name: &str) -> Id {
    Id::unique(("students", name))
}

/// The id of a student's text field. Each student has their own: egui keeps the undo history by id, and
/// `Ctrl+Z` must not bring in what was typed for somebody else.
fn field_id(name: &str, student: Uuid) -> Id {
    button_id(name).with(student)
}

fn remember(ui: &Ui, name: &str, r: &Response) {
    ui.ctx().data_mut(|d| d.insert_temp(button_id(name), r.rect));
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", format_count(n as u64), if n == 1 { one } else { many })
}

impl StudentsView {
    /// `path`: the students file; `None` keeps nothing (the dev self-checks).
    pub fn new(ctx: &egui::Context, path: Option<PathBuf>) -> Self {
        let wake = ctx.clone();
        Self {
            store: Store::start(path, move || wake.request_repaint()),
            students: None,
            page: None,
            changed: None,
            problem: None,
        }
    }

    /// `students.json` in the app's data folder.
    pub fn platform_path() -> Option<PathBuf> {
        let dirs = directories::ProjectDirs::from("", "", crate::APP_NAME)?;
        Some(dirs.data_dir().join("students.json"))
    }

    #[cfg(test)]
    pub fn students(&self) -> Option<&Students> {
        self.students.as_ref()
    }

    /// Whether a student's page takes the place of the list.
    pub fn is_open(&self) -> bool {
        self.page.is_some()
    }

    /// Once per frame: take the file in, write changes.
    pub fn update(&mut self, ctx: &egui::Context) {
        while let Some(reply) = self.store.poll() {
            match reply {
                Reply::Loaded(s, problem) => {
                    self.students = Some(s);
                    self.problem = problem;
                }
                Reply::SaveFailed(e) => self.problem = Some(e),
            }
        }
        if let Some(since) = self.changed {
            match SAVE_AFTER.checked_sub(since.elapsed()) {
                Some(left) if !left.is_zero() => ctx.request_repaint_after(left),
                _ => self.save(),
            }
        }
    }

    fn save(&mut self) {
        if let (Some(_), Some(s)) = (self.changed.take(), &self.students) {
            self.store.save(s.clone());
        }
    }

    /// The app is closing: write what isn't yet.
    pub fn on_exit(&mut self) {
        self.save();
        self.store.shutdown();
    }

    /// The Library's "Students" section. A new student starts with the player in the browser's filter. Returns
    /// whether a student was opened.
    pub fn section(&mut self, ui: &mut Ui, library: &Library, filtered: &str) -> bool {
        let mut opened = false;
        egui::CollapsingHeader::new("Students")
            .id_salt("library-students")
            .default_open(true)
            .show(ui, |ui| {
                if let Some(p) = &self.problem {
                    ui.colored_label(ui.visuals().error_fg_color, p);
                }
                let Some(all) = &mut self.students else {
                    ui.spinner();
                    return;
                };
                let filtered = filtered.trim();
                let add = ui.horizontal(|ui| {
                    let add = ui.button("Add student");
                    crate::app::help::button(ui, crate::app::help::Page::Students);
                    add
                });
                let add = add.inner.on_hover_text(if filtered.is_empty() {
                    "Starts an empty profile. With a player in the list's \"Player\" filter it starts with them."
                        .to_string()
                } else {
                    format!("Starts a profile for {filtered}, the player in the list's filter")
                });
                remember(ui, "add", &add);
                if add.clicked() {
                    let (name, player) = who(library, filtered);
                    let mut s = Student::new(&name);
                    s.add_player(&player);
                    self.page = Some(Page::new(s.id));
                    opened = true;
                    all.students.push(s);
                    self.changed = Some(Instant::now());
                }
                let mut order: Vec<&Student> = all.students.iter().collect();
                order.sort_by_key(|s| s.name.to_lowercase());
                let open = self.page.as_ref().map(|p| p.student);
                let mut clicked = None;
                egui::ScrollArea::vertical()
                    .id_salt("students")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for s in order {
                            let r = ui
                                .selectable_label(open == Some(s.id), shown_name(&s.name))
                                .on_hover_text(s.players.join(", "));
                            remember(ui, &s.id.to_string(), &r);
                            if r.clicked() {
                                clicked = Some(s.id);
                            }
                        }
                    });
                if let Some(id) = clicked {
                    opened = true;
                    if open != Some(id) {
                        self.page = Some(Page::new(id));
                    }
                }
            });
        opened
    }

    /// The open student's page. `known`: the sessions the app knows of.
    pub fn show(&mut self, ui: &mut Ui, library: &Library, known: &[PathBuf]) -> Option<StudentAction> {
        let page = self.page.as_mut()?;
        let Some(student) = self.students.as_mut().and_then(|s| s.get_mut(page.student)) else {
            self.page = None;
            return None;
        };
        let before = student.clone();
        page.refresh(ui.ctx(), &before.filter(), library, known);
        let mut action = None;
        let (mut close, mut delete) = (false, false);
        ui.horizontal(|ui| {
            let r = ui.button("Back to the replays");
            remember(ui, "back", &r);
            close = r.clicked();
            ui.add(
                TextEdit::singleline(&mut student.name)
                    .id(field_id("name", before.id))
                    .hint_text("Name")
                    .font(egui::TextStyle::Heading)
                    .desired_width(260.0),
            );
            if page.deleting {
                ui.label("Delete this student and the notes?");
                let r = ui.button("Delete");
                remember(ui, "delete-yes", &r);
                delete = r.clicked();
                page.deleting = !ui.button("Keep").clicked();
            } else {
                let r = ui
                    .button("Delete…")
                    .on_hover_text("The profile and its notes; replays and sessions stay");
                remember(ui, "delete", &r);
                page.deleting = r.clicked();
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            players(ui, student, &mut page.player);
            ui.add_space(10.0);
            action = page.games(ui, library, &before.filter());
            ui.add_space(10.0);
            if let Some(path) = page.sessions(ui, &before) {
                action = Some(StudentAction::OpenSession(path));
            }
            ui.add_space(10.0);
            ui.heading("Notes");
            ui.add(
                TextEdit::multiline(&mut student.notes)
                    .id(field_id("notes", before.id))
                    .hint_text("What to work on, what came up again, what to look at next time")
                    .desired_rows(8)
                    .desired_width(640.0),
            );
        });
        if *student != before {
            self.changed = Some(Instant::now());
        }
        if delete && let Some(s) = &mut self.students {
            s.students.retain(|s| s.id != before.id);
            self.changed = Some(Instant::now());
        }
        if close || delete || matches!(action, Some(StudentAction::Replays(_))) {
            self.page = None;
        }
        action
    }
}

fn shown_name(name: &str) -> &str {
    if name.trim().is_empty() { "(no name)" } else { name }
}

/// The name and player to start a student with: if the typed player is one connect code in all their games, that code
/// and its newest name, else what was typed.
fn who(library: &Library, typed: &str) -> (String, String) {
    let (_, view) = games(library, typed);
    let mut labels = view.iter().filter_map(|v| {
        let players = &library.rows().get(v.row)?.players;
        let label = &players.iter().find(|p| Some(p.port) == v.focus)?.label;
        let (name, code) = label.rsplit_once(" (")?;
        Some((name, code.strip_suffix(')')?))
    });
    match labels.next() {
        Some((name, code)) if labels.all(|(_, c)| c == code) => (name.to_string(), code.to_string()),
        _ => (typed.to_string(), typed.to_string()),
    }
}

/// The library's games of a player filter, newest first, and the filter.
fn games(library: &Library, filter: &str) -> (Filter, Vec<ViewItem>) {
    let f = Filter {
        player: filter.to_string(),
        ..Filter::default()
    };
    if filter.is_empty() {
        return (f, Vec::new()); // (an empty filter would find everything)
    }
    let view = build_view(library.rows(), &f.compile(library.tz()).0, Sort::default());
    (f, view)
}

/// `142 games, 61% won, the last on 2026-12-21`
fn line(rows: &[Row], view: &[ViewItem]) -> String {
    let mut out = plural(view.len(), "game", "games");
    let decided: Vec<bool> = view
        .iter()
        .filter_map(|v| rows.get(v.row)?.outcome(v.focus?))
        .collect();
    if !decided.is_empty() {
        let won = decided.iter().filter(|w| **w).count();
        out += &format!(", {:.0}% won", won as f64 * 100.0 / decided.len() as f64);
    }
    if let Some(last) = view.first().and_then(|v| rows.get(v.row)) {
        out += &format!(", the last on {}", last.date);
    }
    out
}

fn players(ui: &mut Ui, student: &mut Student, typed: &mut String) {
    let mut gone = None;
    ui.horizontal_wrapped(|ui| {
        ui.label("Plays as");
        for (i, p) in student.players.iter().enumerate() {
            ui.label(RichText::new(p).strong());
            if ui.small_button("×").on_hover_text("Not this one").clicked() {
                gone = Some(i);
            }
        }
        let edit = ui.add(
            TextEdit::singleline(typed)
                .id(field_id("player", student.id))
                .hint_text("ABC#123")
                .desired_width(110.0),
        );
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let add = ui
            .add_enabled(!typed.trim().is_empty(), egui::Button::new("Add"))
            .on_hover_text("A connect code, or a name or tag for games without one");
        remember(ui, "player-add", &add);
        if enter || add.clicked() {
            student.add_player(typed);
            typed.clear();
        }
    });
    if let Some(i) = gone {
        student.players.remove(i);
    }
}

impl Page {
    /// Look the games and sessions up again if the student, the library or the known sessions changed.
    fn refresh(&mut self, ctx: &egui::Context, filter: &str, library: &Library, known: &[PathBuf]) {
        let key = (library.generation, filter.to_string());
        if self.games.as_ref().is_none_or(|g| g.key != key) {
            let (_, view) = games(library, filter);
            let line = line(library.rows(), &view);
            self.games = Some(Games { key, view, line });
        }
        let key = (filter.to_string(), known.to_vec());
        if self.sessions.as_ref().is_none_or(|(k, _)| *k != key) {
            let (known, tz) = (key.1.clone(), library.tz().clone());
            let compiled = Filter {
                player: filter.to_string(),
                ..Filter::default()
            }
            .compile(&tz)
            .0;
            let job = move || sessions::find(&known, &compiled, &tz);
            let search = match (filter.is_empty(), background(ctx, "student-sessions", job)) {
                (false, Some(rx)) => Search::Running(rx),
                _ => Search::Done(Vec::new()),
            };
            self.sessions = Some((key, search));
        }
        if let Some((_, search)) = &mut self.sessions
            && let Search::Running(rx) = search
        {
            match rx.try_recv() {
                Ok(found) => *search = Search::Done(found),
                Err(crossbeam_channel::TryRecvError::Empty) => {}
                Err(_) => *search = Search::Done(Vec::new()),
            }
        }
    }

    fn games(&self, ui: &mut Ui, library: &Library, filter: &str) -> Option<StudentAction> {
        let games = self.games.as_ref()?;
        let mut action = None;
        ui.heading("Games");
        if filter.is_empty() {
            ui.weak("Add their connect code to find their games.");
            return None;
        }
        ui.label(&games.line);
        ui.horizontal(|ui| {
            let some = !games.view.is_empty();
            let r = ui.add_enabled(some, egui::Button::new("Show their replays"));
            remember(ui, "replays", &r);
            if r.clicked() {
                action = Some(StudentAction::Replays(filter.to_string()));
            }
            let r = ui
                .add_enabled(some, egui::Button::new("Report"))
                .on_hover_text("Why they get punished, technique, habits and more, over all their games");
            remember(ui, "report", &r);
            if r.clicked() {
                action = Some(match report::job(library.rows(), &games.view, filter) {
                    Ok(job) => StudentAction::Report(Box::new(job)),
                    Err(why) => StudentAction::NoReport(why),
                });
            }
        });
        action
    }

    /// The sessions; returns the one clicked.
    fn sessions(&self, ui: &mut Ui, student: &Student) -> Option<PathBuf> {
        let mut clicked = None;
        ui.heading("Sessions");
        match self.sessions.as_ref().map(|s| &s.1) {
            Some(Search::Done(found)) if found.is_empty() => {
                ui.weak(if student.players.is_empty() {
                    "Sessions with their games are listed here."
                } else {
                    "None yet: sessions with their games are listed here once you save them."
                });
            }
            Some(Search::Done(found)) => {
                for (i, a) in found.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let r = ui.button(&a.name).on_hover_text(a.path.display().to_string());
                        remember(ui, &format!("session-{i}"), &r);
                        if r.clicked() {
                            clicked = Some(a.path.clone());
                        }
                        let of = if a.theirs == a.tabs {
                            plural(a.theirs, "game", "games")
                        } else {
                            format!("{} of {} games theirs", a.theirs, a.tabs)
                        };
                        ui.weak(format!("{}, {of}", a.saved));
                    });
                }
            }
            _ => {
                ui.spinner();
            }
        }
        clicked
    }
}
