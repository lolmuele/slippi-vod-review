//! Files dragged onto the window (2.7): replays open in viewer tabs, a session file opens the
//! session, a folder can be added as a replay folder. While files are dragged over the window a
//! dimmed overlay says what a drop will do.
//!
//! Sorting the dropped paths needs to know which are folders and which still exist; that's
//! asked of the disk on a thread of its own ([`sort`] is the pure part), so the UI never waits.
//! What couldn't be opened, and the folders, are listed in one small window.

use crate::library::settings::background;
use crate::session::pack::EXTENSION as PACK_EXTENSION;
use crossbeam_channel::{Receiver, TryRecvError};
use eframe::egui;
use std::path::{Path, PathBuf};
use svr_core::session::EXTENSION as SESSION_EXTENSION;
use svr_core::settings::Settings;

/// Slippi replays' extension.
const REPLAY_EXTENSION: &str = "slp";

/// What the name of a dropped path says it is (the disk isn't asked).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    Replay,
    Session,
    /// Any other name: a folder, or a file we can't open.
    Other,
}

/// Matches extensions without regard to case (`.SLP` on Windows).
pub fn named(path: &Path) -> Named {
    match path.extension().and_then(|e| e.to_str()) {
        Some(e) if e.eq_ignore_ascii_case(REPLAY_EXTENSION) => Named::Replay,
        Some(e) if e.eq_ignore_ascii_case(SESSION_EXTENSION) || e.eq_ignore_ascii_case(PACK_EXTENSION) => {
            Named::Session
        }
        _ => Named::Other,
    }
}

/// Why a dropped path isn't opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    NotFound,
    /// Neither a replay, a session nor a folder.
    Unknown,
    /// A second session file in the same drop: only one session can be open.
    ExtraSession,
}

impl Skip {
    fn text(self) -> &'static str {
        match self {
            Skip::NotFound => "not found",
            Skip::Unknown => "not a replay (.slp) or session (.svrsession, .svrpack)",
            Skip::ExtraSession => "only one session can be opened at a time",
        }
    }
}

/// A drop, sorted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sorted {
    /// In the order dropped, without repeats.
    pub replays: Vec<PathBuf>,
    pub session: Option<PathBuf>,
    pub folders: Vec<PathBuf>,
    pub skipped: Vec<(PathBuf, Skip)>,
}

/// What the disk says about a path: `None` if it doesn't exist, else whether it's a folder.
pub type IsDir = dyn Fn(&Path) -> Option<bool>;

/// Sort dropped paths. A folder is a folder whatever its name; the first session file is
/// opened, any other is skipped.
pub fn sort(paths: Vec<PathBuf>, is_dir: &IsDir) -> Sorted {
    let mut s = Sorted::default();
    let mut seen = Vec::new();
    for path in paths {
        if seen.contains(&path) {
            continue;
        }
        seen.push(path.clone());
        match (is_dir(&path), named(&path)) {
            (None, _) => s.skipped.push((path, Skip::NotFound)),
            (Some(true), _) => s.folders.push(path),
            (Some(false), Named::Replay) => s.replays.push(path),
            (Some(false), Named::Session) if s.session.is_none() => s.session = Some(path),
            (Some(false), Named::Session) => s.skipped.push((path, Skip::ExtraSession)),
            (Some(false), Named::Other) => s.skipped.push((path, Skip::Unknown)),
        }
    }
    s
}

