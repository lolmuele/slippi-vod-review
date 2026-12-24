//! Sessions end to end (4.1): the real tabs, the real worker and files in a temporary folder,
//! driven through headless egui frames like the app's.

use super::manager::{Pick, Sessions, ask_id, missing_id, recovery_id, replace_id};
use super::state::TabDisplay;
use super::worker::SessionPaths;
use crate::app::keybinds::{CommandId, Keymap};
use crate::app::tabs::{OpenTabs, confirm_close_id};
use eframe::egui::{
    self, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, ViewportEvent, ViewportId, vec2,
};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use svr_core::session::{self, SCHEMA_VERSION, SessionFile};
use svr_core::types::{
    AnnotationLayer, LayerSource, Marker, MarkerAction, NPoint, ReplayRef, ReviewStatus, Rgba, Shape, Stroke,
    VerdictReview, ViewState, ViewerTabState, Visibility,
};
use uuid::Uuid;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/fixtures")
        .join(name)
}

fn paths(dir: &Path) -> SessionPaths {
    SessionPaths {
        recovery: dir.join("data/recovery.json"),
        recent: dir.join("data/recent-sessions.json"),
        hash_cache: Some(dir.join("cache/library.sqlite3")),
        packs: dir.join("data/packs"),
        renders: Some(dir.join("cache/renders")),
    }
}

struct Harness {
    ctx: egui::Context,
    tabs: OpenTabs,
    sessions: Sessions,
    keys: Keymap,
    time: f64,
}

impl Harness {
    fn new(dir: &Path) -> Self {
        let ctx = egui::Context::default();
        let sessions = Sessions::new(&ctx, Some(paths(dir)));
        Self {
            ctx,
            tabs: OpenTabs::default(),
            sessions,
            keys: Keymap::defaults(),
            time: 0.0,
        }
    }

    /// One app frame: sessions first, then keys, the tab bar, the shown tab, the prompts.
    fn frame_with(&mut self, events: Vec<Event>, commands: &[CommandId], close: bool) {
        self.time += 1.0 / 60.0;
        let mut raw = RawInput {
            time: Some(self.time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            events,
            ..Default::default()
        };
        if close {
            raw.viewports
                .entry(ViewportId::ROOT)
                .or_default()
                .events
                .push(ViewportEvent::Close);
        }
        // egui may run a frame's closure twice (a discarded sizing pass); like the app, take
        // the commands only once.
        let mut commands = Some(commands.to_vec());
        let mut out = self.ctx.run_ui(raw, |ui| {
            let ctx = ui.ctx().clone();
            self.sessions.update(&ctx, &mut self.tabs);
            let viewer: Vec<_> = commands
                .take()
                .unwrap_or_default()
                .into_iter()
                .filter(|&c| !self.tabs.command(&ctx, c) && !self.sessions.command(&ctx, &self.tabs, c))
                .collect();
            self.tabs.update();
            let requests = egui::Panel::top("tabs")
                .show(ui, |ui| self.tabs.show_bar(ui, &self.keys))
                .inner;
            assert!(requests.is_empty());
            match self.tabs.active_tab_mut() {
                Some(t) => t.show(ui, &self.keys, &viewer),
                None => {
                    egui::CentralPanel::default().show(ui, |ui| ui.label("library"));
                }
            }
            self.sessions.windows(&ctx, &mut self.tabs);
        });
        out.textures_delta.clear();
    }

    fn frame(&mut self) {
        self.frame_with(Vec::new(), &[], false);
    }

    fn command(&mut self, cmd: CommandId) {
        self.frame_with(Vec::new(), &[cmd], false);
    }

    /// Frames until `done` (the worker and the replay readers are threads).
    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(60), "timed out: {what}");
            std::thread::sleep(Duration::from_millis(5));
            self.frame();
        }
        self.frame();
    }

    fn loaded(&mut self, n: usize) {
        self.until("tabs loaded", |h| {
            h.tabs.len() == n && (0..n).all(|i| h.tabs.get(i).is_some_and(|t| t.frame().is_some()))
        });
    }

    fn saved(&mut self) {
        self.until("saved", |h| !h.sessions.busy());
    }

    /// Click the button whose rect was stored under `id` (the prompts store theirs).
    fn click_stored(&mut self, id: egui::Id) {
        let rect: Rect = self
            .ctx
            .data(|d| d.get_temp(id))
            .unwrap_or_else(|| panic!("no button {id:?}"));
        let pos = rect.center();
        let ev = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame_with(vec![Event::PointerMoved(pos)], &[], false);
        self.frame_with(vec![ev(true)], &[], false);
        self.frame_with(vec![ev(false)], &[], false);
        self.time += 1.0;
        self.frame_with(vec![Event::PointerGone], &[], false);
    }

    fn states(&self) -> (Vec<ViewerTabState>, Option<usize>) {
        self.tabs.session_tabs()
    }
}

