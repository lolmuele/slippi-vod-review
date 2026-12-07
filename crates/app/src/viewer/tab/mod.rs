//! A viewer tab (plan 2.3): one replay with its own playback controller.
//!
//! Layout: the viewport (2D source; the drawing overlay of 3.1 goes on top of it) fills the
//! middle, the transport bar and the timeline slot sit below it, and a collapsible side panel
//! on the right holds the replay info, display options, and later markers, layers and events.
//! In fullscreen only the viewport and the controls below it are shown.
//!
//! Mouse: click the view to play/pause, double-click it for fullscreen. Keys until the
//! keybinding system (2.4): Space, `,` / `.`, Esc leaves fullscreen.

pub mod transport;

use crate::viewer::playback::PlaybackController;
use crate::viewer::sources::twod::camera::CameraMode;
use crate::viewer::sources::twod::paint::port_color;
use crate::viewer::sources::twod::{Loaded, TwoDSource};
use eframe::egui::{self, Color32, Id, Sense, Ui};
use std::path::{Path, PathBuf};
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::melee;
use transport::{BarState, TransportAction};

pub struct ViewerTab {
    id: Id,
    source: TwoDSource,
    /// Created once the replay is loaded.
    playback: Option<PlaybackController>,
    /// Frame to show first (`--frame`), applied when the replay is loaded.
    start_frame: Option<Frame>,
    side_panel: bool,
}

impl ViewerTab {
    /// Start loading `path` (in the background) and show it from `start_frame` (or the start).
    pub fn open(path: PathBuf, ctx: &egui::Context, start_frame: Option<Frame>) -> Self {
        let wake = ctx.clone();
        Self {
            id: Id::unique(("viewer-tab", &path)),
            source: TwoDSource::open(path, move || wake.request_repaint()),
            playback: None,
            start_frame,
            side_panel: true,
        }
    }

    pub fn path(&self) -> &Path {
        self.source.path()
    }

    /// "Fox vs Marth – Battlefield" once loaded, the file name before.
    pub fn title(&self) -> String {
        match self.source.loaded() {
            Some(l) => title(l),
            None => file_name(self.path()),
        }
    }

    /// The frame on screen, once the replay is loaded.
    pub fn shown_frame(&self) -> Option<Frame> {
        self.playback.as_ref().map(|_| self.source.frame())
    }

    pub fn error(&self) -> Option<&str> {
        self.source.error()
    }

    /// Stop playing (the tab was hidden).
    pub fn pause(&mut self) {
        if let Some(pb) = &mut self.playback {
            pb.pause();
        }
    }

    /// Whether the window is fullscreen (the app hides its own bars then).
    pub fn is_fullscreen(ctx: &egui::Context) -> bool {
        ctx.input(|i| i.viewport().fullscreen.unwrap_or(false))
    }

