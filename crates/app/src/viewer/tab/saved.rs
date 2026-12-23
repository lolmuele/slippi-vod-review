//! A viewer tab as a session saves it (4.1): [`ViewerTab::state`] and
//! [`ViewerTab::from_state`], and whether the tab has unsaved changes.

use super::ViewerTab;
use crate::session::state::{
    Baseline, Camera, TabContent, TabDisplay, popup_types_in, unsaved, with_popup_types,
};
use crate::viewer::analysis::TabAnalysis;
use crate::viewer::events::{EventLayout, TabEvents};
use crate::viewer::markers::Markers;
use crate::viewer::sources::twod::camera::CameraMode;
use eframe::egui;
use serde_json::{Map, Value};
use svr_core::consts::FIRST_FRAME;
use svr_core::types::{ReplayRef, VerdictReview, ViewState, ViewerTabState};
use uuid::Uuid;

/// What a tab knows about the session it belongs to.
pub(super) struct TabSession {
    /// The tab's id in session files.
    pub uuid: Uuid,
    /// The tab as last saved or opened; `None` for a tab that was never saved.
    pub saved: Option<Box<Baseline>>,
    /// The replay's size and hash from the session, kept for saving while the file is missing.
    pub replay: Option<ReplayRef>,
    /// The display options as read, including keys this version doesn't know.
    pub display_base: Map<String, Value>,
    /// Speed to set once the replay is loaded.
    pub start_speed: Option<f32>,
}

impl TabSession {
    pub fn new() -> Self {
        Self {
            uuid: Uuid::new_v4(),
            saved: None,
            replay: None,
            display_base: Map::new(),
            start_speed: None,
        }
    }

    /// For a duplicated tab: a new tab (new id, never saved) that shows the same things.
    pub fn duplicate(&self) -> Self {
        Self {
            replay: self.replay.clone(),
            display_base: self.display_base.clone(),
            ..Self::new()
        }
    }
}

impl ViewerTab {
    /// Open a tab from a session: the replay is read in the background and shown from the
    /// saved frame at the saved speed.
    pub fn from_state(state: &ViewerTabState, ctx: &egui::Context) -> Self {
        let mut tab = Self::open(state.replay.path.clone(), ctx, Some(state.view.frame));
        if state.custom_title {
            tab.set_custom_title(Some(state.title.clone()));
        }
        tab.markers = Markers::from_list(state.markers.clone());
        tab.overlay.set_layers(state.layers.clone());
        let display = TabDisplay::from_map(&state.view.display);
        tab.set_display(display);
        tab.set_view(state.view.source);
        // An empty list means the defaults (and is what tabs saved before 5.2 have), unless
        // the user switched every type off.
        let types = &state.view.enabled_event_types;
        let chosen = (display.no_event_types || !types.is_empty()).then(|| types.clone());
        tab.analysis = TabAnalysis::new(state.reviews.clone());
        tab.analysis.rows = display.mistake_rows;
        tab.analysis.notes = display.mistake_notes;
        tab.events = TabEvents::new(
            chosen,
            EventLayout::from_flags(display.combined_events, display.events_by_player),
        )
        .with_popups(popup_types_in(&state.view.display));
        tab.session = TabSession {
            uuid: state.id,
            saved: Some(Box::new(Baseline::new(state.clone()))),
            replay: Some(state.replay.clone()),
            display_base: state.view.display.clone(),
            start_speed: Some(state.view.speed),
        };
        tab
    }

    /// The tab as a session saves it. The replay's hash is what the tab knew (the session
    /// worker fills it in from the file before writing).
    pub fn state(&self) -> ViewerTabState {
        let path = self.path().to_path_buf();
        let replay = match &self.session.replay {
            Some(r) if r.path == path => r.clone(),
            _ => ReplayRef {
                path,
                sha256: String::new(),
                size: 0,
            },
        };
        let (frame, speed) = match &self.playback {
            Some(pb) => (pb.frame(), pb.speed()),
            None => (
                self.start_frame.unwrap_or(FIRST_FRAME),
                self.session.start_speed.unwrap_or(1.0),
            ),
        };
        ViewerTabState {
            id: self.session.uuid,
            title: self.title(),
            custom_title: self.custom_title.is_some(),
            replay,
            markers: self.markers.all().to_vec(),
            layers: self.overlay.layers().to_vec(),
            reviews: self.analysis.reviews().to_vec(),
            view: ViewState {
                frame,
                speed,
                source: self.saved_view(),
                enabled_event_types: self.events.saved_list(&self.event_prefs),
                display: with_popup_types(
                    self.display().merge_into(&self.session.display_base),
                    self.events.saved_popups(&self.event_prefs),
                ),
            },
        }
    }