fn plural(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

/// The overlay's text while files are dragged over the window, from their names (`None`: the
/// platform doesn't name them until the drop).
pub fn hover_text(paths: &[Option<PathBuf>]) -> String {
    if paths.is_empty() || paths.iter().any(Option::is_none) {
        return "Drop replays or a session to open them".to_owned();
    }
    let names: Vec<Named> = paths.iter().flatten().map(|p| named(p)).collect();
    let replays = names.iter().filter(|n| **n == Named::Replay).count();
    let session = names.contains(&Named::Session);
    match (session, replays) {
        (true, 0) => "Drop to open the session".to_owned(),
        (true, n) => format!("Drop to open the session and {}", plural(n, "replay", "replays")),
        (false, 0) => "Drop a folder to add it as a replay folder".to_owned(),
        (false, n) => format!("Drop to open {}", plural(n, "replay", "replays")),
    }
}

/// What the app does with a drop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropAction {
    /// Open each in a viewer tab (or show its tab); the last one is shown.
    OpenReplays(Vec<PathBuf>),
    /// Open the session like "Open session…", then `then` as new tabs.
    OpenSession { session: PathBuf, then: Vec<PathBuf> },
    /// The user chose "Add as a replay folder".
    AddFolder(PathBuf),
}

/// The window listing a drop's folders and what wasn't opened.
#[derive(Debug, Default)]
struct Report {
    folders: Vec<PathBuf>,
    /// Folders the user added from this window.
    added: Vec<PathBuf>,
    skipped: Vec<(PathBuf, Skip)>,
}

/// The ids of the drop window's buttons (for tests): `.with(i)` for folder `i`'s "Add",
/// `.with("ok")` for OK.
pub fn report_id() -> egui::Id {
    egui::Id::unique("file-drop.report")
}

#[derive(Default)]
pub struct FileDrop {
    /// Drops being sorted, oldest first.
    jobs: Vec<Receiver<Sorted>>,
    report: Option<Report>,
}

impl FileDrop {
    /// Take this frame's dropped files, draw the overlay and the drop window. Returns what to
    /// open or add.
    pub fn update(&mut self, ctx: &egui::Context, settings: Option<&Settings>) -> Vec<DropAction> {
        let (hovered, dropped): (Vec<Option<PathBuf>>, Vec<PathBuf>) = ctx.input(|i| {
            (
                i.raw.hovered_files.iter().map(|f| f.path.clone()).collect(),
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .collect(),
            )
        });
        if !dropped.is_empty() {
            self.jobs.extend(background(ctx, "ui-file-drop", move || {
                sort(dropped, &|p: &Path| std::fs::metadata(p).ok().map(|m| m.is_dir()))
            }));
        }
        let mut actions = Vec::new();
        // In the order dropped, so the last drop's tab is the one shown.
        while let Some(rx) = self.jobs.first() {
            match rx.try_recv() {
                Ok(sorted) => {
                    self.jobs.remove(0);
                    self.apply(sorted, &mut actions);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.jobs.remove(0);
                }
            }
        }
        if !hovered.is_empty() {
            overlay(ctx, &hover_text(&hovered));
        }
        self.report_window(ctx, settings, &mut actions);
        actions
    }

    /// Drops still being sorted (for tests).
    #[cfg(test)]
    pub fn sorting(&self) -> bool {
        !self.jobs.is_empty()
    }

    fn apply(&mut self, s: Sorted, actions: &mut Vec<DropAction>) {
        match s.session {
            Some(session) => actions.push(DropAction::OpenSession {
                session,
                then: s.replays,
            }),
            None if !s.replays.is_empty() => actions.push(DropAction::OpenReplays(s.replays)),
            None => {}
        }
        if s.folders.is_empty() && s.skipped.is_empty() {
            return;
        }
        let report = self.report.get_or_insert_with(Report::default);
        report.folders.extend(s.folders);
        report.skipped.extend(s.skipped);
    }