fn reference(path: PathBuf) -> ReplayRef {
    ReplayRef {
        path,
        sha256: String::new(),
        size: 0,
    }
}

/// A prepared two-tab session: one tab with everything a tab can hold, one plain.
fn prepared() -> SessionFile {
    let marker_id = Uuid::new_v4();
    let layer_id = Uuid::new_v4();
    let stroke = Stroke {
        color: Rgba::RED,
        width: 0.004,
    };
    let full = ViewerTabState {
        id: Uuid::new_v4(),
        title: "The edgeguard".into(),
        custom_title: true,
        replay: reference(fixture("ko-ps-roy-puff-v3.19.1.slp")),
        markers: vec![Marker {
            id: marker_id,
            frame: 1500,
            label: "Marker 1".into(),
            color: Rgba::WHITE,
            note: Some("look at the ledge".into()),
            actions: vec![
                MarkerAction::Pause {
                    auto_resume_after_ms: Some(2000),
                },
                MarkerAction::ShowLayer { layer_id },
            ],
            take_over: None,
        }],
        layers: vec![
            AnnotationLayer {
                id: layer_id,
                name: "arrows".into(),
                source: LayerSource::Any,
                visibility: Visibility::Range { from: 1400, to: 1600 },
                hidden: false,
                shapes: vec![Shape::Arrow {
                    from: NPoint { x: 0.1, y: 0.2 },
                    to: NPoint { x: 0.5, y: 0.5 },
                    stroke: stroke.clone(),
                }],
            },
            AnnotationLayer {
                id: Uuid::new_v4(),
                name: "hidden notes".into(),
                source: LayerSource::TwoD,
                visibility: Visibility::Manual { visible: true },
                hidden: true,
                shapes: vec![Shape::Text {
                    at: NPoint { x: 0.5, y: 0.1 },
                    text: "DI out".into(),
                    color: Rgba::WHITE,
                    size: 0.04,
                }],
            },
        ],
        reviews: vec![VerdictReview {
            frame: 833,
            port: 1,
            status: ReviewStatus::Confirmed,
            class: "decision".into(),
            subcategory: Some("held-shield".into()),
        }],
        view: ViewState {
            frame: 1000,
            speed: 0.5,
            enabled_event_types: vec!["stockTaken".into()],
            display: json!({
                "camera": "follow", "show_hud": false, "show_action_names": true,
                "side_panel": false, "markers_armed": false, "bind_drawings": true,
                "captions": false, "fromALaterVersion": [1, 2]
            })
            .as_object()
            .cloned()
            .unwrap_or_default(),
            ..ViewState::default()
        },
    };
    let plain = ViewerTabState {
        id: Uuid::new_v4(),
        title: "automatic".into(),
        custom_title: false,
        replay: reference(fixture("timeout-dl-puff-ditto-v3.19.1.slp")),
        markers: Vec::new(),
        layers: Vec::new(),
        reviews: Vec::new(),
        view: ViewState {
            frame: 200,
            ..ViewState::default()
        },
    };
    SessionFile {
        schema_version: SCHEMA_VERSION,
        name: "lesson".into(),
        tabs: vec![full, plain],
        active_tab: Some(1),
        created_at: "2026-12-08T10:00:00Z".into(),
        updated_at: "2026-12-08T10:00:00Z".into(),
    }
}

