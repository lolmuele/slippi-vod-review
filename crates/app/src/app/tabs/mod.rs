//! Viewer tabs (plan 2.6): the open replays, the tab bar, and the tab keys.
//!
//! Each [`ViewerTab`] keeps its own playback controller, display options, timeline view (and
//! later its markers and drawings), so switching tabs loses nothing. Only the shown tab is
//! drawn and ticked; the others are paused every frame and only polled, so a replay that
//! finishes loading in the background gets its title in the bar.
//!
//! Opening a replay that is already open shows its tab instead of opening it twice; "Duplicate"
//! in a tab's menu makes a second tab on the same replay (to prepare two moments of one game).
//!
//! Sessions (4.1): the tabs are what a session saves ([`OpenTabs::session_tabs`]) and opens
//! ([`OpenTabs::replace`]). A tab with unsaved changes shows a dot instead of its cross, and
//! closing it asks first.

pub mod bar;

use crate::app::keybinds::{CommandId, Keymap};
use crate::session::Tabs;
use crate::viewer::tab::ViewerTab;
use bar::{TabBar, TabBarAction, TabLabel};
use eframe::egui::{self, Ui};
use std::path::PathBuf;
use svr_core::Frame;
use svr_core::session::SessionFile;
use svr_core::types::{ReplayRef, VerdictReview, ViewerTabState};
use uuid::Uuid;

#[derive(Default)]
pub struct OpenTabs {
    tabs: Tabs<ViewerTab>,
    bar: TabBar,
    /// Closing tabs with unsaved changes waits for the user's answer.
    confirm: Option<ConfirmClose>,
}

/// Tabs about to be closed that have unsaved changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConfirmClose {
    One(Uuid),
    /// Every tab but this one.
    Others(Uuid),
}

/// What the tab bar asks the app for (things the tabs can't do themselves).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabRequest {
    /// Save just this tab as a session ("Save tab as session…").
    SaveAsSession(Uuid),
}

/// The buttons of the close prompt (for tests).
pub fn confirm_close_id() -> egui::Id {
    egui::Id::unique("tabs.confirm-close")
}

impl OpenTabs {
    /// Show `path`: its tab if it's open already (moved to `start_frame`, if given), else a
    /// new tab (shown from `start_frame`).
    pub fn open(&mut self, ctx: &egui::Context, path: PathBuf, start_frame: Option<Frame>) {
        match self.tabs.position(|t| t.path() == path) {
            Some(i) => {
                self.tabs.activate(i);
                if let (Some(f), Some(t)) = (start_frame, self.tabs.active_tab_mut()) {
                    t.seek(f);
                }
            }
            None => {
                self.tabs.push(ViewerTab::open(path, ctx, start_frame));
            }
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    #[cfg(test)]
    pub fn active(&self) -> crate::session::Active {
        self.tabs.active()
    }

    /// Whether a replay (not the Library) is shown.
    /// Whether the shown tab is in draw mode (its tool keys are live).
    pub fn draw_mode(&self) -> bool {
        self.tabs.active_tab().is_some_and(ViewerTab::draw_mode)
    }

    pub fn viewer_shown(&self) -> bool {
        self.tabs.active_tab().is_some()
    }

    pub fn active_tab(&self) -> Option<&ViewerTab> {
        self.tabs.active_tab()
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut ViewerTab> {
        self.tabs.active_tab_mut()
    }

    #[cfg(test)]
    pub fn get(&self, index: usize) -> Option<&ViewerTab> {
        self.tabs.get(index)
    }

    /// The coach's reviews in the open tabs, by replay (9.8).
    pub fn reviews(&self) -> Vec<(PathBuf, Vec<VerdictReview>)> {
        let reviewed = self.tabs.iter().filter(|t| !t.reviews().is_empty());
        reviewed
            .map(|t| (t.path().to_path_buf(), t.reviews().to_vec()))
            .collect()
    }

    /// Every tab as a session saves it, and which one is shown.
    pub fn session_tabs(&self) -> (Vec<ViewerTabState>, Option<usize>) {
        (
            self.tabs.iter().map(ViewerTab::state).collect(),
            self.tabs.active_index(),
        )
    }

    /// The tab with this session id, as a session saves it.
    pub fn tab_state(&self, uuid: Uuid) -> Option<ViewerTabState> {
        self.tabs.iter().find(|t| t.uuid() == uuid).map(ViewerTab::state)
    }

    /// The session ids of the open tabs, in order.
    pub fn uuids(&self) -> Vec<Uuid> {
        self.tabs.iter().map(ViewerTab::uuid).collect()
    }

    /// The open tabs' replays, in tab order (a replay open twice is listed once).
    pub fn replay_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = Vec::new();
        for t in self.tabs.iter() {
            if !paths.iter().any(|p| p == t.path()) {
                paths.push(t.path().to_path_buf());
            }
        }
        paths
    }

    /// Whether any tab has changes a save would keep.
    pub fn any_unsaved(&self) -> bool {
        self.tabs.iter().any(ViewerTab::is_unsaved)
    }

    /// The tabs of `file` were saved (as written there, with their replays' hashes).
    pub fn mark_saved(&mut self, file: &SessionFile) {
        for state in &file.tabs {
            if let Some(t) = self.tabs.iter_mut().find(|t| t.uuid() == state.id) {
                t.mark_saved(state);
            }
        }
    }

    /// Show `replay` in the tab with this session id (it was found somewhere else, 4.2). The
    /// tab is reopened in its place, with everything else kept.
    pub fn relink(&mut self, ctx: &egui::Context, uuid: Uuid, replay: ReplayRef) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.uuid() == uuid) {
            *t = t.relinked(replay, ctx);
        }
    }

