//! The side panel (11.2): four pages, Mistakes, Events, Notes (markers and drawings) and Replay (who
//! played, and what the view shows). The page last used is kept for every tab.

use super::*;
use crate::app::help;
use svr_core::settings::SidePage;

const PAGES: [(SidePage, &str, &str); 4] = [
    (SidePage::Mistakes, "Mistakes", "Why each punish happened"),
    (
        SidePage::Events,
        "Events",
        "Stocks, edgeguards, tech chases and more: which are shown, and a list to jump to them",
    ),
    (SidePage::Notes, "Notes", "Your markers and drawings"),
    (
        SidePage::Replay,
        "Replay",
        "Who played on which stage, and what the view shows",
    ),
];

/// Key under which a page's tab stores its rect, so tests can click it.
pub fn page_id(tab: Id, page: SidePage) -> Id {
    tab.with(("side-page", format!("{page:?}")))
}

/// What was asked for in the side panel.
#[derive(Default)]
pub(super) struct SideActions {
    pub markers: Vec<MarkerAction>,
    pub events: Vec<EventsAction>,
    pub analysis: Vec<analysis::ui::Action>,
    pub commands: Vec<CommandId>,
}

impl ViewerTab {
    pub(super) fn side(&mut self, ui: &mut Ui, keys: &Keymap) -> SideActions {
        let mut out = SideActions::default();
        let mut page = self.prefs.unwrap_or_default().page;
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (p, name, what) in PAGES {
                let r = ui
                    .selectable_label(page == p, egui::RichText::new(name).size(14.0))
                    .on_hover_text(what);
                ui.ctx().data_mut(|d| d.insert_temp(page_id(self.id, p), r.rect));
                if r.clicked() {
                    page = p;
                }
            }
            help::button(
                ui,
                match page {
                    SidePage::Mistakes => help::Page::Mistakes,
                    SidePage::Events => help::Page::Events,
                    SidePage::Notes => help::Page::Notes,
                    SidePage::Replay => help::Page::Watching,
                },
            );
        });
        self.update_prefs(|p| p.page = page);
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt(self.id.with(("side-scroll", format!("{page:?}"))))
            .show(ui, |ui| {
                if let Some(e) = self.source.error() {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                    return;
                }
                match page {
                    SidePage::Mistakes => self.mistakes_page(ui, &mut out),
                    SidePage::Events => self.events_page(ui, &mut out),
                    SidePage::Notes => self.notes_page(ui, keys, &mut out),
                    SidePage::Replay => self.replay_page(ui),
                }
            });
        out
    }

    fn place(&self) -> Option<events::ui::Place> {
        self.playback.as_ref().map(|pb| events::ui::Place {
            frame: pb.frame(),
            first: pb.first_frame(),
            lead_in: self.event_prefs.thresholds.event_lead_in_frames,
        })
    }

    fn mistakes_page(&mut self, ui: &mut Ui, out: &mut SideActions) {
        let place = self.place().map(|p| analysis::ui::Place {
            frame: p.frame,
            first: p.first,
            lead_in: p.lead_in,
        });
        let players = self.named_players();
        let id = self.id.with("mistakes");
        out.analysis = analysis::ui::section(ui, id, &mut self.analysis, &players, place);
    }

    fn events_page(&mut self, ui: &mut Ui, out: &mut SideActions) {
        let place = self.place();
        let markers = &self.markers;
        out.events = events::ui::section(
            ui,
            self.id.with("events"),
            &mut self.events,
            &self.event_prefs,
            place,
            &|f| markers.has_frame(f),
        );
    }

    fn notes_page(&mut self, ui: &mut Ui, keys: &Keymap, out: &mut SideActions) {
        ui.heading("Markers");
        let add_key = keys.label(CommandId::AddMarker);
        let label = match &add_key {
            Some(k) => format!("Add a marker here ({k})"),
            None => "Add a marker here".into(),
        };
        let add = ui
            .add_enabled(self.playback.is_some(), egui::Button::new(label))
            .on_hover_text("A named place on the timeline: it can have a note, and stop playback");
        if add.clicked() {
            out.commands.push(CommandId::AddMarker);
        }
        let names = layer_names(&self.overlay);
        out.markers = markers::ui::list(
            ui,
            self.id.with("markers"),
            &self.markers,
            add_key.as_deref(),
            &names,
        );
        let bind_key = keys.label(CommandId::BindDrawings);
        marker_switches(ui, self.id, &mut self.marker_rt, bind_key.as_deref());
        ui.checkbox(&mut self.captions, "Notes as captions when presenting")
            .on_hover_text("In presentation mode, show a marker's note over the view while paused on it");
        ui.separator();
        ui.heading("Drawings");
        let source = self.layer_source();
        let scene = scene(self.playback.as_ref(), &self.markers, &self.marker_rt, source);
        self.overlay.layers_panel(ui, keys, &scene);
    }

    fn replay_page(&mut self, ui: &mut Ui) {
        replay_info(ui, &self.source);
        ui.separator();
        ui.heading("What the view shows");
        let view = self.view();
        display_options(ui, &mut self.source, view);
        ui.separator();
        ui.horizontal(|ui| {
            ui.heading("HQ video");
            help::button(ui, help::HQ_VIDEOS);
        });
        if video_section(ui, self.id, self.hq_video.is_some(), self.hq_state.as_ref()) {
            self.render_request = true;
        }
    }

    /// A line for somebody new, until it's put away.
    pub(super) fn tips(&mut self, ui: &mut Ui, keys: &Keymap) {
        if self.prefs.is_none_or(|p| p.tips_done) {
            return;
        }
        let mut done = false;
        egui::Panel::top(self.id.with("tips")).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("New here?");
                for (cmds, what) in [
                    (&[CommandId::TogglePlay][..], "plays and pauses."),
                    (
                        &[CommandId::StepBack, CommandId::StepForward],
                        "go frame by frame.",
                    ),
                ] {
                    for k in cmds.iter().filter_map(|&c| keys.label(c)) {
                        crate::app::keybinds::ui::keycap(ui, &k);
                    }
                    ui.label(what);
                }
                ui.label(
                    "\"Mistakes\" on the right says why each punish happened. Rest the mouse on anything to read what it is.",
                );
                if let Some(k) = keys.label(CommandId::Help) {
                    crate::app::keybinds::ui::keycap(ui, &k);
                    ui.label("opens the guide.");
                }
                let r = ui.button("Got it");
                ui.ctx()
                    .data_mut(|d| d.insert_temp(self.id.with("tips-done"), r.rect));
                done = r.clicked();
            });
        });
        if done {
            self.update_prefs(|p| p.tips_done = true);
        }
    }
}