/// Automatic titles depend on the replay, and a saved tab writes every display option (a
/// hand-written file may leave some out); compare everything else.
fn without_auto_titles(mut tabs: Vec<ViewerTabState>) -> Vec<ViewerTabState> {
    for t in &mut tabs {
        if !t.custom_title {
            t.title.clear();
        }
        let d = &t.view.display;
        t.view.display = TabDisplay::from_map(d).merge_into(d);
    }
    tabs
}

/// Also without the replays' hashes (the worker fills them in when it writes).
fn without_hashes(tabs: Vec<ViewerTabState>) -> Vec<ViewerTabState> {
    let mut tabs = without_auto_titles(tabs);
    for t in &mut tabs {
        t.replay = reference(t.replay.path.clone());
    }
    tabs
}

#[test]
fn save_restart_and_open_restores_every_tab_exactly() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("lesson.svrsession");
    let prepared = prepared();
    session::write(&file, &prepared).unwrap();

    // Open the prepared session: every tab is as in the file, and nothing is unsaved.
    let mut h = Harness::new(t.path());
    h.sessions.open(&h.ctx.clone(), &mut h.tabs, file.clone());
    h.loaded(2);
    let (tabs, active) = h.states();
    assert_eq!(
        without_auto_titles(tabs),
        without_auto_titles(prepared.tabs.clone())
    );
    assert_eq!(active, Some(1));
    assert!(!h.sessions.unsaved(&h.tabs));
    assert_eq!(h.sessions.path(), Some(file.as_path()));

    // Playing and stepping doesn't count as a change; a marker does.
    h.command(CommandId::StepForward);
    h.command(CommandId::Slower);
    assert!(!h.sessions.unsaved(&h.tabs));
    h.command(CommandId::AddMarker);
    assert!(h.tabs.active_tab().unwrap().is_unsaved());
    assert!(h.sessions.unsaved(&h.tabs));

    // Save (Ctrl+S): the session's own file, with the replays' hashes filled in.
    h.command(CommandId::SaveSession);
    h.saved();
    assert!(!h.sessions.unsaved(&h.tabs));
    let on_disk = session::read(&file).unwrap();
    for tab in &on_disk.tabs {
        assert_eq!(tab.replay.sha256.len(), 64, "{}", tab.replay.path.display());
        assert_eq!(
            tab.replay.size,
            std::fs::metadata(&tab.replay.path).unwrap().len()
        );
    }
    assert_eq!(on_disk.tabs[1].markers.len(), 1);
    assert_eq!(on_disk.tabs[1].view.frame, 201);
    assert_eq!(on_disk.tabs[1].view.speed, 0.75, "one preset slower");
    assert_eq!(on_disk.created_at, prepared.created_at);
    assert_ne!(on_disk.updated_at, prepared.updated_at);
    assert_eq!(on_disk.tabs[0].view.display["fromALaterVersion"], json!([1, 2]));
    let (before_exit, _) = h.states();
    h.sessions.on_exit(&h.tabs);
    drop(h);
    assert!(
        !t.path().join("data/recovery.json").exists(),
        "saved: no recovery"
    );

    // Restart and open it again: exactly what was saved, titles included.
    let mut h = Harness::new(t.path());
    h.sessions.open(&h.ctx.clone(), &mut h.tabs, file.clone());
    h.loaded(2);
    assert!(!h.sessions.recovery_offered());
    let (tabs, active) = h.states();
    assert_eq!(tabs, on_disk.tabs);
    assert_eq!(without_auto_titles(tabs), without_auto_titles(before_exit));
    assert_eq!(active, Some(1));
    assert!(!h.sessions.unsaved(&h.tabs));
}