    /// What the coach said about the replay's verdicts (9.7).
    pub fn reviews(&self) -> &[VerdictReview] {
        self.analysis.reviews()
    }

    /// The tab's id in session files.
    pub fn uuid(&self) -> Uuid {
        self.session.uuid
    }

    /// Whether the tab has changes a save would keep (see [`unsaved`]).
    pub fn is_unsaved(&self) -> bool {
        let event_types = self.events.saved_list(&self.event_prefs);
        let popup_types = self.events.saved_popups(&self.event_prefs);
        let now = TabContent {
            replay: self.path(),
            custom_title: self.custom_title.as_deref(),
            markers: self.markers.all(),
            layers: self.overlay.layers(),
            reviews: self.analysis.reviews(),
            display: self.display(),
            source: self.saved_view(),
            event_types: &event_types,
            popup_types: popup_types.as_deref(),
        };
        unsaved(&now, self.session.saved.as_deref())
    }

    /// The tab was saved as `state` (what the session worker wrote, with the replay's hash).
    pub fn mark_saved(&mut self, state: &ViewerTabState) {
        self.session.replay = Some(state.replay.clone());
        self.session.display_base = state.view.display.clone();
        self.session.saved = Some(Box::new(Baseline::new(state.clone())));
    }

    /// The same tab showing `replay` instead (it was found somewhere else, 4.2): a new tab
    /// that keeps everything else, and still counts the saved replay as what was saved.
    pub fn relinked(&self, replay: ReplayRef, ctx: &egui::Context) -> Self {
        let mut state = self.state();
        state.replay = replay;
        let mut tab = Self::from_state(&state, ctx);
        tab.session.saved = self.session.saved.clone();
        tab
    }

    /// The session file had `replay`, but the tab was opened with the place it was found
    /// instead (4.2): the change is unsaved until the session is saved again.
    pub fn saved_with_replay(&mut self, replay: ReplayRef) {
        if let Some(b) = &mut self.session.saved {
            b.state.replay = replay;
        }
    }

    /// Treat the tab as never saved (it was recovered after a crash).
    pub fn forget_saved(&mut self) {
        self.session.saved = None;
    }

    fn display(&self) -> TabDisplay {
        let o = &self.source.options;
        TabDisplay {
            camera: match o.camera {
                CameraMode::Fixed => Camera::Fixed,
                CameraMode::Follow => Camera::Follow,
            },
            show_hud: o.show_hud,
            show_action_names: o.show_action_names,
            show_items: o.show_items,
            side_panel: self.side_panel,
            markers_armed: self.marker_rt.armed(),
            bind_drawings: self.marker_rt.bind_drawings(),
            captions: self.captions,
            combined_events: self.events.layout == EventLayout::Combined,
            events_by_player: self.events.layout == EventLayout::ByPlayer,
            no_event_types: self.events.chosen().is_some_and(<[String]>::is_empty),
            mistake_rows: self.analysis.rows,
            mistake_notes: self.analysis.notes,
        }
    }

    fn set_display(&mut self, d: TabDisplay) {
        let o = &mut self.source.options;
        o.camera = match d.camera {
            Camera::Fixed => CameraMode::Fixed,
            Camera::Follow => CameraMode::Follow,
        };
        o.show_hud = d.show_hud;
        o.show_action_names = d.show_action_names;
        o.show_items = d.show_items;
        self.side_panel = d.side_panel;
        self.marker_rt.set_armed(d.markers_armed);
        self.marker_rt.set_bind_drawings(d.bind_drawings);
        self.captions = d.captions;
        self.events.layout = EventLayout::from_flags(d.combined_events, d.events_by_player);
    }
}