fn replay_info(ui: &mut Ui, source: &TwoDSource) {
    let Some(l) = source.loaded() else {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Loading…");
        });
        return;
    };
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
                ui.label(format!("P{}", track.port + 1))
                    .on_hover_text("The controller port");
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

fn display_options(ui: &mut Ui, source: &mut TwoDSource, view: SourceKind) {
    let o = &mut source.options;
    if view == SourceKind::Video {
        ui.weak("The HQ video shows what the game shows. These are for the 2D and 3D views.");
    }
    let mut follow = o.camera == CameraMode::Follow;
    let two_d = view == SourceKind::TwoD;
    ui.add_enabled(two_d, egui::Checkbox::new(&mut follow, "Follow camera"))
        .on_hover_text("Zoom in on the players instead of showing the whole stage")
        .on_disabled_hover_text("Only in the 2D view: the 3D view has the game's own camera");
    o.camera = if follow {
        CameraMode::Follow
    } else {
        CameraMode::Fixed
    };
    ui.checkbox(&mut o.show_hud, "Percent, stocks and time");
    ui.add_enabled(
        two_d,
        egui::Checkbox::new(&mut o.show_action_names, "Action names"),
    )
    .on_hover_text("What each character is doing, written beside it")
    .on_disabled_hover_text("Only in the 2D view");
    ui.checkbox(&mut o.show_items, "Items and projectiles");
    if view == SourceKind::ThreeD {
        ui.weak("Drag with the right mouse button to turn the camera; the mouse wheel zooms.");
    }
}

/// The id of the "Make HQ video" button (for tests).
pub fn render_button_id(tab: Id) -> Id {
    tab.with("render-hq")
}

/// Whether there is an HQ video, how far it is, or a button to make it. Returns true when that was
/// pressed.
fn video_section(ui: &mut Ui, tab: Id, available: bool, state: Option<&RenderState>) -> bool {
    use crate::app::render::{describe, in_progress, progress};
    if available {
        ui.weak("Made: the switch below the view shows it.");
        return false;
    }
    match state {
        Some(s) if in_progress(s) => {
            let bar = egui::ProgressBar::new(progress(s).unwrap_or(0.0))
                .show_percentage()
                .desired_width(ui.available_width().min(220.0));
            ui.add(bar).on_hover_text(describe(s));
            false
        }
        state => {
            let failed = state.filter(|s| matches!(s, RenderState::Failed(_)));
            if let Some(s) = failed {
                ui.colored_label(ui.visuals().warn_fg_color, describe(s));
            }
            let text = if failed.is_some() {
                "Make HQ video again"
            } else {
                "Make HQ video"
            };
            let b = ui.button(text);
            ui.ctx()
                .data_mut(|d| d.insert_temp(render_button_id(tab), b.rect));
            b.on_hover_text(
                "Record this game from the real one with Slippi's playback Dolphin (takes up to as long as the game)",
            )
            .clicked()
        }
    }
}