#[test]
fn a_session_saved_as_a_new_file_and_one_tab_on_its_own() {
    let t = tempfile::tempdir().unwrap();
    let mut h = Harness::new(t.path());
    let ctx = h.ctx.clone();
    h.tabs
        .open(&ctx, fixture("ko-fd-puff-falcon-v3.20.slp"), Some(300));
    h.tabs.open(&ctx, fixture("lras-fod-fox-puff-v3.19.0.slp"), None);
    h.loaded(2);
    assert!(!h.sessions.unsaved(&h.tabs), "replays just opened");
    h.tabs
        .active_tab_mut()
        .unwrap()
        .set_custom_title(Some("Fox".into()));
    assert!(h.sessions.unsaved(&h.tabs));

    let file = t.path().join("sub/new.svrsession");
    h.sessions.save_as(&h.tabs, file.clone());
    h.saved();
    assert_eq!(h.sessions.path(), Some(file.as_path()));
    assert_eq!(h.sessions.name(), "new");
    assert!(!h.sessions.unsaved(&h.tabs));
    let saved = session::read(&file).unwrap();
    assert_eq!(saved.name, "new");
    assert_eq!(saved.tabs.len(), 2);
    assert_eq!(saved.tabs[0].view.frame, 300);
    assert_eq!(
        (saved.tabs[1].title.as_str(), saved.tabs[1].custom_title),
        ("Fox", true)
    );

    // Closing a tab of the saved session is a change.
    h.command(CommandId::CloseTab);
    assert_eq!(h.tabs.len(), 1);
    assert!(h.sessions.unsaved(&h.tabs));
}