    /// The session file had `replay` for this tab, which was opened with where it was found.
    pub fn saved_with_replay(&mut self, uuid: Uuid, replay: ReplayRef) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.uuid() == uuid) {
            t.saved_with_replay(replay);
        }
    }

    /// Close every tab and open the session's instead (without asking: the caller did).
    /// `saved`: the tabs are as in a saved file (else they were recovered, and count as unsaved
    /// work).
    pub fn replace(&mut self, ctx: &egui::Context, file: &SessionFile, saved: bool) {
        self.clear(ctx);
        for state in &file.tabs {
            let mut tab = ViewerTab::from_state(state, ctx);
            if !saved {
                tab.forget_saved();
            }
            self.tabs.push(tab);
        }
        match file.active_tab {
            Some(i) => self.tabs.activate(i),
            None => self.tabs.show_library(),
        }
    }

    /// Close every tab (without asking).
    pub fn clear(&mut self, ctx: &egui::Context) {
        if self.tabs.active_index().is_some() {
            ViewerTab::leave_fullscreen(ctx);
        }
        self.tabs = Tabs::default();
        self.confirm = None;
    }

    /// Handle a tab key. Returns whether `cmd` was one.
    pub fn command(&mut self, ctx: &egui::Context, cmd: CommandId) -> bool {
        match cmd {
            CommandId::NextTab | CommandId::PreviousTab => {
                match cmd {
                    CommandId::NextTab => self.tabs.next(),
                    _ => self.tabs.previous(),
                }
                // Fullscreen is the viewer's: the library has no key to leave it.
                if !self.viewer_shown() {
                    ViewerTab::leave_fullscreen(ctx);
                }
            }
            CommandId::CloseTab => {
                if let Some(i) = self.tabs.active_index() {
                    self.request_close(ctx, i);
                }
            }
            _ => return false,
        }
        true
    }

    /// Free every tab's video player while the GL context is current (`App::on_exit`).
    pub fn release_video(&mut self) {
        for t in self.tabs.iter_mut() {
            t.release_video();
        }
    }

    /// Once per frame, before anything is drawn: pick up replays that finished loading and
    /// pause every tab that isn't shown.
    pub fn update(&mut self) {
        for t in self.tabs.iter_mut() {
            t.poll();
        }
        for (_, t) in self.tabs.background_mut() {
            t.pause();
        }
    }

    /// The tab bar (a row of its own, below the app's top bar), and the prompt before closing
    /// tabs with unsaved changes.
    pub fn show_bar(&mut self, ui: &mut Ui, keys: &Keymap) -> Vec<TabRequest> {
        let labels: Vec<TabLabel> = self
            .tabs
            .iter()
            .map(|t| {
                let mut tooltip = t.path().display().to_string();
                if t.custom_title().is_some() {
                    tooltip = format!("{}\n{tooltip}", t.auto_title());
                }
                TabLabel {
                    id: t.id(),
                    title: t.title(),
                    tooltip,
                    loading: t.is_loading(),
                    error: t.error().is_some(),
                    unsaved: t.is_unsaved(),
                }
            })
            .collect();
        let close_key = keys.label(CommandId::CloseTab);
        let actions = self
            .bar
            .show(ui, self.tabs.active(), &labels, close_key.as_deref());
        let ctx = ui.ctx().clone();
        let mut requests = Vec::new();
        for a in actions {
            if let Some(r) = self.apply(&ctx, a) {
                requests.push(r);
            }
        }
        self.show_confirm(&ctx);
        requests
    }

    /// Ask before closing tabs with unsaved changes. [`Self::show_bar`] does it too; this is for when the
    /// bar is hidden.
    pub fn show_confirm(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.confirm else { return };
        let index_of = |id: Uuid| self.tabs.position(|t| t.uuid() == id);
        let (index, question, detail) = match confirm {
            ConfirmClose::One(id) => {
                let Some(i) = index_of(id) else {
                    self.confirm = None;
                    return;
                };
                let title = self.tabs.get(i).map(ViewerTab::title).unwrap_or_default();
                (
                    i,
                    format!("Close \u{201c}{title}\u{201d}?"),
                    "Its markers, drawings and name since the last save will be lost.".to_string(),
                )
            }
            ConfirmClose::Others(id) => {
                let Some(i) = index_of(id) else {
                    self.confirm = None;
                    return;
                };
                let n = self
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(j, t)| *j != i && t.is_unsaved())
                    .count();
                (
                    i,
                    "Close the other tabs?".to_string(),
                    format!(
                        "{n} of them {} unsaved markers, drawings or names, which will be lost.",
                        if n == 1 { "has" } else { "have" }
                    ),
                )
            }
        };
        let mut answer = None;
        let modal = egui::Modal::new(confirm_close_id()).show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.strong(question);
            ui.label(detail);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let close = ui.add(egui::Button::new("Close"));
                ctx.data_mut(|d| d.insert_temp(confirm_close_id().with("close"), close.rect));
                if close.clicked() {
                    answer = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    answer = Some(false);
                }
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(false);
        }
        match answer {
            Some(true) => {
                self.confirm = None;
                match confirm {
                    ConfirmClose::One(_) => self.close(ctx, index),
                    ConfirmClose::Others(_) => {
                        self.tabs.close_others(index);
                    }
                }
            }
            Some(false) => self.confirm = None,
            None => {}
        }
    }

    /// Close a tab, asking first if it has unsaved changes.
    fn request_close(&mut self, ctx: &egui::Context, index: usize) {
        match self.tabs.get(index) {
            Some(t) if t.is_unsaved() => self.confirm = Some(ConfirmClose::One(t.uuid())),
            Some(_) => self.close(ctx, index),
            None => {}
        }
    }

    fn apply(&mut self, ctx: &egui::Context, action: TabBarAction) -> Option<TabRequest> {
        match action {
            TabBarAction::ShowLibrary => self.tabs.show_library(),
            TabBarAction::Activate(i) => self.tabs.activate(i),
            TabBarAction::Close(i) => self.request_close(ctx, i),
            TabBarAction::CloseOthers(i) => {
                let others_unsaved = self
                    .tabs
                    .iter()
                    .enumerate()
                    .any(|(j, t)| j != i && t.is_unsaved());
                match self.tabs.get(i) {
                    Some(t) if others_unsaved => self.confirm = Some(ConfirmClose::Others(t.uuid())),
                    Some(_) => {
                        self.tabs.close_others(i);
                    }
                    None => {}
                }
            }
            TabBarAction::Duplicate(i) => {
                if let Some(copy) = self.tabs.get(i).map(|t| t.duplicate(ctx)) {
                    self.tabs.insert_after(i, copy);
                }
            }
            TabBarAction::Rename(i, title) => {
                if let Some(t) = self.tabs.get_mut(i) {
                    t.set_custom_title(title);
                }
            }
            TabBarAction::Move { from, to } => self.tabs.move_tab(from, to),
            TabBarAction::SaveAsSession(i) => {
                return self.tabs.get(i).map(|t| TabRequest::SaveAsSession(t.uuid()));
            }
        }
        None
    }

    /// Close a tab; closing the shown one leaves fullscreen.
    fn close(&mut self, ctx: &egui::Context, index: usize) {
        if self.tabs.active_index() == Some(index) {
            ViewerTab::leave_fullscreen(ctx);
        }
        self.tabs.close(index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::keybinds::{self, KeyContext};
    use crate::session::Active;
    use crate::viewer::tab::transport::{self, TransportAction};
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name)
    }

    /// Five different fixtures (the done-when of 2.6: five tabs at once).
    const FIXTURES: [&str; 5] = [
        "ko-ps-roy-puff-v3.19.1.slp",
        "ko-fd-puff-falcon-v3.20.slp",
        "lras-fod-fox-puff-v3.19.0.slp",
        "doubles-lras-v3.19.1.slp",
        "timeout-dl-puff-ditto-v3.19.1.slp",
    ];

    /// The app's frame, reduced to the tabs: keys, the bar, the shown tab.
    struct Harness {
        ctx: egui::Context,
        tabs: OpenTabs,
        time: f64,
    }

    impl Harness {
        fn new() -> Self {
            Self {
                ctx: egui::Context::default(),
                tabs: OpenTabs::default(),
                time: 0.0,
            }
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 60.0;
            let mut raw = RawInput {
                time: Some(self.time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                events,
                ..Default::default()
            };
            let keys = Keymap::defaults();
            let kctx = KeyContext {
                viewer: self.tabs.viewer_shown(),
                draw_mode: self.tabs.draw_mode(),
            };
            let mut commands = keybinds::take_commands(&self.ctx, &keys, kctx, &mut raw);
            let mut out = self.ctx.run_ui(raw, |ui| {
                let ctx = ui.ctx().clone();
                // Once, as the app does: egui may run a frame twice to settle its layout.
                let viewer: Vec<_> = std::mem::take(&mut commands)
                    .into_iter()
                    .filter(|&c| !self.tabs.command(&ctx, c))
                    .collect();
                self.tabs.update();
                egui::Panel::top("tabs").show(ui, |ui| self.tabs.show_bar(ui, &keys));
                match self.tabs.active_tab_mut() {
                    Some(t) => t.show(ui, &keys, &viewer),
                    None => {
                        egui::CentralPanel::default().show(ui, |ui| ui.label("library"));
                    }
                }
            });
            out.textures_delta.clear();
        }

        fn idle(&mut self, n: usize) {
            for _ in 0..n {
                self.frame(Vec::new());
            }
        }

        fn wait_loaded(&mut self) {
            let start = Instant::now();
            while (0..self.tabs.len()).any(|i| self.tabs.get(i).unwrap().frame().is_none()) {
                assert!(start.elapsed() < Duration::from_secs(60), "loading timed out");
                std::thread::sleep(Duration::from_millis(5));
                self.frame(Vec::new());
            }
            self.idle(2);
        }

        fn rect(&self, id: egui::Id) -> Rect {
            self.ctx
                .read_response(id)
                .unwrap_or_else(|| panic!("no widget {id:?}"))
                .rect
        }

        fn click_with(&mut self, id: egui::Id, button: PointerButton) {
            let pos = self.rect(id).center();
            let ev = |pressed| Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![ev(true)]);
            self.frame(vec![ev(false)]);
            self.time += 1.0; // no double click with the next one
            self.frame(vec![Event::PointerGone]);
            self.idle(2);
        }

        fn click(&mut self, id: egui::Id) {
            self.click_with(id, PointerButton::Primary);
        }

        fn double_click(&mut self, id: egui::Id) {
            let pos = self.rect(id).center();
            let ev = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![ev(true), ev(false)]);
            self.frame(vec![ev(true), ev(false)]);
            self.idle(2);
            self.time += 1.0; // the next click isn't part of this one
        }

        fn key(&mut self, key: egui::Key, modifiers: Modifiers) {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]);
        }

        fn active_path(&self) -> Option<&Path> {
            self.tabs.active_tab().map(ViewerTab::path)
        }

        fn tab_id(&self, i: usize) -> egui::Id {
            bar::tab_id(self.tabs.get(i).unwrap().id())
        }
    }

    #[test]
    fn five_tabs_keep_their_own_frame_and_only_the_shown_one_plays() {
        let mut h = Harness::new();
        for f in FIXTURES {
            h.tabs.open(&h.ctx.clone(), fixture(f), None);
        }
        assert_eq!(h.tabs.len(), 5);
        h.wait_loaded();
        assert_eq!(h.tabs.active(), Active::Viewer(4));
        // Five tabs and the Library fit in the window without scrolling (the titles shrink).
        assert!(h.rect(bar::library_id()).left() >= 0.0);
        assert!(h.rect(h.tab_id(4)).right() <= 1280.0, "{:?}", h.rect(h.tab_id(4)));

        // Give every tab its own frame through its own transport bar: tab i steps i+1 frames.
        for i in 0..5 {
            h.click(h.tab_id(i));
            assert_eq!(h.tabs.active(), Active::Viewer(i));
            let tab_id = h.tabs.active_tab().unwrap().id();
            for _ in 0..=i {
                h.click(transport::button_id(tab_id, TransportAction::StepForward));
            }
        }
        // Switch around with the keys and the mouse; every tab still has its frame.
        h.key(egui::Key::Tab, Modifiers::COMMAND);
        assert_eq!(
            h.tabs.active(),
            Active::Library,
            "Ctrl+Tab after the last tab: Library"
        );
        h.key(egui::Key::Tab, Modifiers::COMMAND);
        assert_eq!(h.tabs.active(), Active::Viewer(0));
        h.key(egui::Key::Tab, Modifiers::COMMAND | Modifiers::SHIFT);
        h.key(egui::Key::Tab, Modifiers::COMMAND | Modifiers::SHIFT);
        assert_eq!(h.tabs.active(), Active::Viewer(4), "Ctrl+Shift+Tab goes back");
        h.click(bar::library_id());
        assert_eq!(h.tabs.active(), Active::Library);
        for i in 0..5 {
            let t = h.tabs.get(i).unwrap();
            assert_eq!(t.frame(), Some(-123 + i as Frame + 1), "tab {i}");
        }

        // Play tab 2, switch to tab 3: tab 2 pauses where it was, and stays there.
        h.click(h.tab_id(2));
        h.key(egui::Key::Space, Modifiers::NONE);
        assert!(h.tabs.get(2).unwrap().is_playing());
        std::thread::sleep(Duration::from_millis(50));
        h.idle(1);
        h.click(h.tab_id(3));
        let t2 = h.tabs.get(2).unwrap();
        assert!(!t2.is_playing(), "a hidden tab is paused");
        let paused_at = t2.frame();
        assert!(paused_at > Some(-120), "it played while shown");
        std::thread::sleep(Duration::from_millis(50));
        h.idle(3);
        assert_eq!(h.tabs.get(2).unwrap().frame(), paused_at);
        assert_eq!(h.tabs.get(3).unwrap().frame(), Some(-119), "tab 3 is untouched");
    }

    #[test]
    fn opening_an_open_replay_shows_its_tab() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.tabs.open(&ctx, fixture(FIXTURES[0]), None);
        h.tabs.open(&ctx, fixture(FIXTURES[1]), None);
        h.tabs.open(&ctx, fixture(FIXTURES[0]), None);
        assert_eq!(h.tabs.len(), 2);
        assert_eq!(h.active_path(), Some(fixture(FIXTURES[0]).as_path()));
    }

    #[test]
    fn opening_an_open_replay_at_a_frame_moves_its_tab_there() {
        // The details panel's stock links (1.4).
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.tabs.open(&ctx, fixture(FIXTURES[0]), None);
        h.tabs.open(&ctx, fixture(FIXTURES[1]), None);
        h.wait_loaded();
        h.tabs.open(&ctx, fixture(FIXTURES[0]), Some(300));
        h.idle(2);
        assert_eq!(h.tabs.len(), 2);
        assert_eq!(h.active_path(), Some(fixture(FIXTURES[0]).as_path()));
        let tab = h.tabs.get(0).unwrap();
        assert_eq!((tab.frame(), tab.is_playing()), (Some(300), false));
        assert_eq!(tab.shown_frame(), Some(300));
        // Without a frame, the tab stays where it is.
        h.tabs.open(&ctx, fixture(FIXTURES[1]), None);
        h.tabs.open(&ctx, fixture(FIXTURES[0]), None);
        h.idle(1);
        assert_eq!(h.tabs.get(0).unwrap().frame(), Some(300));
    }

    #[test]
    fn closing_with_the_cross_middle_click_and_ctrl_w() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        for f in &FIXTURES[..4] {
            h.tabs.open(&ctx, fixture(f), None);
        }
        h.wait_loaded();
        h.click(h.tab_id(1));
        let third = h.tabs.get(2).unwrap().path().to_path_buf();
        h.click(bar::close_id(h.tabs.get(1).unwrap().id()));
        assert_eq!(h.tabs.len(), 3);
        assert_eq!(
            h.active_path(),
            Some(third.as_path()),
            "the right neighbour is shown"
        );

        h.click_with(h.tab_id(0), PointerButton::Middle);
        assert_eq!(h.tabs.len(), 2);
        assert_eq!(
            h.active_path(),
            Some(third.as_path()),
            "middle-clicking another tab keeps this one"
        );

        h.key(egui::Key::W, Modifiers::COMMAND);
        h.key(egui::Key::W, Modifiers::COMMAND);
        assert_eq!(h.tabs.len(), 0);
        assert_eq!(h.tabs.active(), Active::Library);
        h.key(egui::Key::W, Modifiers::COMMAND);
        assert_eq!(
            h.tabs.active(),
            Active::Library,
            "Ctrl+W on the Library does nothing"
        );
    }

    #[test]
    fn titles_follow_the_replay_and_can_be_renamed() {
        let mut h = Harness::new();
        h.tabs.open(&h.ctx.clone(), fixture(FIXTURES[0]), None);
        h.tabs.open(&h.ctx.clone(), fixture(FIXTURES[1]), None);
        h.wait_loaded();
        let t0 = h.tabs.get(0).unwrap();
        assert_eq!(t0.title(), "Roy vs Puff – Pokémon Stadium", "loaded while hidden");

        // Double-click, type a name, Enter.
        h.double_click(h.tab_id(0));
        let edit = bar::rename_id(h.tabs.get(0).unwrap().id());
        assert!(h.ctx.memory(|m| m.has_focus(edit)), "the name field has focus");
        // The whole name is selected, so typing replaces it. Keys aren't shortcuts meanwhile:
        // Space types a space instead of playing.
        h.frame(vec![Event::Text("Puff".into())]);
        h.frame(vec![
            Event::Key {
                key: egui::Key::Space,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
            Event::Text(" ".into()),
        ]);
        h.frame(vec![Event::Text("ledge 2".into())]);
        h.key(egui::Key::Enter, Modifiers::NONE);
        h.idle(2);
        let t0 = h.tabs.get(0).unwrap();
        assert_eq!(t0.title(), "Puff ledge 2");
        assert!(!t0.is_playing());

        // Esc cancels.
        h.double_click(h.tab_id(0));
        h.frame(vec![Event::Text("nope".into())]);
        h.key(egui::Key::Escape, Modifiers::NONE);
        h.idle(2);
        assert_eq!(h.tabs.get(0).unwrap().title(), "Puff ledge 2");

        // An empty name goes back to the automatic title.
        h.double_click(h.tab_id(0));
        h.key(egui::Key::Backspace, Modifiers::NONE);
        h.key(egui::Key::Enter, Modifiers::NONE);
        h.idle(2);
        assert_eq!(h.tabs.get(0).unwrap().title(), "Roy vs Puff – Pokémon Stadium");
        assert_eq!(h.tabs.get(0).unwrap().custom_title(), None);
    }

    #[test]
    fn duplicate_opens_the_same_replay_at_the_same_frame_next_to_it() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        h.tabs.open(&ctx, fixture(FIXTURES[0]), Some(500));
        h.tabs.open(&ctx, fixture(FIXTURES[1]), None);
        h.wait_loaded();
        h.tabs
            .tabs
            .get_mut(0)
            .unwrap()
            .set_custom_title(Some("Edgeguards".into()));
        h.tabs.apply(&ctx, TabBarAction::Duplicate(0));
        assert_eq!(h.tabs.len(), 3);
        assert_eq!(h.tabs.active(), Active::Viewer(1));
        h.wait_loaded();
        let copy = h.tabs.get(1).unwrap();
        assert_eq!(copy.path(), fixture(FIXTURES[0]));
        assert_eq!(copy.frame(), Some(500));
        assert_eq!(copy.title(), "Edgeguards");
        assert_ne!(copy.id(), h.tabs.get(0).unwrap().id(), "its own egui state");

        h.tabs.apply(&ctx, TabBarAction::Move { from: 1, to: 2 });
        assert_eq!(h.tabs.active(), Active::Viewer(2), "the moved tab stays shown");
        // The original has a name the user gave it, unsaved (4.1): closing it asks first.
        h.tabs.apply(&ctx, TabBarAction::CloseOthers(2));
        assert_eq!(h.tabs.len(), 3);
        h.idle(2);
        let close: Rect = h
            .ctx
            .data(|d| d.get_temp(confirm_close_id().with("close")))
            .expect("the close prompt");
        let pos = close.center();
        let ev = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.frame(vec![Event::PointerMoved(pos)]);
        h.frame(vec![ev(true)]);
        h.frame(vec![ev(false)]);
        assert_eq!(h.tabs.len(), 1);
        assert_eq!(h.tabs.get(0).unwrap().frame(), Some(500));
    }

    #[test]
    fn the_bar_scrolls_to_the_shown_tab_when_tabs_dont_fit() {
        let mut h = Harness::new();
        let ctx = h.ctx.clone();
        for f in FIXTURES {
            h.tabs.open(&ctx, fixture(f), None);
            h.tabs.apply(&ctx, TabBarAction::Duplicate(h.tabs.len() - 1));
        }
        assert_eq!(h.tabs.len(), 10);
        h.wait_loaded();
        h.idle(30); // the scroll is animated
        let last = h.tabs.len() - 1;
        assert!(
            h.rect(h.tab_id(last)).right() <= 1280.5,
            "the shown (last) tab is in view"
        );
        assert!(
            h.rect(bar::library_id()).right() < 0.0,
            "the Library tab is scrolled away"
        );
        h.key(egui::Key::Tab, Modifiers::COMMAND);
        h.idle(30);
        assert_eq!(h.tabs.active(), Active::Library);
        assert!(
            h.rect(bar::library_id()).left() >= -0.5,
            "Ctrl+Tab scrolled back to it"
        );
        assert!(h.rect(h.tab_id(last)).right() > 1280.0, "the tabs don't fit");
        h.key(egui::Key::Tab, Modifiers::COMMAND | Modifiers::SHIFT);
        h.idle(30);
        assert_eq!(h.tabs.active(), Active::Viewer(last));
        assert!(
            h.rect(h.tab_id(last)).right() <= 1280.5,
            "Ctrl+Shift+Tab scrolled to it"
        );
    }

    #[test]
    fn esc_answers_the_question_and_viewer_keys_wait_for_it() {
        let mut h = Harness::new();
        h.tabs.open(&h.ctx.clone(), fixture(FIXTURES[0]), None);
        h.wait_loaded();
        h.key(egui::Key::M, Modifiers::NONE);
        h.idle(2);
        let frame = h.tabs.get(0).unwrap().frame();
        assert!(h.tabs.any_unsaved(), "a marker was added");
        h.key(egui::Key::W, Modifiers::COMMAND);
        h.idle(3);
        assert!(h.tabs.confirm.is_some());
        h.key(egui::Key::Period, Modifiers::NONE);
        h.idle(2);
        assert_eq!(h.tabs.get(0).unwrap().frame(), frame, "not the viewer's turn");
        h.key(egui::Key::Escape, Modifiers::NONE);
        h.idle(2);
        assert!(h.tabs.confirm.is_none(), "Esc cancels");
        assert_eq!(h.tabs.len(), 1);
    }

    #[test]
    fn the_library_isnt_shown_in_fullscreen() {
        let ctx = egui::Context::default();
        let mut tabs = OpenTabs::default();
        tabs.open(&ctx, fixture(FIXTURES[0]), None);
        assert!(tabs.viewer_shown());
        let mut raw = RawInput::default();
        raw.viewports.entry(raw.viewport_id).or_default().fullscreen = Some(true);
        let mut out = ctx.run_ui(raw, |ui| {
            if tabs.viewer_shown() {
                tabs.command(ui.ctx(), CommandId::NextTab);
            }
        });
        out.textures_delta.clear();
        assert!(!tabs.viewer_shown());
        let left = out
            .viewport_output
            .values()
            .flat_map(|v| &v.commands)
            .any(|c| matches!(c, egui::ViewportCommand::Fullscreen(false)));
        assert!(left);
    }
}