    /// Leave fullscreen if the window is in it (closing the tab).
    pub fn leave_fullscreen(ctx: &egui::Context) {
        if Self::is_fullscreen(ctx) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
        }
    }

    /// Draw the tab into `ui` (all of it) and advance playback.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.source.poll()
            && let Some((first, last)) = self.source.frame_range()
        {
            let mut pb = PlaybackController::new(Default::default(), first, last);
            if let Some(f) = self.start_frame.take() {
                pb.seek(f);
            }
            self.playback = Some(pb);
        }
        let fullscreen = Self::is_fullscreen(&ctx);
        let mut actions = self.keys(&ctx, fullscreen);

        if !fullscreen {
            let side = egui::Panel::right(self.id.with("side"))
                .resizable(true)
                .default_size(270.0)
                .min_size(200.0);
            side.show_collapsible(ui, &mut self.side_panel, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| side_panel(ui, &mut self.source));
            });
        }

        let state = self.playback.as_ref().map(|pb| BarState {
            frame: pb.frame(),
            first_frame: pb.first_frame(),
            last_frame: pb.last_frame(),
            playing: pb.is_playing(),
            speed: pb.speed(),
            side_panel: self.side_panel,
            fullscreen,
        });
        egui::Panel::bottom(self.id.with("controls")).show(ui, |ui| {
            ui.add_space(2.0);
            if let Some(d) = self.source.loaded().and_then(|l| l.damage.as_deref()) {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Incomplete replay: {d}. It plays up to that point."),
                );
            }
            actions.extend(transport::bar(ui, self.id, state.as_ref()));
            // The timeline (2.5) goes here.
            actions.extend(transport::scrubber(ui, self.id, state.as_ref()));
            ui.add_space(2.0);
        });

        self.run(&ctx, actions);
        if let Some(pb) = &mut self.playback {
            pb.tick(&mut self.source);
            pb.take_events();
            if pb.is_animating() {
                ctx.request_repaint();
            }
        }

        let viewport = egui::CentralPanel::default().frame(egui::Frame::NONE);
        let clicks = viewport
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let response = ui.interact(rect, self.id.with("viewport"), Sense::click());
                self.source.paint(&ui.painter_at(rect), rect);
                // The drawing overlay (3.1) paints here, over the source.
                let mut clicks = Vec::new();
                if response.double_clicked() {
                    // The first click of the pair toggled playback: undo it, like video players.
                    clicks.push(TransportAction::TogglePlay);
                    clicks.push(TransportAction::ToggleFullscreen);
                } else if response.clicked() {
                    clicks.push(TransportAction::TogglePlay);
                }
                clicks
            })
            .inner;
        if !clicks.is_empty() {
            self.run(&ctx, clicks);
            ctx.request_repaint();
        }
    }

    /// Keys until the keybinding system (2.4) takes over.
    fn keys(&self, ctx: &egui::Context, fullscreen: bool) -> Vec<TransportAction> {
        if ctx.egui_wants_keyboard_input() {
            return Vec::new();
        }
        ctx.input(|i| {
            let mut a = Vec::new();
            if i.key_pressed(egui::Key::Space) {
                a.push(TransportAction::TogglePlay);
            }
            if i.key_pressed(egui::Key::Comma) {
                a.push(TransportAction::StepBack);
            }
            if i.key_pressed(egui::Key::Period) {
                a.push(TransportAction::StepForward);
            }
            if fullscreen && i.key_pressed(egui::Key::Escape) {
                a.push(TransportAction::LeaveFullscreen);
            }
            a
        })
    }

    fn run(&mut self, ctx: &egui::Context, actions: Vec<TransportAction>) {
        for action in actions {
            if let Some(pb) = &mut self.playback
                && transport::apply(pb, action)
            {
                continue;
            }
            match action {
                TransportAction::ToggleSidePanel => self.side_panel = !self.side_panel,
                TransportAction::ToggleFullscreen => {
                    let on = !Self::is_fullscreen(ctx);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
                }
                TransportAction::LeaveFullscreen => Self::leave_fullscreen(ctx),
                _ => {}
            }
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Replay".into())
}

/// The characters each port started as, in port order (Ice Climbers' Nana left out).
fn characters(l: &Loaded) -> Vec<(u8, u8)> {
    l.game
        .players
        .iter()
        .filter(|p| !p.follower)
        .filter_map(|p| p.first_state().map(|s| (p.port, s.character)))
        .collect()
}

/// "Fox vs Marth – Battlefield"; with more than two players the characters are listed.
pub fn title(l: &Loaded) -> String {
    let names: Vec<_> = characters(l)
        .into_iter()
        .map(|(_, c)| melee::character_short_name(c))
        .collect();
    let players = if names.len() == 2 {
        names.join(" vs ")
    } else {
        names.join(", ")
    };
    format!("{players} – {}", l.stage.name)
}

fn side_panel(ui: &mut Ui, source: &mut TwoDSource) {
    ui.add_space(4.0);
    ui.heading("Replay");
    match (source.loaded(), source.error()) {
        (Some(l), _) => {
            egui::Grid::new("replay-info").num_columns(2).show(ui, |ui| {
                ui.label("Stage");
                ui.label(l.stage.name);
                ui.end_row();
                ui.label("Length");
                ui.label(format_frame_time(l.game.last));
                ui.end_row();
                for track in l.game.players.iter().filter(|p| !p.follower) {
                    let Some(s) = track.first_state() else { continue };
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
                        ui.painter()
                            .circle_filled(r.center(), 5.0, port_color(track.port));
                        ui.label(format!("P{}", track.port + 1));
                    });
                    let mut text = melee::character_name(s.character).to_string();
                    if let Some(n) = &track.name {
                        text = format!("{text} ({n})");
                    }
                    if track.cpu {
                        text += " [CPU]";
                    }
                    ui.label(text);
                    ui.end_row();
                }
            });
            ui.label(egui::RichText::new(file_name(source.path())).weak().small())
                .on_hover_text(source.path().display().to_string());
        }
        (None, Some(e)) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        (None, None) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading…");
            });
        }
    }

    ui.separator();
    ui.heading("Display");
    let o = &mut source.options;
    let mut follow = o.camera == CameraMode::Follow;
    ui.checkbox(&mut follow, "Follow camera")
        .on_hover_text("Zoom in on the players instead of showing the whole stage");
    o.camera = if follow {
        CameraMode::Follow
    } else {
        CameraMode::Fixed
    };
    ui.checkbox(&mut o.show_hud, "HUD (percent, stocks, frame)");
    ui.checkbox(&mut o.show_action_names, "Action names");
    ui.checkbox(&mut o.show_items, "Items and projectiles");

    for (title, text) in [
        ("Markers", "Markers on the timeline come in a later version."),
        ("Layers", "Drawing layers come in a later version."),
        (
            "Events",
            "Game events (stocks, punishes, edgeguards) come in a later version.",
        ),
    ] {
        ui.separator();
        ui.heading(title);
        ui.label(egui::RichText::new(text).weak().color(Color32::GRAY));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, ViewportCommand, vec2};
    use std::time::{Duration, Instant};
    use svr_core::consts::SKIP_LARGE;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name)
    }

    #[test]
    fn titles_name_characters_and_stage() {
        let l = crate::viewer::sources::twod::load(&fixture("ko-ps-roy-puff-v3.19.1.slp")).unwrap();
        assert_eq!(title(&l), "Roy vs Puff – Pokémon Stadium");
    }

    /// Runs a viewer tab in a headless egui context and clicks its widgets like a user would.
    struct Harness {
        ctx: egui::Context,
        tab: ViewerTab,
        commands: Vec<ViewportCommand>,
        fullscreen: bool,
        /// egui's input time (it detects double clicks by it, not by the wall clock).
        time: f64,
    }

    impl Harness {
        fn new(path: PathBuf) -> Self {
            let ctx = egui::Context::default();
            let tab = ViewerTab::open(path, &ctx, None);
            let mut h = Self {
                ctx,
                tab,
                commands: Vec::new(),
                fullscreen: false,
                time: 0.0,
            };
            let start = Instant::now();
            while h.tab.playback.as_ref().is_none() {
                assert!(h.tab.error().is_none(), "{:?}", h.tab.error());
                assert!(start.elapsed() < Duration::from_secs(30), "loading timed out");
                std::thread::sleep(Duration::from_millis(5));
                h.frame(Vec::new());
            }
            h.frame(Vec::new()); // lay out the loaded state once, so widgets have rects
            h
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 60.0;
            let mut input = RawInput {
                time: Some(self.time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                events,
                ..Default::default()
            };
            input
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .fullscreen = Some(self.fullscreen);
            let mut out = self.ctx.run_ui(input, |ui| self.tab.show(ui));
            out.textures_delta.clear();
            for v in out.viewport_output.into_values() {
                for c in v.commands {
                    if let ViewportCommand::Fullscreen(on) = c {
                        self.fullscreen = on; // what the window would do
                    }
                    self.commands.push(c);
                }
            }
        }

        fn click_at(&mut self, pos: Pos2) {
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
            // Let the double-click window pass so the next click isn't one, and let animations
            // (the side panel sliding) finish: egui advances them by at most one frame per pass.
            self.time += 1.0;
            self.frame(vec![Event::PointerGone]);
            for _ in 0..30 {
                self.frame(Vec::new());
            }
        }

        fn click(&mut self, action: TransportAction) {
            let id = transport::button_id(self.tab.id, action);
            let r = self
                .ctx
                .read_response(id)
                .unwrap_or_else(|| panic!("no {action:?} button"));
            self.click_at(r.rect.center());
        }

        fn frame_no(&self) -> Frame {
            self.tab.playback.as_ref().unwrap().frame()
        }

        fn playing(&self) -> bool {
            self.tab.playback.as_ref().unwrap().is_playing()
        }
    }

    #[test]
    fn every_transport_button_works_with_the_mouse() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        assert_eq!(h.tab.title(), "Roy vs Puff – Pokémon Stadium");
        assert_eq!(h.frame_no(), -123);
        assert_eq!(h.tab.shown_frame(), Some(-123));

        h.click(TransportAction::SkipForward);
        assert_eq!(h.frame_no(), -123 + SKIP_LARGE);
        assert_eq!(
            h.tab.shown_frame(),
            Some(-123 + SKIP_LARGE),
            "seek is drawn in the same frame"
        );
        h.click(TransportAction::StepForward);
        assert_eq!(h.frame_no(), -122 + SKIP_LARGE);
        h.click(TransportAction::StepBack);
        h.click(TransportAction::StepBack);
        assert_eq!(h.frame_no(), -124 + SKIP_LARGE);
        h.click(TransportAction::SkipBack);
        assert_eq!(h.frame_no(), -123, "clamped to the first frame");

        h.click(TransportAction::TogglePlay);
        assert!(h.playing());
        std::thread::sleep(Duration::from_millis(100)); // playback runs on the real clock
        h.click(TransportAction::TogglePlay);
        assert!(!h.playing());
        assert!(h.frame_no() > -123, "it played while the button was clicked");

        assert!(h.tab.side_panel);
        h.click(TransportAction::ToggleSidePanel);
        assert!(!h.tab.side_panel);
        h.click(TransportAction::ToggleSidePanel);
        assert!(h.tab.side_panel);

        h.click(TransportAction::ToggleFullscreen);
        assert!(h.fullscreen);
        h.click(TransportAction::ToggleFullscreen);
        assert!(!h.fullscreen);
        let sent: Vec<_> = h
            .commands
            .iter()
            .filter_map(|c| match c {
                ViewportCommand::Fullscreen(on) => Some(*on),
                _ => None,
            })
            .collect();
        assert_eq!(sent, [true, false]);
    }

    #[test]
    fn viewport_click_plays_and_double_click_goes_fullscreen() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let center = Pos2::new(400.0, 300.0);
        h.click_at(center);
        assert!(h.playing());
        h.click_at(center);
        assert!(!h.playing());

        // A double click: two presses in quick succession.
        let button = |pressed| Event::PointerButton {
            pos: center,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.frame(vec![Event::PointerMoved(center)]);
        h.frame(vec![button(true), button(false)]);
        h.frame(vec![button(true), button(false)]);
        assert!(h.fullscreen);
        assert!(!h.playing(), "a double-click leaves playback as it was");
        h.frame(vec![Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        assert!(!h.fullscreen, "Esc leaves fullscreen");
    }

    #[test]
    fn keys_and_speed() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        h.frame(vec![key(egui::Key::Period)]);
        h.frame(vec![key(egui::Key::Period)]);
        assert_eq!(h.frame_no(), -121);
        h.frame(vec![key(egui::Key::Comma)]);
        assert_eq!(h.frame_no(), -122);
        h.frame(vec![key(egui::Key::Space)]);
        assert!(h.playing());
        h.tab.run(&h.ctx.clone(), vec![TransportAction::SetSpeed(0.5)]);
        assert_eq!(h.tab.playback.as_ref().unwrap().speed(), 0.5);
        h.tab.pause();
        assert!(!h.playing());
    }

    #[test]
    fn unreadable_replay_shows_the_error_without_controls() {
        let ctx = egui::Context::default();
        let mut tab = ViewerTab::open(fixture("does-not-exist.slp"), &ctx, None);
        let start = Instant::now();
        while tab.error().is_none() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
            let mut out = ctx.run_ui(RawInput::default(), |ui| tab.show(ui));
            out.textures_delta.clear();
        }
        assert!(tab.playback.is_none());
        assert_eq!(tab.title(), "does-not-exist.slp");
    }

    #[test]
    fn starts_at_the_requested_frame() {
        let ctx = egui::Context::default();
        let mut tab = ViewerTab::open(fixture("ko-ps-roy-puff-v3.19.1.slp"), &ctx, Some(500));
        let start = Instant::now();
        while tab.shown_frame() != Some(500) {
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
            let mut out = ctx.run_ui(RawInput::default(), |ui| tab.show(ui));
            out.textures_delta.clear();
        }
    }
}