    fn report_window(
        &mut self,
        ctx: &egui::Context,
        settings: Option<&Settings>,
        actions: &mut Vec<DropAction>,
    ) {
        let Some(report) = &mut self.report else { return };
        let mut open = true;
        let mut ok = false;
        egui::Window::new("Dropped files")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width(520.0);
                if !report.folders.is_empty() {
                    ui.label("Folders aren't opened replay by replay; add one to the library's replay folders instead:");
                    for (i, folder) in report.folders.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let covered = settings
                                .and_then(|s| s.replay_dirs.iter().find(|d| d.covers(folder)))
                                .map(|d| d.path.clone());
                            if report.added.contains(folder) {
                                ui.weak("Added");
                            } else if let Some(by) = covered {
                                ui.weak("Already listed").on_hover_text(if &by == folder {
                                    "This folder is one of your replay folders".to_owned()
                                } else {
                                    format!("Listed as part of {}", by.display())
                                });
                            } else {
                                let b = ui.add_enabled(settings.is_some(), egui::Button::new("Add as a replay folder"));
                                ctx.data_mut(|d| d.insert_temp(report_id().with(i), b.rect));
                                if b.clicked() {
                                    report.added.push(folder.clone());
                                    actions.push(DropAction::AddFolder(folder.clone()));
                                }
                            }
                            ui.label(folder.display().to_string());
                        });
                    }
                }
                if !report.skipped.is_empty() {
                    if !report.folders.is_empty() {
                        ui.add_space(6.0);
                    }
                    ui.label(format!("Not opened ({}):", report.skipped.len()));
                    for (path, why) in &report.skipped {
                        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
                        ui.label(format!("{name}: {}", why.text())).on_hover_text(path.display().to_string());
                    }
                }
                ui.add_space(8.0);
                let b = ui.button("OK");
                ctx.data_mut(|d| d.insert_temp(report_id().with("ok"), b.rect));
                ok = b.clicked();
            });
        if !open || ok {
            self.report = None;
        }
    }
}