#[test]
fn an_unsaved_tab_asks_before_closing() {
    let t = tempfile::tempdir().unwrap();
    let mut h = Harness::new(t.path());
    let ctx = h.ctx.clone();
    h.tabs.open(&ctx, fixture("ko-fd-puff-falcon-v3.20.slp"), None);
    h.tabs.open(&ctx, fixture("lras-fod-fox-puff-v3.19.0.slp"), None);
    h.loaded(2);

    // A clean tab closes at once.
    h.command(CommandId::CloseTab);
    assert_eq!(h.tabs.len(), 1);

    h.command(CommandId::AddMarker);
    h.command(CommandId::CloseTab);
    assert_eq!(h.tabs.len(), 1, "waits for the answer");
    h.frame();
    // Cancel: Escape closes the prompt and keeps the tab.
    h.frame_with(
        vec![Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        &[],
        false,
    );
    h.frame();
    assert_eq!(h.tabs.len(), 1);
    h.command(CommandId::CloseTab);
    h.frame();
    h.click_stored(confirm_close_id().with("close"));
    assert_eq!(h.tabs.len(), 0);
}

#[test]
fn quitting_with_unsaved_changes_asks_and_dont_save_leaves_no_recovery() {
    let t = tempfile::tempdir().unwrap();
    let mut h = Harness::new(t.path());
    let ctx = h.ctx.clone();
    h.tabs.open(&ctx, fixture("ko-fd-puff-falcon-v3.20.slp"), None);
    h.loaded(1);
    h.command(CommandId::AddMarker);

    h.frame_with(Vec::new(), &[], true);
    assert!(h.sessions.asking(), "the close was cancelled to ask");
    h.frame();
    h.click_stored(ask_id().with(2)); // Cancel
    assert!(!h.sessions.asking());

    h.frame_with(Vec::new(), &[], true);
    h.frame();
    h.click_stored(ask_id().with(1)); // Don't save
    assert!(!h.sessions.asking());
    // Asking wrote the recovery file (in case the app dies at the prompt); quitting without
    // saving removes it.
    h.sessions.on_exit(&h.tabs);
    drop(h);
    assert!(!t.path().join("data/recovery.json").exists());
}

#[test]
fn unsaved_tabs_are_autosaved_and_offered_back_after_a_crash() {
    let t = tempfile::tempdir().unwrap();
    let mut h = Harness::new(t.path());
    h.sessions.set_autosave_every(Duration::ZERO);
    let ctx = h.ctx.clone();
    h.tabs
        .open(&ctx, fixture("ko-fd-puff-falcon-v3.20.slp"), Some(400));
    h.tabs.open(&ctx, fixture("lras-fod-fox-puff-v3.19.0.slp"), None);
    h.loaded(2);
    h.frame();
    assert!(
        !t.path().join("data/recovery.json").exists(),
        "nothing unsaved yet"
    );
    h.command(CommandId::AddMarker);
    h.frame();
    let (before, _) = h.states();
    // The app dies: no on_exit. (Dropping the worker still finishes the write it was given.)
    drop(h);
    assert!(t.path().join("data/recovery.json").exists());

    let mut h = Harness::new(t.path());
    h.until("recovery offered", |h| h.sessions.recovery_offered());
    h.click_stored(recovery_id().with(true));
    h.loaded(2);
    let (after, active) = h.states();
    assert_eq!(without_hashes(after), without_hashes(before));
    assert_eq!(active, Some(1));
    assert!(
        h.sessions.unsaved(&h.tabs),
        "recovered work isn't saved anywhere yet"
    );
    assert!(h.tabs.get(1).unwrap().is_unsaved());
    drop(h);

    // Offered again (nothing was saved); this time it's discarded and gone for good.
    let mut h = Harness::new(t.path());
    h.until("recovery offered", |h| h.sessions.recovery_offered());
    h.click_stored(recovery_id().with(false));
    assert!(!h.sessions.recovery_offered());
    h.sessions.on_exit(&h.tabs);
    drop(h);
    assert!(!t.path().join("data/recovery.json").exists());
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(from, to).unwrap();
}

fn rename(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::rename(from, to).unwrap();
}

#[test]
fn moved_replays_and_session_folders_dont_break_a_session() {
    let t = tempfile::tempdir().unwrap();
    let lessons = t.path().join("lessons");
    let file = lessons.join("lesson.svrsession");
    let a = t.path().join("old library/a.slp");
    let b = lessons.join("replays/b.slp");
    copy(&fixture("ko-ps-roy-puff-v3.19.1.slp"), &a);
    copy(&fixture("timeout-dl-puff-ditto-v3.19.1.slp"), &b);
    let mut prepared = prepared();
    prepared.tabs[0].replay = reference(a.clone());
    prepared.tabs[1].replay = reference(b.clone());
    session::write(&file, &prepared).unwrap();
    let ids: Vec<Uuid> = prepared.tabs.iter().map(|t| t.id).collect();

    // Saving writes the replay under the session's folder relative to it.
    let mut h = Harness::new(t.path());
    h.sessions.open(&h.ctx.clone(), &mut h.tabs, file.clone());
    h.loaded(2);
    h.sessions.save_as(&h.tabs, file.clone());
    h.saved();
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(json["tabs"][1]["replay"]["path"], json!("replays/b.slp"));
    assert_eq!(json["tabs"][0]["replay"]["path"], json!(a.to_str().unwrap()));
    h.sessions.on_exit(&h.tabs);
    drop(h);

    // Move one replay into another library folder (indexed), and the session's folder with
    // its replays somewhere else.
    let a2 = t.path().join("new library/2026-12/a.slp");
    rename(&a, &a2);
    let mut cache = svr_indexer::cache::Cache::open(&t.path().join("cache/library.sqlite3")).unwrap();
    let meta = std::fs::metadata(&a2).unwrap();
    let found = svr_indexer::walk::FoundReplay {
        path: a2.clone(),
        size: meta.len(),
        mtime_ms: svr_indexer::walk::mtime_ms(&meta),
    };
    cache.upsert(&[svr_indexer::read_entry(&found)]).unwrap();
    drop(cache);
    let moved = t.path().join("moved lessons");
    rename(&lessons, &moved);
    let file = moved.join("lesson.svrsession");

    let mut h = Harness::new(t.path());
    h.sessions.open(&h.ctx.clone(), &mut h.tabs, file.clone());
    h.loaded(2);
    assert!(h.sessions.unfound().is_empty());
    let (tabs, _) = h.states();
    assert_eq!(tabs[0].replay.path, a2, "found in the library");
    assert_eq!(tabs[1].replay.path, moved.join("replays").join("b.slp"));
    assert_eq!(
        without_hashes(tabs.clone())[0].markers,
        prepared.tabs[0].markers,
        "the tab is all there"
    );
    // The file still has the old place: the relinked tab has unsaved changes, the other not.
    assert!(h.tabs.get(0).unwrap().is_unsaved());
    assert!(!h.tabs.get(1).unwrap().is_unsaved());
    h.command(CommandId::SaveSession);
    h.saved();
    assert!(!h.sessions.unsaved(&h.tabs));
    let on_disk = session::read(&file).unwrap();
    assert_eq!(on_disk.tabs[0].replay.path, a2);
    assert_eq!(on_disk.tabs[1].replay.path, PathBuf::from("replays/b.slp"));
    h.sessions.on_exit(&h.tabs);
    drop(h);

    // Both moved where nothing knows about them: they're listed as missing.
    let elsewhere = t.path().join("usb stick");
    rename(&a2, &elsewhere.join("a.slp"));
    rename(&moved.join("replays/b.slp"), &elsewhere.join("b.slp"));
    let mut h = Harness::new(t.path());
    h.sessions.open(&h.ctx.clone(), &mut h.tabs, file.clone());
    h.until("checked", |h| h.tabs.len() == 2);
    let missing: Vec<Uuid> = h.sessions.unfound().iter().map(|u| u.tab).collect();
    assert_eq!(missing, ids);
    // The window lists them; searching the library again doesn't find them.
    h.click_stored(missing_id().with("search"));
    h.saved();
    assert_eq!(h.sessions.unfound().len(), 2);
    // The library indexes one of them (a folder added meanwhile): found without asking.
    let a3 = elsewhere.join("a.slp");
    let meta = std::fs::metadata(&a3).unwrap();
    h.sessions.library_found(&[svr_core::types::LibraryEntry {
        path: a3.clone(),
        size: meta.len(),
        mtime_ms: 0,
        replay: Err("not read in this test".into()),
    }]);
    h.until("found by the library", |h| h.sessions.unfound().len() == 1);
    // The other is located by the user.
    h.sessions.locate(ids[1], elsewhere.join("b.slp"));
    h.until("located", |h| h.sessions.unfound().is_empty());
    h.loaded(2);
    let (tabs, active) = h.states();
    assert_eq!(tabs[0].replay.path, elsewhere.join("a.slp"));
    assert_eq!(tabs[1].replay.path, elsewhere.join("b.slp"));
    assert_eq!(active, Some(1), "the shown tab stays shown");
    assert_eq!(
        without_hashes(tabs.clone())
            .iter()
            .map(|t| (&t.markers, &t.layers))
            .collect::<Vec<_>>(),
        without_hashes(prepared.tabs.clone())
            .iter()
            .map(|t| (&t.markers, &t.layers))
            .collect::<Vec<_>>()
    );
    assert!(h.sessions.unsaved(&h.tabs), "until saved");
}

#[test]
fn a_session_dropped_with_replays_opens_them_after_its_tabs() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("lesson.svrsession");
    session::write(&file, &prepared()).unwrap();
    let mut h = Harness::new(t.path());
    let ctx = h.ctx.clone();
    h.tabs.open(&ctx, fixture("ko-fd-puff-falcon-v3.20.slp"), None);
    h.loaded(1);
    h.command(CommandId::AddMarker);
    let dropped = vec![
        fixture("lras-fod-fox-puff-v3.19.0.slp"),
        fixture("doubles-lras-v3.19.1.slp"),
    ];

    // Unsaved changes: asked first; Cancel opens nothing.
    h.sessions
        .open_then(&ctx, &mut h.tabs, file.clone(), dropped.clone());
    h.frame();
    assert!(h.sessions.asking());
    h.click_stored(ask_id().with(2));
    assert!(!h.sessions.asking());
    for _ in 0..10 {
        h.frame();
    }
    assert_eq!(h.tabs.len(), 1, "cancelled: nothing opened");

    // Don't save: the session's two tabs, then the dropped replays, the last one shown.
    h.sessions
        .open_then(&ctx, &mut h.tabs, file.clone(), dropped.clone());
    h.frame();
    h.click_stored(ask_id().with(1));
    h.loaded(4);
    assert_eq!(h.sessions.path(), Some(file.as_path()));
    let shown = h.tabs.active_tab().unwrap().path().to_path_buf();
    assert_eq!(shown, dropped[1]);
    assert_eq!(h.tabs.get(2).unwrap().path(), dropped[0]);

    // A session that can't be read still opens the replays dropped with it.
    let mut h = Harness::new(t.path());
    let ctx = h.ctx.clone();
    h.sessions.open_then(
        &ctx,
        &mut h.tabs,
        t.path().join("gone.svrsession"),
        dropped[..1].to_vec(),
    );
    h.loaded(1);
    assert_eq!(h.tabs.get(0).unwrap().path(), dropped[0]);
}

#[test]
fn a_shared_session_opens_where_none_of_its_replays_are() {
    // The coach's computer: replays in a folder of their own, a prepared session.
    let coach = tempfile::tempdir().unwrap();
    let mut prepared = prepared();
    for tab in &mut prepared.tabs {
        let here = coach
            .path()
            .join("slippi")
            .join(tab.replay.path.file_name().unwrap());
        copy(&tab.replay.path, &here);
        tab.replay.path = here;
    }
    let file = coach.path().join("lesson.svrsession");
    session::write(&file, &prepared).unwrap();
    let mut h = Harness::new(coach.path());
    let ctx = h.ctx.clone();
    h.sessions.open(&ctx, &mut h.tabs, file.clone());
    h.loaded(2);
    let (sent, active) = h.states();
    let pack = coach.path().join("for the student.svrpack");
    h.sessions.export_to(&ctx, &h.tabs, pack.clone(), true);
    h.saved();
    assert_eq!(h.sessions.error(), None);
    assert_eq!(h.sessions.path(), Some(file.as_path()), "the open session stays");

    // The student's: only the pack arrives, dropped with a replay of their own.
    let student = tempfile::tempdir().unwrap();
    let got = student.path().join("downloads/for the student.svrpack");
    copy(&pack, &got);
    drop(h);
    drop(coach);
    let mut h = Harness::new(student.path());
    let ctx = h.ctx.clone();
    let own = fixture("lras-fod-fox-puff-v3.19.0.slp");
    h.sessions
        .open_then(&ctx, &mut h.tabs, got.clone(), vec![own.clone()]);
    h.loaded(3);
    assert!(h.sessions.unfound().is_empty());
    assert_eq!(h.tabs.get(2).unwrap().path(), own);
    let (mut states, _) = h.states();
    states.truncate(2);
    for (a, b) in states.iter_mut().zip(&sent) {
        assert!(a.replay.path.starts_with(student.path()), "{:?}", a.replay.path);
        let original =
            svr_indexer::hash::sha256_hex(&fixture(&b.replay.path.file_name().unwrap().to_string_lossy()));
        assert_eq!(a.replay.sha256, original.unwrap());
        a.replay = b.replay.clone();
    }
    assert_eq!(states, sent, "every drawing, marker and review");
    assert_eq!(active, Some(1));

    // One that can't be read says why, and the replay dropped with it still opens.
    let bad = student.path().join("bad.svrpack");
    std::fs::write(&bad, b"not a zip").unwrap();
    let mut h = Harness::new(student.path());
    let ctx = h.ctx.clone();
    h.sessions.open_then(&ctx, &mut h.tabs, bad, vec![own]);
    h.loaded(1);
    assert!(
        h.sessions.error().is_some_and(|e| e.contains("damaged")),
        "{:?}",
        h.sessions.error()
    );
}