/// Dim the window and say what a drop will do.
fn overlay(ctx: &egui::Context, text: &str) {
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("file-drop.overlay"),
    ));
    painter.rect_filled(screen, 0.0, egui::Color32::from_black_alpha(170));
    painter.text(
        screen.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::proportional(24.0),
        egui::Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn names_match_without_regard_to_case() {
        assert_eq!(named(&p("a/Game_1.slp")), Named::Replay);
        assert_eq!(named(&p("C:/x/GAME.SLP")), Named::Replay);
        assert_eq!(named(&p("prep.SvrSession")), Named::Session);
        assert_eq!(named(&p("notes.txt")), Named::Other);
        assert_eq!(named(&p("Slippi")), Named::Other);
        assert_eq!(named(&p("slp")), Named::Other, "a name, not an extension");
    }

    #[test]
    fn sort_by_what_the_disk_says() {
        let disk = |path: &Path| match path.to_str() {
            Some("gone.slp") => None,
            Some("dir.slp") | Some("Slippi") => Some(true),
            _ => Some(false),
        };
        let s = sort(
            [
                "a.slp",
                "b.SLP",
                "a.slp",
                "one.svrsession",
                "two.svrsession",
                "Slippi",
                "dir.slp",
                "x.txt",
                "gone.slp",
            ]
            .map(p)
            .to_vec(),
            &disk,
        );
        assert_eq!(s.replays, [p("a.slp"), p("b.SLP")]);
        assert_eq!(s.session, Some(p("one.svrsession")));
        assert_eq!(s.folders, [p("Slippi"), p("dir.slp")]);
        assert_eq!(
            s.skipped,
            [
                (p("two.svrsession"), Skip::ExtraSession),
                (p("x.txt"), Skip::Unknown),
                (p("gone.slp"), Skip::NotFound)
            ]
        );
    }

    #[test]
    fn overlay_says_what_a_drop_does() {
        let t = |names: &[&str]| hover_text(&names.iter().map(|n| Some(p(n))).collect::<Vec<_>>());
        assert_eq!(t(&["a.slp"]), "Drop to open 1 replay");
        assert_eq!(t(&["a.slp", "b.slp", "c.SLP", "x.txt"]), "Drop to open 3 replays");
        assert_eq!(t(&["s.svrsession"]), "Drop to open the session");
        assert_eq!(t(&["s.svrpack"]), "Drop to open the session");
        assert_eq!(
            t(&["s.svrsession", "a.slp"]),
            "Drop to open the session and 1 replay"
        );
        assert_eq!(t(&["Slippi"]), "Drop a folder to add it as a replay folder");
        let unnamed = "Drop replays or a session to open them";
        assert_eq!(hover_text(&[None]), unnamed);
        assert_eq!(hover_text(&[]), unnamed);
    }

    #[derive(Debug)]
    struct Dropped(PathBuf);

    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }

    fn input(dropped: &[PathBuf]) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            dropped_files: dropped
                .iter()
                .map(|p| Arc::new(Dropped(p.clone())) as egui::DroppedFileHandle)
                .collect(),
            ..Default::default()
        }
    }

    fn frame(
        ctx: &egui::Context,
        drop: &mut FileDrop,
        raw: egui::RawInput,
        settings: &Settings,
    ) -> Vec<DropAction> {
        let mut actions = Vec::new();
        let mut output = ctx.run_ui(raw, |ui| actions = drop.update(ui.ctx(), Some(settings)));
        output.textures_delta.clear();
        actions
    }

    /// Drop `paths` and run frames until the drop is sorted.
    fn drop_files(
        ctx: &egui::Context,
        drop: &mut FileDrop,
        paths: &[PathBuf],
        settings: &Settings,
    ) -> Vec<DropAction> {
        let start = Instant::now();
        let mut actions = frame(ctx, drop, input(paths), settings);
        while drop.sorting() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "the drop wasn't sorted"
            );
            std::thread::sleep(Duration::from_millis(5));
            actions.extend(frame(ctx, drop, input(&[]), settings));
        }
        actions
    }

    fn click(ctx: &egui::Context, drop: &mut FileDrop, id: egui::Id, settings: &Settings) -> Vec<DropAction> {
        let rect: egui::Rect = ctx.data(|d| d.get_temp(id)).expect("the button was drawn");
        let pos = rect.center();
        let mut actions = Vec::new();
        for (pressed, events) in [
            (None, vec![egui::Event::PointerMoved(pos)]),
            (Some(true), vec![]),
            (Some(false), vec![]),
        ] {
            let mut raw = input(&[]);
            raw.events = events;
            if let Some(pressed) = pressed {
                raw.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            actions.extend(frame(ctx, drop, raw, settings));
        }
        actions
    }

    #[test]
    fn dropped_files_open_replays_and_sessions_and_offer_folders() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, b"").unwrap();
            path
        };
        let (a, b, session, notes) = (
            file("a.slp"),
            file("B.SLP"),
            file("prep.svrsession"),
            file("notes.txt"),
        );
        let folder = dir.path().join("Slippi");
        std::fs::create_dir(&folder).unwrap();
        let gone = dir.path().join("gone.slp");
        let ctx = egui::Context::default();
        let settings = Settings::default();
        let mut drop = FileDrop::default();

        // Replays alone.
        let actions = drop_files(&ctx, &mut drop, &[a.clone(), b.clone()], &settings);
        assert_eq!(actions, [DropAction::OpenReplays(vec![a.clone(), b.clone()])]);
        assert!(drop.report.is_none(), "nothing to report");

        // A session with a replay, a folder, an unknown file and a missing replay.
        let actions = drop_files(
            &ctx,
            &mut drop,
            &[
                a.clone(),
                session.clone(),
                folder.clone(),
                notes.clone(),
                gone.clone(),
            ],
            &settings,
        );
        assert_eq!(
            actions,
            [DropAction::OpenSession {
                session,
                then: vec![a]
            }]
        );
        let report = drop.report.as_ref().expect("the drop window is open");
        assert_eq!(report.folders, std::slice::from_ref(&folder));
        assert_eq!(report.skipped, [(notes, Skip::Unknown), (gone, Skip::NotFound)]);

        // The folder is added from the window, once.
        frame(&ctx, &mut drop, input(&[]), &settings);
        let actions = click(&ctx, &mut drop, report_id().with(0), &settings);
        assert_eq!(actions, [DropAction::AddFolder(folder.clone())]);
        assert_eq!(drop.report.as_ref().map(|r| r.added.clone()), Some(vec![folder]));
        let actions = click(&ctx, &mut drop, report_id().with("ok"), &settings);
        assert!(actions.is_empty());
        assert!(drop.report.is_none(), "OK closes the window");
    }
}