/// Opening takes a while (a big pack, many replays to check), and the open tabs stay usable meanwhile.
#[test]
fn what_is_drawn_while_a_session_opens_isnt_lost() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("lesson.svrsession");
    session::write(&file, &prepared()).unwrap();
    let mut h = Harness::new(t.path());
    let ctx = h.ctx.clone();
    h.tabs.open(&ctx, fixture("ko-fd-puff-falcon-v3.20.slp"), None);
    h.loaded(1);
    h.command(CommandId::AddMarker);
    h.sessions.loaded(&ctx, &mut h.tabs, file.clone(), prepared());
    assert!(h.sessions.asking());
    assert_eq!(h.tabs.len(), 1, "still there");
    h.frame();
    h.click_stored(ask_id().with(2)); // Cancel
    assert_eq!(h.tabs.len(), 1);

    // Said once, "Don't save" is enough.
    h.sessions.open(&ctx, &mut h.tabs, file);
    assert!(h.sessions.asking());
    h.frame();
    h.click_stored(ask_id().with(1));
    h.loaded(2);
    assert!(!h.sessions.asking());
}

/// The app is closed before the worker has checked the recovered tabs' replays.
#[test]
fn quitting_at_once_keeps_the_recovery_file() {
    let t = tempfile::tempdir().unwrap();
    let mut h = Harness::new(t.path());
    h.sessions.set_autosave_every(Duration::ZERO);
    let ctx = h.ctx.clone();
    h.tabs.open(&ctx, fixture("ko-fd-puff-falcon-v3.20.slp"), None);
    h.loaded(1);
    h.command(CommandId::AddMarker);
    h.frame();
    drop(h); // it dies

    let mut h = Harness::new(t.path());
    h.sessions.on_exit(&h.tabs);
    drop(h);
    assert!(t.path().join("data/recovery.json").exists());
    let mut h = Harness::new(t.path());
    h.until("recovery offered", |h| h.sessions.recovery_offered());
}

#[test]
fn saving_with_another_replay_in_a_tabs_place_keeps_what_the_tab_is_about() {
    let t = tempfile::tempdir().unwrap();
    let replay = t.path().join("game.slp");
    copy(&fixture("ko-fd-puff-falcon-v3.20.slp"), &replay);
    let right = svr_indexer::hash::sha256_hex(&replay).unwrap();
    let mut s = prepared();
    s.tabs.truncate(1);
    s.active_tab = None;
    s.tabs[0].replay = ReplayRef {
        path: replay.clone(),
        sha256: right.clone(),
        size: std::fs::metadata(&replay).unwrap().len(),
    };
    let file = t.path().join("lesson.svrsession");
    session::write(&file, &s).unwrap();
    copy(&fixture("lras-fod-fox-puff-v3.19.0.slp"), &replay);

    let mut h = Harness::new(t.path());
    let ctx = h.ctx.clone();
    h.sessions.open(&ctx, &mut h.tabs, file.clone());
    h.loaded(1);
    assert_eq!(h.sessions.unfound().len(), 1);
    h.sessions.save_as(&h.tabs, file.clone());
    h.saved();
    assert_eq!(session::read(&file).unwrap().tabs[0].replay.sha256, right);
}

#[test]
fn a_name_without_its_ending_doesnt_replace_a_file_unasked() {
    let t = tempfile::tempdir().unwrap();
    let mut h = Harness::new(t.path());
    let ctx = h.ctx.clone();
    h.tabs.open(&ctx, fixture("ko-fd-puff-falcon-v3.20.slp"), None);
    h.loaded(1);
    let other = t.path().join("lesson 1.svrpack");
    std::fs::write(&other, b"last week's").unwrap();
    let export = Pick::Export { videos: false };
    h.sessions
        .picked(&ctx, &mut h.tabs, export.clone(), t.path().join("lesson 1.2"));
    h.saved();
    assert!(t.path().join("lesson 1.2.svrpack").is_file());
    assert_eq!(std::fs::read(&other).unwrap(), b"last week's");

    h.sessions
        .picked(&ctx, &mut h.tabs, export, t.path().join("lesson 1"));
    h.frame();
    h.click_stored(replace_id().with(2)); // Cancel
    assert_eq!(std::fs::read(&other).unwrap(), b"last week's");
    let save = Pick::SaveAs { after: None };
    let session = t.path().join("lesson 1.svrsession");
    std::fs::write(&session, b"").unwrap();
    h.sessions
        .picked(&ctx, &mut h.tabs, save, t.path().join("lesson 1"));
    h.frame();
    assert!(!h.sessions.busy(), "asks first");
    h.click_stored(replace_id().with(0)); // Replace
    h.saved();
    assert_eq!(session::read(&session).unwrap().tabs.len(), 1);
}
