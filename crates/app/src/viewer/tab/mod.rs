//! A viewer tab (plan 2.3): one replay with its own playback controller.
//!
//! Layout: the viewport (2D source in a 16:9 box, the drawing overlay on top of it) fills the
//! middle, the transport bar (with the switch between 2D, 3D and HQ video, [`views`]) and the
//! timeline sit below it, and a collapsible side panel ([`side`]) on the right has pages for the
//! mistakes, the events, the notes (markers and drawings) and the replay itself.
//! In fullscreen only the viewport and the controls below it are shown.
//!
//! Mouse: click the view to play/pause, double-click it for fullscreen; in draw mode the
//! pointer draws instead (`viewer::overlay`). Keys come from the
//! keybinding system (`app::keybinds`) as commands, which map onto the same
//! [`TransportAction`]s as the buttons.

pub mod present;
mod saved;
pub mod side;
pub mod transport;
pub mod views;

use crate::app::keybinds::{CommandId, Keymap};
use crate::app::takeover::{Here, PlayerHere};
use crate::viewer::analysis::{self, TabAnalysis};
use crate::viewer::events::{self, Detection, EventPrefs, TabEvents, ui::EventsAction};
use crate::viewer::markers::actions::{self as marker_actions, MarkerRuntime};
use crate::viewer::markers::{self, Markers, ui::MarkerAction};
use crate::viewer::overlay::{self, Overlay};
use crate::viewer::playback::{Clock, PlaybackController};
use crate::viewer::sources::threed::sounds::follow::Shows;
use crate::viewer::sources::threed::{self, ThreeDSource};
use crate::viewer::sources::twod::camera::CameraMode;
use crate::viewer::sources::twod::paint::port_color;
use crate::viewer::sources::twod::{Loaded, TwoDSource};
use crate::viewer::sources::video::{Sound, VideoGl, VideoSource, WithVideo};
use crate::viewer::timeline::{self, Playhead, Timeline, TimelineAction, Track};
use eframe::egui::{self, Color32, Id, Sense, Ui};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::melee;
use svr_core::msg::{RenderInfo, RenderState};
use svr_core::types::{LayerSource, SourceKind, TakeOverPoint};
use transport::{BarState, TransportAction};

pub struct ViewerTab {
    id: Id,
    source: TwoDSource,
    /// The 3D view (6.6), made when first switched on; it draws the frame `source` was given.
    three: Option<ThreeDSource>,
    /// The view the tab was switched to; `None` until the first time it's shown.
    wanted_view: Option<SourceKind>,
    /// What the viewer remembers between tabs (the app sets it before [`ViewerTab::show`], once it
    /// has the settings), and a change of it for the app to store.
    pub prefs: Option<views::ViewerPrefs>,
    prefs_request: Option<views::ViewerPrefs>,
    /// 3D was asked for without a disc.
    disc_request: bool,
    /// The Melee disc image from the settings (the app sets it before [`ViewerTab::show`]).
    pub iso: Option<PathBuf>,
    /// The HQ render of this replay (6.2), if there is one, and what mpv needs from eframe (the
    /// app sets both before [`ViewerTab::show`]).
    pub hq_video: Option<(PathBuf, RenderInfo)>,
    pub video_gl: Option<VideoGl>,
    /// This replay's render while it's being made or after it failed (the app sets it too).
    pub hq_state: Option<RenderState>,
    /// "Render HQ" was pressed in the side panel: for the app to start the render.
    render_request: bool,
    /// The HQ video is being made: say so when it's done.
    video_awaited: bool,
    /// A note shown over the view for a moment, and since when.
    note: Option<(std::time::Instant, String)>,
    /// The HQ video (6.3), made when first switched on; shown instead of the 2D / 3D view.
    video: Option<VideoSource>,
    /// Whether the controller drove the video on the last tick (a change tells it to resync).
    video_active: bool,
    /// Created once the replay is loaded.
    playback: Option<PlaybackController>,
    /// Frame to show first (`--frame`), applied when the replay is loaded.
    start_frame: Option<Frame>,
    side_panel: bool,
    /// Where the view was drawn last (Dolphin's window goes over it in a take-over).
    pub view_rect: Option<egui::Rect>,
    timeline: Timeline,
    /// Timeline rows: the stock-loss tracks, then whatever [`ViewerTab::set_track`] added.
    tracks: Vec<Track>,
    /// The name the user gave the tab; `None` = the automatic title.
    custom_title: Option<String>,
    /// Drawings over the viewport, and draw mode.
    overlay: Overlay,
    markers: Markers,
    /// The marker whose editor window is open.
    editing_marker: Option<uuid::Uuid>,
    /// What markers do when playback reaches them (3.4).
    marker_rt: MarkerRuntime,
    /// Presentation mode (3.5), and whether marker actions were on before it turned them on.
    presenting: Option<bool>,
    /// Show the note of the marker paused on as a caption while presenting.
    captions: bool,
    /// The tab's place in a session file (4.1).
    session: saved::TabSession,
    /// Game events: the types shown and what was detected (5.2).
    events: TabEvents,
    /// The settings' event thresholds and default types (the app sets them before [`ViewerTab::show`]).
    pub event_prefs: EventPrefs,
    /// Why each punish happened, and what the coach says about it (9.7).
    analysis: TabAnalysis,
    /// What the mistakes' rows were last built from.
    analysis_tracks_key: Option<analysis::TracksKey>,
    /// What the event tracks were last built from, so they're only rebuilt when it changes.
    event_tracks_key: Option<EventTracksKey>,
    /// "Save as default" was pressed: the types for the app to store in the settings.
    /// "Save as default": the timeline types and the pop-up types.
    default_events_request: Option<(Vec<String>, Vec<String>)>,
    /// The HQ video's sound, from the settings (the app sets it before [`ViewerTab::show`]).
    pub sound: Sound,
    /// The sound was changed here: for the app to store in the settings.
    sound_request: Option<Sound>,
}

/// What the event tracks depend on: the shown types, the layout, the events, the lead-in.
type EventTracksKey = (Vec<String>, events::EventLayout, usize, Frame);

/// Behind the letterbox bars of the viewport box.
const LETTERBOX: Color32 = Color32::from_gray(8);

/// Numbers the tabs, so two tabs of the same replay don't share egui state.
static NEXT_TAB: AtomicU64 = AtomicU64::new(0);

impl ViewerTab {
    /// Start loading `path` (in the background) and show it from `start_frame` (or the start).
    pub fn open(path: PathBuf, ctx: &egui::Context, start_frame: Option<Frame>) -> Self {
        let wake = ctx.clone();
        let id = Id::unique(("viewer-tab", NEXT_TAB.fetch_add(1, Ordering::Relaxed)));
        Self {
            id,
            source: TwoDSource::open(path, move || wake.request_repaint()),
            three: None,
            wanted_view: None,
            prefs: None,
            prefs_request: None,
            disc_request: false,
            iso: None,
            hq_video: None,
            video_gl: None,
            hq_state: None,
            render_request: false,
            video_awaited: false,
            note: None,
            video: None,
            video_active: false,
            playback: None,
            start_frame,
            side_panel: true,
            view_rect: None,
            timeline: Timeline::default(),
            tracks: Vec::new(),
            custom_title: None,
            overlay: Overlay::new(id.with("overlay")),
            markers: Markers::default(),
            editing_marker: None,
            marker_rt: MarkerRuntime::default(),
            presenting: None,
            captions: true,
            session: saved::TabSession::new(),
            events: TabEvents::default(),
            analysis: TabAnalysis::default(),
            analysis_tracks_key: None,
            event_prefs: EventPrefs::default(),
            event_tracks_key: None,
            default_events_request: None,
            sound: Sound::default(),
            sound_request: None,
        }
    }

    /// A new tab on the same replay, at the same frame, with the same display options, name
    /// and drawings (not their undo history). The copy reads the file again (in the
    /// background, like any new tab).
    pub fn duplicate(&self, ctx: &egui::Context) -> Self {
        let frame = match &self.playback {
            Some(pb) => Some(pb.frame()),
            None => self.start_frame,
        };
        let mut copy = Self::open(self.path().to_path_buf(), ctx, frame);
        copy.source.options = self.source.options;
        copy.wanted_view = self.wanted_view;
        copy.prefs = self.prefs;
        copy.iso = self.iso.clone();
        copy.hq_video = self.hq_video.clone();
        copy.video_gl = self.video_gl.clone();
        copy.side_panel = self.side_panel;
        copy.custom_title = self.custom_title.clone();
        copy.overlay = self.overlay.duplicate(copy.overlay.id());
        copy.markers = self.markers.clone();
        copy.marker_rt = self.marker_rt.duplicate();
        copy.marker_rt.set_armed(self.markers_armed());
        copy.captions = self.captions;
        copy.session = self.session.duplicate();
        copy.events = self.events.duplicate();
        copy.analysis = self.analysis.duplicate();
        copy.event_prefs = self.event_prefs.clone();
        copy.sound = self.sound;
        copy.session.start_speed = match &self.playback {
            Some(pb) => Some(pb.speed()),
            None => self.session.start_speed,
        };
        copy
    }

    /// Stable egui id of this tab (unique even for two tabs of the same replay).
    pub fn id(&self) -> Id {
        self.id
    }

    /// The events popped up in the view at the shown frame (I.1).
    pub fn popups_now(&self) -> Vec<events::popup::Popup> {
        let (Some(pb), Some(all)) = (&self.playback, self.events.events()) else {
            return Vec::new();
        };
        events::popup::active(all, &self.events.popup_types(&self.event_prefs), pb.frame())
    }

    /// What's wrong with the replay, once it's loaded and turned out damaged.
    pub fn damage(&self) -> Option<&str> {
        self.source.loaded().and_then(|l| l.damage.as_deref())
    }

    pub fn path(&self) -> &Path {
        self.source.path()
    }

    /// The name the user gave the tab, else [`ViewerTab::auto_title`].
    pub fn title(&self) -> String {
        match &self.custom_title {
            Some(t) => t.clone(),
            None => self.auto_title(),
        }
    }

    /// "Fox vs Marth – Battlefield" once loaded, the file name before.
    pub fn auto_title(&self) -> String {
        match self.source.loaded() {
            Some(l) => title(l),
            None => file_name(self.path()),
        }
    }

    pub fn custom_title(&self) -> Option<&str> {
        self.custom_title.as_deref()
    }

    /// Rename the tab; empty text (or `None`) goes back to the automatic title.
    pub fn set_custom_title(&mut self, title: Option<String>) {
        self.custom_title = title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    }

    /// Whether the tab is in draw mode (the draw-mode keys are live then).
    pub fn draw_mode(&self) -> bool {
        self.overlay.draw_mode()
    }

    /// Whether the replay is still being read.
    pub fn is_loading(&self) -> bool {
        self.source.loaded().is_none() && self.source.error().is_none()
    }

    /// Pick up the replay once it's read. [`ViewerTab::show`] does this too; the app calls it
    /// for hidden tabs so their titles are right in the tab bar.
    pub fn poll(&mut self) {
        if self.source.poll()
            && let Some((first, last)) = self.source.frame_range()
        {
            let mut pb = PlaybackController::new(Default::default(), first, last);
            if let Some(f) = self.start_frame.take() {
                pb.seek(f);
            }
            if let Some(speed) = self.session.start_speed.take() {
                pb.set_speed(speed);
            }
            self.playback = Some(pb);
            if let Some(l) = self.source.loaded() {
                for track in timeline::track::stock_tracks(&l.game) {
                    self.set_track(track);
                }
            }
            self.set_track(self.markers.track());
        }
    }

    /// The current frame, once loaded.
    #[cfg(test)]
    pub fn frame(&self) -> Option<Frame> {
        self.playback.as_ref().map(PlaybackController::frame)
    }

    /// Whether the replay is playing.
    #[cfg(test)]
    pub fn is_playing(&self) -> bool {
        self.playback.as_ref().is_some_and(PlaybackController::is_playing)
    }

    /// The frame on screen, once the replay is loaded.
    pub fn shown_frame(&self) -> Option<Frame> {
        self.playback.as_ref().map(|_| self.source.frame())
    }

    /// The replay's first and last frame, once it's read.
    pub fn frame_range(&self) -> Option<(Frame, Frame)> {
        self.source.frame_range()
    }

    pub fn error(&self) -> Option<&str> {
        self.source.error()
    }

    /// Add a timeline track, or replace the one with the same id (markers 3.3, events 5.2).
    pub fn set_track(&mut self, track: Track) {
        match self.tracks.iter_mut().find(|t| t.id == track.id) {
            Some(t) => *t = track,
            None => self.tracks.push(track),
        }
    }

    /// Remove the timeline track with this id, if there is one.
    #[allow(dead_code)] // nothing removes a single track yet
    pub fn remove_track(&mut self, id: &str) {
        self.tracks.retain(|t| t.id != id);
    }

    /// The HQ video's sound after the user changed it here (each change, also while the volume
    /// is being dragged), for the app to keep and store.
    pub fn take_sound_request(&mut self) -> Option<Sound> {
        self.sound_request.take()
    }

    /// The types to store as the default for new tabs, once per press of "Save as default".
    pub fn take_default_events_request(&mut self) -> Option<(Vec<String>, Vec<String>)> {
        self.default_events_request.take()
    }

    /// Ask for the replay's events once it's loaded (again when the thresholds change), pick
    /// them up, and rebuild the event tracks when what they show changed.
    fn update_events(&mut self, ctx: &egui::Context) {
        let Some(first) = self.playback.as_ref().map(PlaybackController::first_frame) else {
            return;
        };
        let t = self.event_prefs.thresholds.clone();
        if self.events.needs_request(&t) {
            self.events.detection = match events::service::request(ctx, self.path(), &t) {
                Ok(()) => Detection::Waiting(t),
                Err(e) => Detection::Failed(t, e),
            };
        }
        if let Detection::Waiting(t) = &self.events.detection
            && let Some(outcome) = events::service::result(self.path(), t)
        {
            let t = t.clone();
            self.events.detection = match outcome {
                Ok(found) => Detection::Ready(t, found),
                Err(e) => Detection::Failed(t, e),
            };
        }
        let lead_in = self.event_prefs.thresholds.event_lead_in_frames;
        let key = (
            self.events.enabled(&self.event_prefs),
            self.events.layout,
            self.events
                .events()
                .map_or(0, |e| std::sync::Arc::as_ptr(e) as usize),
            lead_in,
        );
        if self.event_tracks_key.as_ref() != Some(&key) {
            self.tracks.retain(|t| !events::is_event_track(&t.id));
            let stocks = self.stock_tracks();
            self.tracks
                .extend(self.events.tracks(&self.event_prefs, lead_in, first, &stocks));
            self.event_tracks_key = Some(key);
            self.analysis_tracks_key = None; // their rows go below these
        }
        self.update_analysis(ctx);
    }

    /// The same for why each punish happened (9.7).
    fn update_analysis(&mut self, ctx: &egui::Context) {
        let prefs = analysis::service::Prefs::new(self.event_prefs.thresholds.clone(), self.iso.as_deref());
        let path = self.path().to_path_buf();
        self.analysis.update(ctx, &path, prefs);
        let key = self.analysis.tracks_key();
        if self.analysis_tracks_key.as_ref() != Some(&key) {
            self.tracks.retain(|t| !analysis::is_track(&t.id));
            let stocks = self.stock_tracks();
            self.tracks.extend(self.analysis.tracks(&stocks));
            self.analysis_tracks_key = Some(key);
        }
    }

    fn stock_tracks(&self) -> Vec<Track> {
        let stocks = self
            .tracks
            .iter()
            .filter(|t| t.id.starts_with(STOCK_TRACK_PREFIX));
        stocks.cloned().collect()
    }

    /// The players as the "Mistakes" section names them.
    fn named_players(&self) -> Vec<analysis::ui::Named> {
        let stocks = self
            .tracks
            .iter()
            .filter_map(|t| Some((t.id.strip_prefix(STOCK_TRACK_PREFIX)?.parse::<u8>().ok()?, t)));
        stocks
            .filter_map(|(n, t)| {
                Some(analysis::ui::Named {
                    port: n.checked_sub(1)?,
                    name: t.label.clone(),
                    color: t.label_color.unwrap_or(egui::Color32::GRAY),
                })
            })
            .collect()
    }

    /// Something asked for in the "Mistakes" section.
    fn analysis_action(&mut self, action: analysis::ui::Action) {
        use analysis::ui::Action;
        match action {
            Action::Show(f) => self.seek(f),
            Action::Watch(f) => {
                if let Some(pb) = &mut self.playback {
                    pb.seek(f);
                    pb.play();
                }
            }
            Action::CreateMarkers(keys) => {
                let judged = self.analysis.judged();
                let pause = self.analysis.pause_markers;
                let made = judged
                    .iter()
                    .filter(|j| keys.contains(&j.key()))
                    .filter(|j| self.markers.insert(analysis::marker_for(j, pause)).is_some())
                    .count();
                self.analysis.note = Some(made_markers(made, keys.len()));
            }
        }
    }

    /// Pause and show `frame` (a link from elsewhere in the app, like the details panel's
    /// stocks); before the replay is loaded, it's shown from there.
    pub fn seek(&mut self, frame: Frame) {
        match &mut self.playback {
            Some(pb) => {
                pb.pause();
                pb.seek(frame);
            }
            None => self.start_frame = Some(frame),
        }
    }

    /// Stop playing (the tab was hidden).
    pub fn pause(&mut self) {
        if let Some(pb) = &mut self.playback {
            pb.pause();
        }
        if let Some(v) = &mut self.video {
            v.pause_now();
        }
    }

    /// Free the video player (mpv and its GL objects) while the GL context is current: the app
    /// calls this from `App::on_exit`.
    pub fn release_video(&mut self) {
        if let Some(v) = &mut self.video {
            v.release();
        }
    }

    /// Why the HQ video can't be shown, if it can't.
    pub fn video_error(&self) -> Option<&str> {
        self.video.as_ref().and_then(VideoSource::error)
    }

    /// "Render HQ" was pressed in the side panel (once per press): the app starts the render.
    pub fn take_render_request(&mut self) -> bool {
        std::mem::take(&mut self.render_request)
    }

    /// The frame on screen for a take-over (7.2), once the replay is loaded.
    pub fn take_over_here(&self) -> Option<Here> {
        let l = self.source.loaded()?;
        let frame = self.shown_frame()?;
        let players = l.game.players.iter().filter(|p| !p.follower).filter_map(|p| {
            let character = melee::character_name(p.first_state()?.character);
            Some(PlayerHere {
                port: p.port,
                name: match &p.name {
                    Some(n) => format!("{character} ({n})"),
                    None => character.to_string(),
                },
                cpu: p.cpu,
            })
        });
        Some(Here {
            replay: self.path().to_path_buf(),
            frame,
            players: players.collect(),
            prepared: self.markers.on_frame(frame).and_then(|m| m.take_over),
        })
    }

    /// Prepare a take-over at the frame on screen: on the marker there, or on a new one.
    pub fn prepare_take_over(&mut self, point: TakeOverPoint) {
        let Some(frame) = self.shown_frame() else { return };
        let is_new = !self.markers.has_frame(frame);
        let id = self.markers.add(frame);
        if let Some(m) = self.markers.get_mut(id) {
            m.take_over = Some(point);
            if is_new {
                m.label = crate::app::takeover::summary(&point);
            }
        }
        self.set_track(self.markers.track());
    }

    /// The view drawings are made over (layers drawn over the other one are hidden).
    fn layer_source(&self) -> LayerSource {
        match self.view() {
            _ if self.video_active => LayerSource::Video,
            SourceKind::ThreeD => LayerSource::ThreeD,
            _ => LayerSource::TwoD,
        }
    }

    /// The playback controller and the video, for the HQ video self-check (`--video-check`).
    pub fn video_check_parts(&mut self) -> Option<(&mut PlaybackController, &VideoSource)> {
        let video = self.video.as_ref().filter(|_| self.video_active)?;
        Some((self.playback.as_mut()?, video))
    }

    /// A marker at `frame` that pauses playback, with marker actions on (the self-check).
    pub fn add_pause_marker(&mut self, frame: Frame) {
        let id = self.markers.add(frame);
        if let Some(m) = self.markers.get_mut(id) {
            marker_actions::ensure_pause(m);
        }
        self.marker_rt.set_armed(true);
    }

    /// Make, feed and pump the video when it's switched on and there is a render; pause it when
    /// it isn't shown. True when the controller should drive it this frame.
    fn update_video(&mut self, ctx: &egui::Context) -> bool {
        let on = self.view() == SourceKind::Video;
        let (true, Some((path, info)), Some(gl)) = (on, self.hq_video.as_ref(), self.video_gl.clone()) else {
            if let Some(v) = &mut self.video {
                v.pause_now();
            }
            return false;
        };
        if self.video.as_ref().is_none_or(|v| v.path() != path) {
            self.video = Some(VideoSource::new(path.clone(), info));
        }
        let Some(v) = &mut self.video else { return false };
        v.set_sound(self.sound);
        v.pump(&gl, ctx);
        v.error().is_none()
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

    /// Draw the tab into `ui` (all of it) and advance playback. `commands` are this frame's
    /// keyboard commands (the app takes them from the input); `keys` labels the tooltips.
    pub fn show(&mut self, ui: &mut Ui, keys: &Keymap, commands: &[CommandId]) {
        let ctx = ui.ctx().clone();
        self.poll();
        self.start_view();
        self.notice_new_video(keys.label(CommandId::SwitchSource));
        self.update_events(&ctx);
        let fullscreen = Self::is_fullscreen(&ctx);
        let mut actions = Vec::new();
        for &cmd in commands {
            if cmd == CommandId::Back && self.editing_marker.is_some() {
                self.editing_marker = None; // Esc closes the marker's window first
            } else if cmd == CommandId::Back && self.overlay.draw_mode() {
                self.overlay.set_draw_mode(false); // Esc leaves draw mode before fullscreen
            } else if cmd == CommandId::Back && self.presenting() {
                self.set_presenting(false); // then presentation mode
            } else if self.presenting() && self.present_command(cmd) {
                // ← / → went to a marker
            } else if cmd == CommandId::SwitchSource {
                self.switch_view();
            } else if cmd == CommandId::ClearLayer {
                self.delete_drawing(keys);
            } else if !self.overlay.command(cmd)
                && !self.marker_command(cmd, &mut actions)
                && !self.event_command(cmd, &mut actions)
            {
                actions.extend(transport::for_command(cmd));
            }
        }
        let mut asked = side::SideActions::default();
        if !fullscreen && !self.presenting() {
            self.tips(ui, keys);
            let panel = egui::Panel::right(self.id.with("side"))
                .resizable(true)
                .default_size(320.0)
                .min_size(240.0);
            let mut open = self.side_panel;
            panel.show_collapsible(ui, &mut open, |ui| asked = self.side(ui, keys));
            self.side_panel = open;
        }
        let side::SideActions {
            markers: mut marker_actions,
            events: event_actions,
            analysis: analysis_actions,
            commands,
        } = asked;
        for cmd in commands {
            self.marker_command(cmd, &mut actions);
        }

        let state = self.playback.as_ref().map(|pb| BarState {
            frame: pb.frame(),
            first_frame: pb.first_frame(),
            last_frame: pb.last_frame(),
            playing: pb.is_playing(),
            speed: pb.speed(),
            side_panel: self.side_panel,
            fullscreen,
            draw_mode: self.overlay.draw_mode(),
            presenting: self.presenting(),
            sound: (self.video_active || self.has_3d_sound()).then_some(self.sound),
            view: self.view(),
            view_problems: views::VIEWS.map(|v| self.view_problem(v)),
            video_progress: self.video_progress(),
        });
        egui::Panel::bottom(self.id.with("controls")).show(ui, |ui| {
            // The panel's own width: anything wider would run on under the side panel.
            let width = ui.available_width();
            ui.add_space(2.0);
            if let Some(d) = self.source.loaded().and_then(|l| l.damage.as_deref()) {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Incomplete replay: {d}. It plays up to that point."),
                );
            }
            actions.extend(transport::bar(ui, self.id, state.as_ref(), keys));
            let playhead = state.as_ref().map(|s| Playhead {
                frame: s.frame,
                first: s.first_frame,
                last: s.last_frame,
                playing: s.playing,
            });
            let timeline_id = self.id.with("timeline");
            // Presenting keeps only the markers' row.
            let shown_tracks: std::borrow::Cow<[Track]> = if self.presenting() {
                let markers_only = |t: &&Track| t.id == markers::TRACK_ID;
                self.tracks.iter().filter(markers_only).cloned().collect()
            } else {
                shown_rows(&self.tracks, self.events.layout)
            };
            let timeline_actions = ui
                .scope(|ui| {
                    ui.set_max_width(width);
                    self.timeline
                        .show(ui, timeline_id, playhead.as_ref(), &shown_tracks)
                })
                .inner;
            for a in timeline_actions {
                match a {
                    TimelineAction::Seek(f) => actions.push(TransportAction::Seek(f)),
                    TimelineAction::ItemDoubleClicked { track, index } if track == markers::TRACK_ID => {
                        if let Some(m) = self.markers.at_index(index) {
                            marker_actions.push(MarkerAction::Edit(m.id));
                        }
                    }
                    TimelineAction::ItemMoved { track, index, to } if track == markers::TRACK_ID => {
                        if let (Some(m), Some(s)) = (self.markers.at_index(index), state.as_ref()) {
                            let id = m.id;
                            self.markers.move_to(id, to, s.first_frame, s.last_frame);
                        }
                    }
                    // Events (5.3) react to their items here; clicks already seek.
                    _ => {}
                }
            }
            ui.add_space(2.0);
        });

        for a in event_actions {
            self.event_action(a, &mut actions);
        }
        for a in analysis_actions {
            self.analysis_action(a);
        }
        // The section's changes show on the timeline in this same frame.
        self.update_events(&ctx);

        let names = layer_names(&self.overlay);
        marker_actions.extend(markers::ui::editor(
            &ctx,
            self.id.with("marker-editor"),
            &mut self.markers,
            &mut self.editing_marker,
            &names,
        ));
        for a in marker_actions {
            match a {
                MarkerAction::Jump(f) => actions.push(TransportAction::Seek(f)),
                MarkerAction::Edit(id) => self.editing_marker = Some(id),
                MarkerAction::Delete(id) => {
                    self.markers.remove(id);
                }
            }
        }
        if self.playback.is_some() {
            self.set_track(self.markers.track());
        }

        self.run(&ctx, actions);
        let video_active = self.update_video(&ctx);
        if video_active != self.video_active {
            self.video_active = video_active;
            if let Some(pb) = &mut self.playback {
                pb.resync_source();
            }
        }
        if let Some(pb) = &mut self.playback {
            self.marker_rt.poll(pb);
            let mut video = self.video.as_mut().filter(|_| video_active);
            tick(pb, &mut self.source, video.as_deref_mut());
            let events = pb.take_events();
            if self.marker_rt.handle(pb, &events, self.markers.all()) {
                // show the marker's frame, not the one past it
                tick(pb, &mut self.source, video);
                pb.take_events();
            }
            if pb.is_animating() {
                ctx.request_repaint();
            } else if let Some(wait) = self.marker_rt.resume_in(pb.clock().now()) {
                ctx.request_repaint_after(wait);
            }
        }

        let viewport = egui::CentralPanel::default().frame(egui::Frame::NONE);
        let clicks = viewport
            .show(ui, |ui| {
                let rect = ui.max_rect();
                self.view_rect = Some(rect);
                let view = overlay::geom::fit_box(rect, overlay::geom::VIEW_ASPECT);
                // In draw mode the pointer belongs to the overlay alone.
                let response = (!self.overlay.draw_mode())
                    .then(|| ui.interact(rect, self.id.with("viewport"), Sense::click()));
                ui.painter().rect_filled(rect, 0.0, LETTERBOX);
                match &self.video {
                    Some(v) if video_active => v.paint(&ui.painter_at(view), view),
                    _ => {
                        if !self.paint_3d(ui, view) {
                            self.source.paint(&ui.painter_at(view), view);
                        }
                    }
                }
                // Under the drawings: those are the coach's own.
                events::popup::paint(ui.painter(), view, &self.popups_now());
                self.paint_evidence(ui.painter(), view);
                let scene = scene(
                    self.playback.as_ref(),
                    &self.markers,
                    &self.marker_rt,
                    self.layer_source(),
                );
                self.overlay.show(ui, view, keys, &scene);
                if self.presenting()
                    && self.captions
                    && let Some(text) = present::caption(scene.frame, scene.playing, scene.markers)
                {
                    present::paint_caption(ui, view, text);
                }
                if let Some((text, left)) = self.note_now() {
                    present::paint_note(ui, view, &text);
                    ui.ctx().request_repaint_after(left);
                }
                let mut clicks = Vec::new();
                let Some(response) = response else {
                    return clicks;
                };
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
        self.pause_where_bound();
        self.play_3d_sounds();
    }

    /// The mistake going on at the shown frame, over the view (9.7).
    fn paint_evidence(&self, painter: &egui::Painter, view: egui::Rect) {
        let (true, Some(pb), Some(l)) = (self.analysis.notes, &self.playback, self.source.loaded()) else {
            return;
        };
        let judged = self.analysis.judged();
        if let Some(j) = analysis::evidence::active(&judged, self.analysis.selected, pb.frame()) {
            analysis::evidence::paint(painter, view, &j, &l.game, pb.frame());
        }
    }

    /// Whether the 3D view is what is seen and has sounds.
    fn has_3d_sound(&self) -> bool {
        let three = self.three.as_ref().filter(|_| self.view() == SourceKind::ThreeD);
        three.is_some_and(|t| t.error().is_none() && t.has_sound())
    }

    /// The game's sounds go with the 3D view.
    fn play_3d_sounds(&mut self) {
        let seen = self.has_3d_sound();
        let (Some(t), Some(pb)) = (&mut self.three, &self.playback) else {
            return;
        };
        let now = Shows {
            frame: pb.frame(),
            first: pb.first_frame(),
            last: pb.last_frame(),
            playing: pb.is_playing() && !pb.is_buffering(),
            speed: pb.speed(),
        };
        t.play_sounds(seen.then_some(now), self.sound);
    }

    /// Whether the 3D view is on and still reading the disc.
    pub fn is_3d_loading(&self) -> bool {
        self.view() == SourceKind::ThreeD && self.three.as_ref().is_some_and(ThreeDSource::is_loading)
    }

    /// Draw the 3D view into `view` when it's switched on and has a disc image; false when the 2D
    /// view should be drawn instead (no disc, the disc couldn't be read, the replay isn't loaded).
    fn paint_3d(&mut self, ui: &mut Ui, view: egui::Rect) -> bool {
        let iso = threed::iso_path(self.iso.as_deref());
        let on = self.view() == SourceKind::ThreeD;
        let (true, Some(iso), Some(l)) = (on, iso, self.source.loaded().cloned()) else {
            return false;
        };
        if self.three.as_ref().is_none_or(|t| t.iso() != iso) {
            let wake = ui.ctx().clone();
            self.three = Some(ThreeDSource::open(iso, &l.game, move || wake.request_repaint()));
        }
        let Some(t) = &mut self.three else { return false };
        if t.error().is_some() {
            return false;
        }
        t.set_show_items(self.source.options.show_items);
        t.set_show_hud(self.source.options.show_hud);
        t.paint(ui, view, &l.game, self.source.frame());
        if self.source.options.show_hud && t.error().is_none() && !t.is_loading() && !t.has_hud() {
            let hud = ui.painter_at(view);
            crate::viewer::sources::twod::paint::paint_hud(&hud, view, &l.game, self.source.frame());
        }
        true
    }

    /// Drawings bound to a marker until resume (3.4) need playback to stop there: once the
    /// marker paused on has a drawn layer bound to it, give it a pause action if it has none.
    fn pause_where_bound(&mut self) {
        let Some(pb) = &self.playback else { return };
        let Some(id) = self
            .marker_rt
            .bind_target(pb.frame(), pb.is_playing(), self.markers.all())
        else {
            return;
        };
        let drawn = self
            .overlay
            .layers()
            .iter()
            .any(|l| overlay::layers::bound_until_resume(l, id) && !l.shapes.is_empty());
        if drawn && let Some(m) = self.markers.get_mut(id) {
            marker_actions::ensure_pause(m);
        }
    }

    /// Whether the tab is in presentation mode (the app hides its bars then too).
    pub fn presenting(&self) -> bool {
        self.presenting.is_some()
    }

    /// Whether marker actions are on, as the user set it: presentation mode turns them on for a while.
    fn markers_armed(&self) -> bool {
        self.presenting.unwrap_or(self.marker_rt.armed())
    }

    /// Enter or leave presentation mode. Entering leaves draw mode and turns marker actions on;
    /// leaving puts them back as they were.
    pub fn set_presenting(&mut self, on: bool) {
        match (on, self.presenting) {
            (true, None) => {
                self.presenting = Some(self.marker_rt.armed());
                self.marker_rt.set_armed(true);
                self.overlay.set_draw_mode(false);
                self.editing_marker = None;
            }
            (false, Some(armed)) => {
                self.presenting = None;
                self.marker_rt.set_armed(armed);
            }
            _ => {}
        }
    }

    /// A key while presenting: `←` / `→` and `N` / `Shift+N` go to the previous / next marker
    /// as if playback had reached it; `←` before the first marker goes to the start. Returns
    /// whether `cmd` was one of them.
    fn present_command(&mut self, cmd: CommandId) -> bool {
        let step = match cmd {
            CommandId::SkipBack | CommandId::PreviousMarker => present::Step::Previous,
            CommandId::SkipForward | CommandId::NextMarker => present::Step::Next,
            _ => return false,
        };
        let Some(pb) = &mut self.playback else {
            return true;
        };
        match present::target(step, pb.frame(), self.markers.all()) {
            Some(m) => self.marker_rt.arrive(pb, m),
            None if step == present::Step::Previous => {
                pb.pause();
                pb.seek(pb.first_frame());
            }
            None => {}
        }
        true
    }

    /// Handle a marker key: `M` adds a marker at the current frame, `N` / `Shift+N` jump to the
    /// next / previous one. Returns whether `cmd` was one of them.
    fn marker_command(&mut self, cmd: CommandId, actions: &mut Vec<TransportAction>) -> bool {
        if cmd == CommandId::BindDrawings {
            let on = !self.marker_rt.bind_drawings();
            self.marker_rt.set_bind_drawings(on);
            self.say(if on {
                "Drawings now belong to the marker you are on: playback stops there and shows them"
            } else {
                "Drawings no longer belong to a marker: they show for 3 seconds"
            });
            return true;
        }
        let Some(frame) = self.playback.as_ref().map(PlaybackController::frame) else {
            return matches!(
                cmd,
                CommandId::AddMarker | CommandId::NextMarker | CommandId::PreviousMarker
            );
        };
        match cmd {
            CommandId::AddMarker => {
                let had = self.markers.all().len();
                self.markers.add(frame);
                self.set_track(self.markers.track());
                if had == 0 {
                    self.say(
                        "Marker added. Double-click it on the timeline to name it, or to make playback stop there",
                    );
                } else if self.markers.all().len() == had {
                    self.say("This frame already has a marker");
                }
            }
            CommandId::NextMarker | CommandId::PreviousMarker => {
                let next = cmd == CommandId::NextMarker;
                let to = if next {
                    self.markers.next_after(frame)
                } else {
                    self.markers.previous_before(frame)
                };
                match to {
                    Some(f) => actions.push(TransportAction::Seek(f)),
                    None if self.markers.is_empty() => self.say("No markers in this replay yet"),
                    None if next => self.say("No marker after this frame"),
                    None => self.say("No marker before this frame"),
                }
            }
            _ => return false,
        }
        true
    }

    /// `E` / `Shift+E`: watch the next / previous shown event from a little before. Returns
    /// whether `cmd` was one of them.
    fn event_command(&mut self, cmd: CommandId, actions: &mut Vec<TransportAction>) -> bool {
        if !matches!(cmd, CommandId::NextEvent | CommandId::PreviousEvent) {
            return false;
        }
        let Some(pb) = &self.playback else { return true };
        let (frame, first) = (pb.frame(), pb.first_frame());
        let lead_in = self.event_prefs.thresholds.event_lead_in_frames;
        let to = if cmd == CommandId::NextEvent {
            self.events.next_after(&self.event_prefs, frame, lead_in, first)
        } else {
            self.events
                .previous_before(&self.event_prefs, frame, lead_in, first)
        };
        let ready = self.events.events().is_some();
        match to {
            Some(f) => actions.push(TransportAction::Seek(f)),
            None if !ready => {}
            None if self.events.enabled(&self.event_prefs).is_empty() => {
                self.say("No events are ticked on the side panel's Events page")
            }
            None if cmd == CommandId::NextEvent => self.say("No event after this one"),
            None => self.say("No event before this one"),
        }
        true
    }

    /// `Delete`: remove the drawing layer shown (undo brings it back).
    fn delete_drawing(&mut self, keys: &Keymap) {
        let text = match self.overlay.delete_shown() {
            Some(name) => match keys.label(CommandId::Undo) {
                Some(k) => format!("Deleted \"{name}\" ({k} brings it back)"),
                None => format!("Deleted \"{name}\""),
            },
            None => "No drawing is shown here".to_string(),
        };
        self.say(text);
    }

    /// Something asked for in the side panel's Events section.
    fn event_action(&mut self, action: EventsAction, actions: &mut Vec<TransportAction>) {
        let pause = self.events.pause_markers;
        match action {
            EventsAction::SaveAsDefault { timeline, popups } => {
                self.default_events_request = Some((timeline, popups));
            }
            EventsAction::Watch(f) => actions.push(TransportAction::Seek(f)),
            EventsAction::CreateMarker(e) => {
                self.events.note = None;
                if let Some(id) = self.markers.insert(events::marker_for(&e, pause)) {
                    self.editing_marker = Some(id); // to rename it, or add a note
                }
            }
            EventsAction::CreateMarkers(list) => {
                let made = list
                    .iter()
                    .filter(|e| self.markers.insert(events::marker_for(e, pause)).is_some())
                    .count();
                self.events.note = Some(made_markers(made, list.len()));
            }
        }
        if self.playback.is_some() {
            self.set_track(self.markers.track());
        }
    }

    fn run(&mut self, ctx: &egui::Context, actions: Vec<TransportAction>) {
        for action in actions {
            if let Some(pb) = &mut self.playback
                && transport::apply(pb, action)
            {
                continue;
            }
            match action {
                TransportAction::SetView(v) => self.choose_view(v),
                TransportAction::ToggleSidePanel => self.side_panel = !self.side_panel,
                TransportAction::ToggleFullscreen => {
                    let on = !Self::is_fullscreen(ctx);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
                }
                TransportAction::LeaveFullscreen => Self::leave_fullscreen(ctx),
                TransportAction::TogglePresentation => {
                    let on = !self.presenting();
                    self.set_presenting(on);
                }
                TransportAction::ToggleDrawMode => {
                    let on = !self.overlay.draw_mode();
                    self.overlay.set_draw_mode(on);
                    if on {
                        self.pause(); // drawing is on a still picture
                    }
                }
                TransportAction::ToggleMute | TransportAction::SetVolume(_) => {
                    if let Some(sound) = self.sound.after(action) {
                        self.sound = sound;
                        self.sound_request = Some(sound);
                    }
                }
                _ => {}
            }
        }
    }
}

/// What making a marker for each of `asked` things did.
fn made_markers(made: usize, asked: usize) -> String {
    let mut note = match made {
        1 => "Made 1 marker".to_string(),
        n => format!("Made {n} markers"),
    };
    if made < asked {
        note += &format!(" ({} already had one on their frame)", asked - made);
    }
    note
}

/// Ids of the stock-loss rows (2.5) start with this (`stocks.p1`).
const STOCK_TRACK_PREFIX: &str = "stocks.p";

/// The rows the timeline shows. By player (I.1), each player's event row takes the place of
/// their stock row and comes first; the markers row follows, then events of no player.
fn shown_rows(tracks: &[Track], layout: events::EventLayout) -> std::borrow::Cow<'_, [Track]> {
    let is_player_row = |t: &Track| t.id.starts_with("events.p") && events::is_event_track(&t.id);
    if layout != events::EventLayout::ByPlayer || !tracks.iter().any(is_player_row) {
        return std::borrow::Cow::Borrowed(tracks);
    }
    let players = tracks.iter().filter(|t| is_player_row(t));
    let others = tracks
        .iter()
        .filter(|t| !t.id.starts_with(STOCK_TRACK_PREFIX) && !events::is_event_track(&t.id));
    let rest = tracks
        .iter()
        .filter(|t| events::is_event_track(&t.id) && !is_player_row(t));
    players.chain(others).chain(rest).cloned().collect()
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

/// Advance `pb` with the 2D source, kept in step with the video when it's shown.
fn tick(pb: &mut PlaybackController, twod: &mut TwoDSource, video: Option<&mut VideoSource>) {
    match video {
        Some(video) => pb.tick(&mut WithVideo { base: twod, video }),
        None => pb.tick(twod),
    }
}

/// The moment the overlay and the layer panel are drawn for.
fn scene<'a>(
    playback: Option<&PlaybackController>,
    markers: &'a Markers,
    rt: &'a MarkerRuntime,
    source: LayerSource,
) -> overlay::layers::Scene<'a> {
    let frame = playback.map_or(svr_core::consts::FIRST_FRAME, PlaybackController::frame);
    let playing = playback.is_some_and(PlaybackController::is_playing);
    overlay::layers::Scene {
        frame,
        playing,
        markers: markers.all(),
        source,
        forced: rt.forced(),
        bind_to: rt.bind_target(frame, playing, markers.all()),
    }
}

/// The tab's layers as (id, name), top first, for the marker list and editor.
fn layer_names(overlay: &Overlay) -> Vec<(uuid::Uuid, String)> {
    overlay
        .layers()
        .iter()
        .rev()
        .map(|l| (l.id, l.name.clone()))
        .collect()
}

/// Key under which a marker switch (`"armed"`, `"bind"`) stores its rect, so tests can click it.
pub fn switch_id(tab: Id, what: &str) -> Id {
    tab.with(("marker-switch", what))
}

/// The markers section's switches: whether actions run, and whether drawings bind to markers.
fn marker_switches(ui: &mut Ui, tab: Id, rt: &mut MarkerRuntime, bind_key: Option<&str>) {
    let mut armed = rt.armed();
    let r = ui.checkbox(&mut armed, "Run marker actions").on_hover_text(
        "Pause, show and hide layers, change speed when playback reaches a marker. Turn off while preparing.",
    );
    ui.ctx()
        .data_mut(|d| d.insert_temp(switch_id(tab, "armed"), r.rect));
    if r.changed() {
        rt.set_armed(armed);
    }
    let mut bind = rt.bind_drawings();
    let tip = "While paused on a marker, new drawings show when playback reaches it and hide when it resumes (the marker gets a pause)";
    let tip = match bind_key {
        Some(k) => format!("{tip} ({k})"),
        None => tip.to_string(),
    };
    let r = ui
        .checkbox(&mut bind, "Bind drawings to markers")
        .on_hover_text(tip);
    ui.ctx()
        .data_mut(|d| d.insert_temp(switch_id(tab, "bind"), r.rect));
    if r.changed() {
        rt.set_bind_drawings(bind);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::keybinds::{self, KeyContext};
    use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, ViewportCommand, pos2, vec2};
    use std::time::{Duration, Instant};
    use svr_core::consts::{SKIP_LARGE, SKIP_SMALL};
    use svr_core::settings::SidePage;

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
        /// The window's size.
        size: egui::Vec2,
    }

    impl Harness {
        fn new(path: PathBuf) -> Self {
            let ctx = egui::Context::default();
            let mut tab = ViewerTab::open(path, &ctx, None);
            tab.prefs = Some(views::ViewerPrefs {
                view: Some(SourceKind::TwoD),
                page: SidePage::Notes,
                tips_done: true,
            });
            let mut h = Self {
                ctx,
                tab,
                commands: Vec::new(),
                fullscreen: false,
                time: 0.0,
                size: vec2(1280.0, 800.0),
            };
            let start = Instant::now();
            // Loaded, and the events found (they add timeline rows), so the layout is final.
            while h.tab.playback.as_ref().is_none()
                || matches!(h.tab.events.detection, Detection::Idle | Detection::Waiting(_))
            {
                assert!(h.tab.error().is_none(), "{:?}", h.tab.error());
                assert!(start.elapsed() < Duration::from_secs(30), "loading timed out");
                std::thread::sleep(Duration::from_millis(5));
                h.frame(Vec::new());
            }
            // Lay out the loaded state, so widgets have rects. Several passes: the panels take the
            // new timeline rows' height over a frame or two (when detection came last, one pass
            // left the timeline where it was before the rows came, and clicks missed).
            for _ in 0..5 {
                h.frame(Vec::new());
            }
            h
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 1.0 / 60.0;
            let mut raw = RawInput {
                time: Some(self.time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                ..Default::default()
            };
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .fullscreen = Some(self.fullscreen);
            let keys = Keymap::defaults();
            let viewer = KeyContext {
                viewer: true,
                draw_mode: self.tab.draw_mode(),
            };
            // What the app does each frame: take the keys, give the tab its commands.
            let mut commands = keybinds::take_commands(&self.ctx, &keys, viewer, &mut raw);
            let mut out = self.ctx.run_ui(raw, |ui| {
                // Once, as the app does: egui may run a frame twice to settle its layout.
                let commands = std::mem::take(&mut commands);
                self.tab.show(ui, &keys, &commands);
            });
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

        /// Open a page of the side panel.
        fn page(&mut self, page: SidePage) {
            let id = side::page_id(self.tab.id, page);
            let r = self.ctx.data(|d| d.get_temp::<Rect>(id)).expect("page tab");
            self.click_at(r.center());
            assert_eq!(self.tab.prefs.unwrap().page, page);
        }

        fn note(&self) -> &str {
            self.tab.note.as_ref().map_or("", |n| &n.1)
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
    fn a_take_over_is_prepared_on_a_marker() {
        use svr_core::types::TakeOverRole::{Replay, You};
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let here = h.tab.take_over_here().unwrap();
        assert_eq!((here.frame, here.prepared), (-123, None));
        let ports: Vec<_> = here.players.iter().map(|p| (p.port, p.cpu)).collect();
        assert_eq!(ports, [(0, false), (1, false)]);
        assert!(here.players[0].name.starts_with("Roy"), "{:?}", here.players);

        h.click(TransportAction::SkipForward);
        let point = TakeOverPoint {
            roles: [Replay, You, Replay, Replay],
            lead_in: 30,
            reaction: Default::default(),
        };
        h.tab.prepare_take_over(point);
        assert_eq!(h.tab.take_over_here().unwrap().prepared, Some(point));
        assert_eq!(h.tab.markers.all()[0].label, "Take over P2");
        h.click(TransportAction::StepForward);
        assert_eq!(h.tab.take_over_here().unwrap().prepared, None);

        // A marker that is there keeps its name.
        let id = h.tab.markers.add(h.frame_no());
        let label = h.tab.markers.get(id).unwrap().label.clone();
        h.tab.prepare_take_over(point);
        assert_eq!(h.tab.markers.len(), 2);
        assert_eq!(h.tab.markers.get(id).unwrap().label, label);
        assert_eq!(h.tab.markers.get(id).unwrap().take_over, Some(point));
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
        h.frame(vec![key(egui::Key::Escape, Modifiers::NONE)]);
        assert!(!h.fullscreen, "Esc leaves fullscreen");
        h.frame(vec![key(egui::Key::F, Modifiers::NONE)]);
        assert!(h.fullscreen, "F toggles fullscreen");
        h.frame(vec![key(egui::Key::F, Modifiers::NONE)]);
        assert!(!h.fullscreen);
    }

    fn key(key: egui::Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    /// Every default viewer key that is built does what the plan's table says.
    #[test]
    fn v_switches_to_the_hq_video_only_when_there_is_a_render() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let v = || key(egui::Key::V, Modifiers::NONE);
        let button = |h: &Harness| {
            h.ctx
                .data(|d| d.get_temp::<Rect>(side::render_button_id(h.tab.id)))
        };
        h.page(SidePage::Replay);
        // No render: V only shows a note; "Render HQ" asks the app for one.
        h.frame(vec![v()]);
        assert_ne!(h.tab.view(), SourceKind::Video);
        let at = button(&h).expect("a Render HQ button");
        h.click_at(at.center());
        assert!(h.tab.take_render_request());
        assert!(!h.tab.take_render_request(), "once per press");
        // While it renders: its progress instead of the button.
        h.tab.hq_state = Some(RenderState::Dumping { frame: 0, last: 100 });
        h.ctx
            .data_mut(|d| d.remove::<Rect>(side::render_button_id(h.tab.id)));
        h.frame(Vec::new());
        assert!(button(&h).is_none());
        // Failed: the button again.
        h.tab.hq_state = Some(RenderState::Failed("no ISO".into()));
        h.frame(Vec::new());
        assert!(button(&h).is_some());

        // Rendered: V switches back and forth; frame, playback and markers stay.
        h.tab.hq_video = Some((
            PathBuf::from("/nowhere/x.mp4"),
            RenderInfo {
                start_frame: -123,
                frame_count: 2607,
                fps: 60,
                verified: true,
                padded_head: 14,
                padded_tail: 3,
            },
        ));
        h.tab.hq_state = None;
        h.frame(vec![key(egui::Key::M, Modifiers::NONE)]);
        h.frame(vec![key(egui::Key::Period, Modifiers::NONE)]);
        let frame = h.frame_no();
        // (past the 3D view, where the tests run with a disc)
        while h.tab.view() != SourceKind::Video {
            let before = h.tab.view();
            h.frame(vec![v()]);
            assert_ne!(h.tab.view(), before);
        }
        assert_eq!(h.frame_no(), frame);
        assert!(!h.playing());
        h.frame(vec![key(egui::Key::Space, Modifiers::NONE)]);
        h.frame(vec![v()]);
        assert_eq!(h.tab.view(), SourceKind::TwoD);
        assert!(h.playing(), "switching doesn't stop playback");
        assert_eq!(h.tab.markers.all().len(), 1);
        // (No GL here, so the video itself never shows: the scene stays 2D.)
        assert!(!h.tab.video_active);
    }

    fn view_button(h: &Harness, v: SourceKind) -> Rect {
        let id = transport::button_id(h.tab.id, TransportAction::SetView(v));
        h.ctx.data(|d| d.get_temp(id)).expect("view button")
    }

    #[test]
    fn a_view_that_cannot_be_shown_says_why() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        assert_eq!(h.tab.view(), SourceKind::TwoD);
        h.tab.take_prefs_request();
        let video = view_button(&h, SourceKind::Video);
        h.click_at(video.center());
        assert!(h.note().contains("Make HQ video"), "{}", h.note());
        assert_eq!(h.tab.view(), SourceKind::TwoD);
        assert_eq!(h.tab.take_prefs_request(), None, "nothing to remember");
        // Only without a disc (the tests also run with one).
        if threed::iso_path(None).is_none() {
            let three = view_button(&h, SourceKind::ThreeD);
            h.click_at(three.center());
            assert!(h.note().contains("Melee disc"), "{}", h.note());
            assert!(h.tab.take_disc_request(), "the app opens the window to choose it");
            assert_eq!(h.tab.view(), SourceKind::TwoD);
            h.tab.iso = Some("/nowhere/melee.iso".into());
            assert_eq!(h.tab.view(), SourceKind::ThreeD, "once there is one");
        }
        // The video being made is announced when it's done.
        h.tab.hq_state = Some(RenderState::Dumping { frame: 50, last: 100 });
        h.frame(Vec::new());
        h.tab.hq_state = None;
        h.tab.hq_video = Some((
            PathBuf::from("/nowhere/x.mp4"),
            RenderInfo {
                start_frame: -123,
                frame_count: 2607,
                fps: 60,
                verified: true,
                padded_head: 14,
                padded_tail: 3,
            },
        ));
        h.frame(Vec::new());
        assert!(h.note().contains("is ready"), "{}", h.note());
        let video = view_button(&h, SourceKind::Video);
        h.click_at(video.center());
        assert_eq!(h.tab.view(), SourceKind::Video);
        assert_eq!(
            h.tab.take_prefs_request().unwrap().view,
            Some(SourceKind::Video),
            "new tabs start with it"
        );
        assert_eq!(
            h.tab.state().view.source,
            SourceKind::Video,
            "and a session keeps it"
        );
    }

    #[test]
    fn a_tab_from_a_session_keeps_its_view() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        h.tab.set_view(SourceKind::ThreeD);
        let state = h.tab.state();
        assert_eq!(state.view.source, SourceKind::ThreeD);
        let mut again = ViewerTab::from_state(&state, &h.ctx);
        assert!(!again.is_unsaved());
        again.prefs = Some(Default::default());
        again.set_view(SourceKind::TwoD);
        assert!(again.is_unsaved());
    }

    #[test]
    fn tips_show_until_put_away() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let id = h.tab.id.with("tips-done");
        assert!(h.ctx.data(|d| d.get_temp::<Rect>(id)).is_none());
        h.tab.prefs = Some(Default::default());
        for _ in 0..3 {
            h.frame(Vec::new());
        }
        let r = h.ctx.data(|d| d.get_temp::<Rect>(id)).expect("Got it");
        h.click_at(r.center());
        assert!(h.tab.take_prefs_request().unwrap().tips_done);
    }

    #[test]
    fn keys_that_lead_nowhere_say_so() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        h.frame(vec![key(egui::Key::N, Modifiers::NONE)]);
        assert!(h.note().contains("No markers"), "{}", h.note());
        h.frame(vec![key(egui::Key::M, Modifiers::NONE)]);
        assert!(h.note().contains("Marker added"), "{}", h.note());
        h.frame(vec![key(egui::Key::M, Modifiers::NONE)]);
        assert!(h.note().contains("already"), "{}", h.note());
        h.frame(vec![key(egui::Key::N, Modifiers::NONE)]);
        assert!(h.note().contains("No marker after"), "{}", h.note());
        h.frame(vec![key(egui::Key::Delete, Modifiers::NONE)]);
        assert!(h.note().contains("No drawing"), "{}", h.note());
    }

    #[test]
    fn default_keys_drive_playback() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let none = Modifiers::NONE;
        h.frame(vec![key(egui::Key::Period, none)]);
        h.frame(vec![key(egui::Key::Period, none)]);
        assert_eq!(h.frame_no(), -121);
        h.frame(vec![key(egui::Key::Comma, none)]);
        assert_eq!(h.frame_no(), -122);
        h.frame(vec![key(egui::Key::ArrowRight, none)]);
        assert_eq!(h.frame_no(), -122 + SKIP_LARGE);
        h.frame(vec![key(egui::Key::ArrowLeft, Modifiers::SHIFT)]);
        assert_eq!(h.frame_no(), -122 + SKIP_LARGE - SKIP_SMALL);
        h.frame(vec![key(egui::Key::ArrowRight, Modifiers::SHIFT)]);
        h.frame(vec![key(egui::Key::ArrowRight, Modifiers::SHIFT)]);
        assert_eq!(h.frame_no(), -122 + SKIP_LARGE + SKIP_SMALL);
        h.frame(vec![key(egui::Key::ArrowLeft, none)]);
        assert_eq!(h.frame_no(), -122 + SKIP_SMALL);

        let speed = |h: &Harness| h.tab.playback.as_ref().unwrap().speed();
        h.frame(vec![key(egui::Key::OpenBracket, none)]);
        h.frame(vec![key(egui::Key::OpenBracket, none)]);
        assert_eq!(speed(&h), 0.5);
        h.frame(vec![key(egui::Key::CloseBracket, none)]);
        assert_eq!(speed(&h), 0.75);
        h.frame(vec![key(egui::Key::Backslash, none)]);
        assert_eq!(speed(&h), 1.0);

        h.frame(vec![key(egui::Key::Space, none)]);
        assert!(h.playing());
        // Holding Space doesn't toggle again and again.
        h.frame(vec![Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat: true,
            modifiers: none,
        }]);
        assert!(h.playing());
        h.frame(vec![key(egui::Key::Space, none)]);
        assert!(!h.playing());
        h.tab.run(&h.ctx.clone(), vec![TransportAction::SetSpeed(0.5)]);
        assert_eq!(speed(&h), 0.5);
        h.frame(vec![key(egui::Key::Space, none)]);
        h.tab.pause();
        assert!(!h.playing());
    }

    /// Space toggles once while a button has keyboard focus (after Tab): the key goes to the
    /// command, not also to the focused button. The arrow keys don't move focus either.
    #[test]
    fn keys_are_not_also_given_to_the_focused_button() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let play = transport::button_id(h.tab.id, TransportAction::TogglePlay);
        h.ctx.memory_mut(|m| m.request_focus(play));
        h.frame(Vec::new());
        assert!(h.ctx.memory(|m| m.has_focus(play)));
        h.frame(vec![key(egui::Key::Space, Modifiers::NONE)]);
        assert!(h.playing());
        h.frame(vec![key(egui::Key::ArrowRight, Modifiers::NONE)]);
        assert!(
            h.ctx.memory(|m| m.has_focus(play)),
            "→ skipped instead of moving focus"
        );
        h.frame(vec![key(egui::Key::Enter, Modifiers::NONE)]);
        assert!(
            !h.playing(),
            "Enter isn't a shortcut, so the focused button still gets it"
        );
    }

    #[test]
    fn by_player_rows_replace_the_stock_rows_and_come_first() {
        let t = |id: &str| Track::new(id, id);
        let tracks = vec![
            t("stocks.p1"),
            t("stocks.p2"),
            t(markers::TRACK_ID),
            t("events.p1"),
            t("events.p2"),
            t("events"),
        ];
        let ids = |l| {
            shown_rows(&tracks, l)
                .iter()
                .map(|t| t.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(events::EventLayout::ByPlayer),
            ["events.p1", "events.p2", markers::TRACK_ID, "events"]
        );
        // Other layouts (and by player before the events arrive) show the rows as they are.
        assert_eq!(ids(events::EventLayout::ByType).len(), 6);
        let no_events = &tracks[..3];
        assert_eq!(shown_rows(no_events, events::EventLayout::ByPlayer).len(), 3);
    }

    #[test]
    fn a_narrow_window_keeps_the_whole_timeline_and_the_buttons_apart() {
        use TransportAction::*;
        let mut h = Harness::new(fixture("ko-fd-puff-falcon-v3.20.slp"));
        for width in [1280.0, 800.0, 700.0] {
            h.size = vec2(width, 500.0);
            for _ in 0..10 {
                h.frame(Vec::new());
            }
            // The view ends where the side panel starts.
            let side = h.ctx.read_response(h.tab.id.with("viewport")).expect("view").rect;
            let scrub = h
                .ctx
                .read_response(h.tab.id.with("timeline").with("scrub"))
                .expect("timeline")
                .rect;
            assert!(
                scrub.right() <= side.right(),
                "{width}: timeline {scrub:?} under the side panel {side:?}"
            );
            let buttons: Vec<_> = [
                SkipBack,
                StepBack,
                TogglePlay,
                StepForward,
                SkipForward,
                ToggleSidePanel,
                TogglePresentation,
                ToggleDrawMode,
                ToggleFullscreen,
            ]
            .map(|a| {
                let r = h
                    .ctx
                    .read_response(transport::button_id(h.tab.id, a))
                    .expect("button");
                (a, r.rect)
            })
            .to_vec();
            for (i, (a, ra)) in buttons.iter().enumerate() {
                assert!(ra.right() <= side.right(), "{width}: {a:?} under the side panel");
                for (b, rb) in &buttons[i + 1..] {
                    assert!(!ra.intersects(*rb), "{width}: {a:?} {ra:?} overlaps {b:?} {rb:?}");
                }
            }
        }
    }

    #[test]
    fn timeline_shows_stock_losses_and_seeks() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let ids: Vec<_> = h.tab.tracks.iter().map(|t| t.id.as_str()).take(3).collect();
        assert_eq!(ids, ["stocks.p1", "stocks.p2", markers::TRACK_ID]);
        let pb = h.tab.playback.as_ref().unwrap();
        let (first, last) = (pb.first_frame(), pb.last_frame());
        let scrub = h
            .ctx
            .read_response(h.tab.id.with("timeline").with("scrub"))
            .expect("timeline")
            .rect;
        // Click the middle of the ruler.
        h.click_at(pos2(scrub.center().x, scrub.top() + timeline::RULER_H / 2.0));
        let middle = (first + last) / 2;
        assert!((h.frame_no() - middle).abs() <= 5, "{} vs {middle}", h.frame_no());
        // Click Puff's second stock loss (second track row).
        let tick = h.tab.tracks[1].items[1].start;
        let x = scrub.left() + (tick - first) as f32 / (last - first) as f32 * scrub.width();
        let y = scrub.top() + timeline::RULER_H + 1.5 * timeline::ROW_H;
        h.click_at(pos2(x, y));
        assert_eq!(h.frame_no(), tick);
    }

    #[test]
    fn events_show_as_tracks_that_follow_the_switches_and_seek_before_the_event() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let ids = |h: &Harness| -> Vec<String> {
            h.tab
                .tracks
                .iter()
                .map(|t| t.id.clone())
                .filter(|id| events::is_event_track(id))
                .collect()
        };
        // The registry's defaults, one row each, after the stock and marker rows.
        assert_eq!(
            ids(&h),
            [
                "events.stock-taken",
                "events.long-punish",
                "events.edgeguard",
                "events.tech-chase",
                "events.shield-break",
                "events.self-destruct"
            ]
        );
        let row = h
            .tab
            .tracks
            .iter()
            .position(|t| t.id == "events.stock-taken")
            .unwrap();
        let stocks = &h.tab.tracks[row];
        let starts: Vec<_> = stocks.items.iter().map(|i| i.start).collect();
        assert_eq!(
            starts,
            [134, 833, 1495, 2352],
            "Roy's four up-B kills (5.1 fixture frames)"
        );
        assert_eq!(stocks.items[1].seek, Some(833 - 60), "a second of lead-in");

        // Clicking the second kill watches it from a second before.
        let pb = h.tab.playback.as_ref().unwrap();
        let (first, last) = (pb.first_frame(), pb.last_frame());
        let scrub = h
            .ctx
            .read_response(h.tab.id.with("timeline").with("scrub"))
            .expect("timeline")
            .rect;
        let x = scrub.left() + (833 - first) as f32 / (last - first) as f32 * scrub.width();
        let y = scrub.top() + timeline::RULER_H + (row as f32 + 0.5) * timeline::ROW_H;
        h.click_at(pos2(x, y));
        assert_eq!(h.frame_no(), 833 - 60);

        // Switching types and the layout changes the rows at once; the choice is the tab's.
        h.tab.events.set_enabled(&h.tab.event_prefs, "edgeguard", false);
        h.tab.events.set_enabled(&h.tab.event_prefs, "trade", true);
        h.frame(Vec::new());
        assert!(!ids(&h).contains(&"events.edgeguard".to_string()));
        assert!(ids(&h).contains(&"events.trade".to_string()));
        h.tab.events.layout = events::EventLayout::Combined;
        h.frame(Vec::new());
        assert_eq!(ids(&h), ["events"]);
        let state = h.tab.state();
        assert!(state.view.enabled_event_types.contains(&"trade".to_string()));
        assert_eq!(state.view.display.get("combined_events"), Some(&true.into()));

        // Switching everything off is saved as such (not as "the defaults").
        h.tab.events.set_all(Vec::new());
        h.frame(Vec::new());
        assert!(ids(&h).is_empty());
        let state = h.tab.state();
        assert!(state.view.enabled_event_types.is_empty());
        let reopened = ViewerTab::from_state(&state, &h.ctx);
        assert_eq!(reopened.events.chosen(), Some(&[][..]));
        assert!(!reopened.is_unsaved());

        // "Save as default" hands the choice to the app once.
        h.tab.events.set_all(vec!["punish".into()]);
        h.tab.default_events_request = Some((h.tab.events.enabled(&h.tab.event_prefs), Vec::new()));
        assert_eq!(
            h.tab.take_default_events_request(),
            Some((vec!["punish".to_string()], Vec::new()))
        );
        assert_eq!(h.tab.take_default_events_request(), None);
    }

    /// 9.7: a coach goes through the mistakes in the side panel and corrects the verdicts, and that
    /// survives saving and opening again.
    #[test]
    fn a_coach_goes_through_the_mistakes_and_their_word_is_saved() {
        let mut h = Harness::new(fixture("ko-fd-puff-falcon-v3.20.slp"));
        h.size = vec2(1400.0, 4000.0); // the whole side panel is on screen
        let start = Instant::now();
        while h.tab.analysis.analysis().is_none() {
            assert!(start.elapsed() < Duration::from_secs(60), "no analysis");
            std::thread::sleep(Duration::from_millis(5));
            h.frame(Vec::new());
        }
        for _ in 0..3 {
            h.frame(Vec::new());
        }
        h.page(SidePage::Mistakes);
        let section = h.tab.id.with("mistakes");
        let click = |h: &mut Harness, name: &str| {
            let id = analysis::ui::button_id(section, name);
            let rect: Rect = h
                .ctx
                .data(|d| d.get_temp(id))
                .unwrap_or_else(|| panic!("no {name}"));
            h.click_at(rect.center());
        };
        let mistakes: Vec<(analysis::model::Key, Frame)> = {
            let listed = h.tab.analysis.listed();
            listed.iter().map(|j| (j.key(), j.at())).collect()
        };
        assert!(mistakes.len() >= 3, "{mistakes:?}");
        let marks = |h: &Harness| -> usize {
            let rows = h.tab.tracks.iter().filter(|t| analysis::is_track(&t.id));
            rows.map(|t| t.items.len()).sum()
        };
        assert_eq!(marks(&h), mistakes.len(), "each is on the timeline");

        // A click pauses where the mistake began, not at the hit.
        click(&mut h, "row1");
        assert_eq!(h.tab.analysis.selected, Some(mistakes[1].0));
        assert_eq!(h.frame_no(), mistakes[1].1);
        assert!(!h.playing());
        assert!(!h.tab.is_unsaved());
        click(&mut h, "Confirm");
        assert!(h.tab.is_unsaved(), "worth saving");
        click(&mut h, "Next");
        assert_eq!(h.frame_no(), mistakes[2].1);
        click(&mut h, "Dismiss");
        assert_eq!(marks(&h), mistakes.len() - 1);
        h.tab
            .analysis
            .change(mistakes[0].0, "execution", Some("wrong-input"));
        h.frame(Vec::new());

        // A marker for each that is listed (the dismissed one is only there while it's open).
        click(&mut h, "Previous");
        click(&mut h, "bulk");
        let markers = h.tab.markers.all();
        assert_eq!(markers.len(), mistakes.len() - 1);
        assert!(markers.iter().any(|m| m.label.contains("Wrong input")));

        // Saved, and opened again.
        let state = h.tab.state();
        let json = serde_json::to_string(&state).unwrap();
        let state = serde_json::from_str(&json).unwrap();
        let before: Vec<_> = {
            let judged = h.tab.analysis.judged();
            let of = |j: &analysis::model::Judged| (j.key(), j.name().to_string(), j.review);
            judged.iter().map(of).collect()
        };
        h.tab = ViewerTab::from_state(&state, &h.ctx);
        assert!(!h.tab.is_unsaved());
        let start = Instant::now();
        while h.tab.analysis.analysis().is_none() {
            assert!(start.elapsed() < Duration::from_secs(60), "no analysis");
            std::thread::sleep(Duration::from_millis(5));
            h.frame(Vec::new());
        }
        let judged = h.tab.analysis.judged();
        let after: Vec<_> = judged
            .iter()
            .map(|j| (j.key(), j.name().to_string(), j.review))
            .collect();
        assert_eq!(after, before);
        assert_eq!(after.iter().filter(|j| j.2.is_some()).count(), 3);
    }

    /// Events of the pop-up types show in the view as they happen, and the choice is saved.
    #[test]
    fn shift_m_mutes_the_hq_video_and_asks_to_save_it() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        assert_eq!(h.tab.take_sound_request(), None);
        h.frame(vec![key(egui::Key::M, Modifiers::SHIFT)]);
        let muted = Sound {
            volume: 100,
            muted: true,
        };
        assert_eq!(h.tab.sound, muted);
        assert_eq!(h.tab.take_sound_request(), Some(muted));
        assert_eq!(h.tab.take_sound_request(), None, "asked once per change");
        assert!(h.tab.markers.all().is_empty(), "Shift+M isn't M (add a marker)");
        // Without the HQ video the bar has no sound controls.
        let mute = transport::button_id(h.tab.id, TransportAction::ToggleMute);
        assert!(h.ctx.read_response(mute).is_none());
    }

    #[test]
    fn events_pop_up_in_the_view_and_the_choice_is_saved() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        h.tab.events.set_popups(vec!["stock-taken".into()]);
        let seek = |h: &mut Harness, f| {
            h.tab.run(&h.ctx.clone(), vec![TransportAction::Seek(f)]);
            h.frame(Vec::new());
        };
        seek(&mut h, 833 - 1);
        assert!(h.tab.popups_now().is_empty(), "not before the kill");
        seek(&mut h, 833);
        let now = h.tab.popups_now();
        assert_eq!(now.len(), 1);
        assert_eq!(now[0].text, "Roy takes a stock from Puff (Up B, 5%)");
        seek(&mut h, 833 + events::popup::SHOW_FRAMES);
        assert!(h.tab.popups_now().is_empty(), "gone after its time");

        // Saved with the tab; a tab following the defaults saves no list.
        let state = h.tab.state();
        assert_eq!(
            state.view.display.get(crate::session::state::POPUP_KEY),
            Some(&serde_json::json!(["stock-taken"]))
        );
        let reopened = ViewerTab::from_state(&state, &h.ctx);
        assert_eq!(
            reopened.events.popup_types(&reopened.event_prefs),
            ["stock-taken"]
        );
        assert!(!reopened.is_unsaved());
        let mut other = ViewerTab::from_state(&state, &h.ctx);
        other.events.set_popup(&other.event_prefs, "edgeguard", true);
        assert!(other.is_unsaved(), "a changed choice is a change to save");

        let fresh = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let state = fresh.tab.state();
        assert_eq!(state.view.display.get(crate::session::state::POPUP_KEY), None);
        assert_eq!(
            fresh.tab.events.popup_types(&fresh.tab.event_prefs),
            events::in_registry_order(&events::DEFAULT_POPUPS.map(String::from))
        );
    }

    /// `E` / `Shift+E` go between the shown events, a second before each.
    #[test]
    fn e_keys_go_from_event_to_event() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        h.tab.events.set_all(vec!["stock-taken".into()]);
        h.tab.events.set_popups(Vec::new());
        let none = Modifiers::NONE;
        h.frame(vec![key(egui::Key::E, none)]);
        assert_eq!(h.frame_no(), 134 - 60);
        h.frame(vec![key(egui::Key::E, none)]);
        assert_eq!(h.frame_no(), 833 - 60);
        h.frame(vec![key(egui::Key::E, Modifiers::SHIFT)]);
        assert_eq!(h.frame_no(), 134 - 60);
        h.frame(vec![key(egui::Key::E, Modifiers::SHIFT)]);
        assert_eq!(h.frame_no(), 134 - 60, "nothing before the first");
        h.tab.events.set_all(Vec::new());
        h.frame(vec![key(egui::Key::E, none)]);
        assert_eq!(h.frame_no(), 134 - 60, "no types shown: E does nothing");
        // A type that only pops up is shown too: E goes to it.
        h.tab.events.set_popups(vec!["stock-taken".into()]);
        h.frame(vec![key(egui::Key::E, none)]);
        assert_eq!(h.frame_no(), 833 - 60);
    }

    /// The Events section's list makes markers: one (opened in the editor), or all at once.
    #[test]
    fn markers_from_events() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        h.tab.events.set_all(vec!["stock-taken".into()]);
        h.tab.events.set_popups(Vec::new());
        let kills: Vec<svr_core::types::GameEvent> = h
            .tab
            .events
            .shown(&h.tab.event_prefs)
            .into_iter()
            .cloned()
            .collect();
        assert_eq!(kills.len(), 4);
        let mut actions = Vec::new();
        h.tab
            .event_action(EventsAction::CreateMarker(kills[1].clone()), &mut actions);
        let m = h.tab.markers.all()[0].clone();
        assert_eq!(
            (m.frame, m.label.as_str()),
            (833, "Roy takes a stock from Puff (Up B, 5%)")
        );
        assert!(m.actions.is_empty());
        assert_eq!(h.tab.editing_marker, Some(m.id), "opened to rename it");
        h.tab.editing_marker = None;

        h.tab.events.pause_markers = true;
        h.tab
            .event_action(EventsAction::CreateMarkers(kills.clone()), &mut actions);
        assert_eq!(h.tab.markers.all().len(), 4);
        assert_eq!(
            h.tab.events.note.as_deref(),
            Some("Made 3 markers (1 already had one on their frame)")
        );
        assert!(
            h.tab.markers.all()[1..].iter().all(|m| !m.actions.is_empty()),
            "they pause"
        );
        assert!(
            h.tab
                .tracks
                .iter()
                .any(|t| t.id == markers::TRACK_ID && t.items.len() == 4)
        );
        assert!(actions.is_empty());

        h.tab.event_action(EventsAction::Watch(773), &mut actions);
        assert_eq!(actions, [TransportAction::Seek(773)]);
        assert!(h.tab.is_unsaved());
    }

    #[test]
    fn new_thresholds_detect_again() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        assert!(matches!(h.tab.events.detection, Detection::Ready(..)));
        h.tab.event_prefs.thresholds.long_punish_min_hits = 9;
        h.frame(Vec::new());
        let start = Instant::now();
        while !matches!(&h.tab.events.detection, Detection::Ready(t, _) if t.long_punish_min_hits == 9) {
            assert!(start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(5));
            h.frame(Vec::new());
        }
    }

    /// Keys still work after the pointer showed a tooltip (on the timeline) and moved on.
    #[test]
    fn keys_work_after_a_tooltip() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let scrub = h
            .ctx
            .read_response(h.tab.id.with("timeline").with("scrub"))
            .expect("timeline")
            .rect;
        h.frame(vec![Event::PointerMoved(scrub.center())]);
        for _ in 0..60 {
            h.frame(Vec::new());
        }
        h.frame(vec![Event::PointerMoved(Pos2::new(400.0, 300.0))]);
        for _ in 0..5 {
            h.frame(Vec::new());
        }
        h.frame(vec![key(egui::Key::Space, Modifiers::NONE)]);
        assert!(h.playing());
    }

    /// Draw mode: D (or the Draw button) pauses and gives the pointer to the overlay; clicks
    /// draw instead of playing; Esc leaves draw mode before fullscreen.
    #[test]
    fn draw_mode_pauses_and_takes_the_pointer() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let none = Modifiers::NONE;
        h.frame(vec![key(egui::Key::Num4, none)]);
        h.frame(vec![key(egui::Key::Space, none)]);
        assert!(h.playing());
        h.frame(vec![key(egui::Key::D, none)]);
        assert!(h.tab.draw_mode());
        assert!(!h.playing(), "entering draw mode pauses");
        h.frame(vec![key(egui::Key::Num4, none)]);
        assert_eq!(
            h.tab.overlay.tool(),
            crate::viewer::overlay::tools::Tool::Rectangle,
            "tool keys work in draw mode only (the first 4 did nothing)"
        );

        // A drag on the view draws a rectangle and doesn't toggle playback.
        let (a, b) = (Pos2::new(300.0, 200.0), Pos2::new(500.0, 350.0));
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.frame(vec![Event::PointerMoved(a)]);
        h.frame(vec![button(a, true)]);
        h.frame(vec![Event::PointerMoved(b)]);
        h.frame(vec![button(b, false)]);
        assert!(!h.playing());
        assert_eq!(h.tab.overlay.shapes().len(), 1);
        h.click_at(Pos2::new(400.0, 300.0));
        assert!(!h.playing(), "clicks don't play in draw mode");

        h.frame(vec![key(egui::Key::F, none)]);
        assert!(h.fullscreen);
        h.frame(vec![key(egui::Key::Escape, none)]);
        assert!(!h.tab.draw_mode(), "the first Esc leaves draw mode");
        assert!(h.fullscreen);
        h.frame(vec![key(egui::Key::Escape, none)]);
        assert!(!h.fullscreen, "the second leaves fullscreen");
        for _ in 0..40 {
            h.frame(Vec::new()); // the side panel slides back in
        }

        // The Draw button, both ways; the drawing stays and the view plays on click again.
        h.click(TransportAction::ToggleDrawMode);
        assert!(h.tab.draw_mode());
        h.click(TransportAction::ToggleDrawMode);
        assert!(!h.tab.draw_mode());
        h.click_at(Pos2::new(400.0, 300.0));
        assert!(h.playing());
        assert_eq!(h.tab.overlay.shapes().len(), 1);

        // Ctrl+Z works outside draw mode; a duplicated tab keeps the drawings.
        let copy = h.tab.duplicate(&h.ctx);
        assert_eq!(copy.overlay.shapes(), h.tab.overlay.shapes());
        h.frame(vec![key(egui::Key::Z, Modifiers::COMMAND)]);
        assert!(h.tab.overlay.shapes().is_empty());
        assert_eq!(copy.overlay.shapes().len(), 1, "the copy has its own drawings");
    }

    /// Seek like a key would, then let the tab draw it.
    fn seek(h: &mut Harness, f: Frame) {
        h.tab.run(&h.ctx.clone(), vec![TransportAction::Seek(f)]);
        h.frame(Vec::new());
        assert_eq!(h.frame_no(), f);
    }

    fn marker_frames(h: &Harness) -> Vec<Frame> {
        let m = &h.tab.markers;
        m.sorted().into_iter().map(|i| m.all()[i].frame).collect()
    }

    fn scrub_rect(h: &Harness) -> Rect {
        h.ctx
            .read_response(h.tab.id.with("timeline").with("scrub"))
            .expect("timeline")
            .rect
    }

    /// Where frame `f` of the markers' row is on screen (the timeline is zoomed out).
    fn marker_pos(h: &Harness, f: Frame) -> Pos2 {
        let pb = h.tab.playback.as_ref().unwrap();
        let (first, last) = (pb.first_frame(), pb.last_frame());
        let scrub = scrub_rect(h);
        let row = h
            .tab
            .tracks
            .iter()
            .position(|t| t.id == markers::TRACK_ID)
            .unwrap();
        pos2(
            scrub.left() + (f - first) as f32 / (last - first) as f32 * scrub.width(),
            scrub.top() + timeline::RULER_H + (row as f32 + 0.5) * timeline::ROW_H,
        )
    }

    #[test]
    fn m_adds_markers_and_n_jumps_between_them() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let m = |h: &mut Harness, mods| h.frame(vec![key(egui::Key::M, mods)]);
        for f in [400, 100, -50] {
            seek(&mut h, f);
            m(&mut h, Modifiers::NONE);
        }
        m(&mut h, Modifiers::NONE); // again on -50: no second marker there
        assert_eq!(marker_frames(&h), [-50, 100, 400]);
        let track = h.tab.tracks.iter().find(|t| t.id == markers::TRACK_ID).unwrap();
        assert_eq!(track.items.len(), 3);

        seek(&mut h, 0);
        let n = |h: &mut Harness, mods| {
            h.frame(vec![key(egui::Key::N, mods)]);
            h.frame_no()
        };
        assert_eq!(n(&mut h, Modifiers::NONE), 100);
        assert_eq!(n(&mut h, Modifiers::NONE), 400);
        assert_eq!(n(&mut h, Modifiers::NONE), 400, "no marker after the last");
        assert_eq!(n(&mut h, Modifiers::SHIFT), 100);
        assert_eq!(n(&mut h, Modifiers::SHIFT), -50);
        assert_eq!(n(&mut h, Modifiers::SHIFT), -50, "no marker before the first");
    }

    #[test]
    fn markers_on_the_timeline_jump_move_and_open_the_editor() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        seek(&mut h, 1000);
        h.frame(vec![key(egui::Key::M, Modifiers::NONE)]);
        h.frame(Vec::new());
        seek(&mut h, 0);

        // Click: jump to it.
        h.click_at(marker_pos(&h, 1000));
        assert_eq!(h.frame_no(), 1000);

        // Drag it to frame ~2000: it moves there and the view follows it.
        let from = marker_pos(&h, 1000);
        let to = marker_pos(&h, 2000);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.frame(vec![Event::PointerMoved(from)]);
        h.frame(vec![button(from, true)]);
        for k in 1..=10 {
            let x = from.x + (to.x - from.x) * k as f32 / 10.0;
            h.frame(vec![Event::PointerMoved(pos2(x, from.y))]);
        }
        h.frame(vec![button(to, false)]);
        h.time += 1.0;
        h.frame(vec![Event::PointerGone]);
        let moved = marker_frames(&h)[0];
        assert!((moved - 2000).abs() <= 3, "moved to {moved}");
        assert_eq!(h.frame_no(), moved, "the view shows the marker's new frame");
        assert_eq!(h.tab.markers.all().len(), 1, "moved, not copied");

        // Double-click: the editor opens; a label typed there shows on the timeline.
        let at = marker_pos(&h, moved);
        h.frame(vec![Event::PointerMoved(at)]);
        h.frame(vec![button(at, true), button(at, false)]);
        h.frame(vec![button(at, true), button(at, false)]);
        let id = h.tab.markers.all()[0].id;
        assert_eq!(h.tab.editing_marker, Some(id));
        h.tab.markers.get_mut(id).unwrap().label = "Missed tech chase".into();
        h.frame(Vec::new());
        let track = h.tab.tracks.iter().find(|t| t.id == markers::TRACK_ID).unwrap();
        assert_eq!(track.items[0].label.as_deref(), Some("Missed tech chase"));
    }

    #[test]
    fn side_panel_lists_jumps_and_deletes() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        for f in [600, 300] {
            seek(&mut h, f);
            h.frame(vec![key(egui::Key::M, Modifiers::NONE)]);
        }
        h.frame(Vec::new());
        let list = h.tab.id.with("markers");
        let rect = |h: &Harness, f: Frame, what: &str| {
            let m = h.tab.markers.all().iter().find(|m| m.frame == f).unwrap();
            let key = markers::ui::row_id(list, m.id, what);
            h.ctx.data(|d| d.get_temp::<Rect>(key)).expect("row button")
        };
        // Sorted by frame: 300 above 600.
        assert!(rect(&h, 300, "jump").top() < rect(&h, 600, "jump").top());
        seek(&mut h, 0);
        let r = rect(&h, 600, "jump");
        h.click_at(r.center());
        assert_eq!(h.frame_no(), 600);
        let r = rect(&h, 300, "edit");
        h.click_at(r.center());
        assert!(h.tab.editing_marker.is_some());
        h.frame(vec![key(egui::Key::Escape, Modifiers::NONE)]);
        assert_eq!(h.tab.editing_marker, None, "Esc closes the editor");
        let r = rect(&h, 300, "edit");
        h.click_at(r.center());
        let r = rect(&h, 300, "delete");
        h.click_at(r.center());
        assert_eq!(marker_frames(&h), [600]);
        assert_eq!(h.tab.editing_marker, None, "the deleted marker's editor closed");
    }

    /// 3.2 through the real tab: drawing makes a layer, listed in the side panel, whose eye
    /// hides it; it only shows near the frame it was drawn on.
    #[test]
    fn layers_panel_lists_and_hides_drawn_layers() {
        use crate::viewer::overlay::layers;
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        seek(&mut h, 600);
        h.frame(vec![key(egui::Key::D, Modifiers::NONE)]);
        let (a, b) = (Pos2::new(300.0, 200.0), Pos2::new(400.0, 300.0));
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.frame(vec![Event::PointerMoved(a)]);
        h.frame(vec![button(a, true)]);
        h.frame(vec![Event::PointerMoved(b)]);
        h.frame(vec![button(b, false)]);
        h.frame(vec![key(egui::Key::D, Modifiers::NONE)]);
        let layer = h.tab.overlay.layers()[0].clone();
        assert_eq!(layer.name, "Drawing @ 0:10.39");
        let panel = h.tab.overlay.panel_id();
        let rect = |h: &Harness, what: &str| {
            let key = layers::ui::row_id(panel, layer.id, what);
            h.ctx.data(|d| d.get_temp::<Rect>(key)).expect("layer row")
        };
        let shown = |h: &Harness| {
            let s = layers::Scene::still(h.frame_no());
            layers::shown(&h.tab.overlay.layers()[0], &s)
        };
        assert!(shown(&h));
        h.click_at(rect(&h, "eye").center());
        assert!(h.tab.overlay.layers()[0].hidden, "the eye hides it");
        assert!(!shown(&h));
        h.click_at(rect(&h, "eye").center());
        assert!(shown(&h));
        seek(&mut h, 600 + layers::AUTO_LAYER_FRAMES + 1);
        assert!(!shown(&h), "3 s later it's gone");
        // Not shown, so the Delete key leaves it alone.
        h.frame(vec![key(egui::Key::Delete, Modifiers::NONE)]);
        assert_eq!(h.tab.overlay.layers().len(), 1);
        h.click_at(rect(&h, "delete").center());
        assert!(h.tab.overlay.layers().is_empty());
        h.frame(vec![key(egui::Key::Z, Modifiers::CTRL | Modifiers::COMMAND)]);
        seek(&mut h, 600);
        h.frame(Vec::new());
        h.frame(vec![key(egui::Key::Delete, Modifiers::NONE)]);
        assert!(h.tab.overlay.layers().is_empty(), "{}", h.note());
        assert!(h.note().contains("Drawing @ 0:10.39"), "{}", h.note());
        h.frame(vec![key(egui::Key::Z, Modifiers::CTRL | Modifiers::COMMAND)]);
        assert_eq!(h.tab.overlay.layers().len(), 1, "undo brings it back");
    }

    #[test]
    fn duplicate_copies_markers() {
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        seek(&mut h, 200);
        h.frame(vec![key(egui::Key::M, Modifiers::NONE)]);
        let copy = h.tab.duplicate(&h.ctx);
        assert_eq!(copy.markers, h.tab.markers);
    }

    #[test]
    fn unreadable_replay_shows_the_error_without_controls() {
        let ctx = egui::Context::default();
        let mut tab = ViewerTab::open(fixture("does-not-exist.slp"), &ctx, None);
        let start = Instant::now();
        while tab.error().is_none() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
            let mut out = ctx.run_ui(RawInput::default(), |ui| tab.show(ui, &Keymap::defaults(), &[]));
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
            let mut out = ctx.run_ui(RawInput::default(), |ui| tab.show(ui, &Keymap::defaults(), &[]));
            out.textures_delta.clear();
        }
    }

    /// Plays (with the real clock) until playback stops or passes `past`; at most 5 s.
    fn play_until(h: &mut Harness, past: Frame) {
        h.frame(vec![key(egui::Key::Space, Modifiers::NONE)]);
        assert!(h.playing());
        let start = Instant::now();
        while h.playing() && h.frame_no() <= past {
            assert!(start.elapsed() < Duration::from_secs(5), "playback stalled");
            std::thread::sleep(Duration::from_millis(5));
            h.frame(Vec::new());
        }
    }

    /// 3.4 through the real tab: the editor's "Pause" button makes playback stop exactly on
    /// the marker; with "Run marker actions" off it plays through.
    #[test]
    fn a_pause_action_stops_playback_on_the_marker() {
        use svr_core::types::MarkerAction as Action;
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        seek(&mut h, 300);
        h.frame(vec![key(egui::Key::M, Modifiers::NONE)]);
        let id = h.tab.markers.all()[0].id;
        h.tab.editing_marker = Some(id);
        h.frame(Vec::new());
        let editor = h.tab.id.with("marker-editor").with("editor-actions");
        let rect = |h: &Harness, what: &str| {
            let key = marker_actions::ui::control_id(editor, what);
            h.ctx.data(|d| d.get_temp::<Rect>(key)).expect("editor control")
        };
        h.click_at(rect(&h, "add-pause").center());
        assert_eq!(
            h.tab.markers.all()[0].actions,
            [Action::Pause {
                auto_resume_after_ms: None
            }]
        );
        h.click_at(rect(&h, "add-speed").center());
        assert_eq!(h.tab.markers.all()[0].actions.len(), 2);
        h.click_at(rect(&h, "remove-1").center());
        assert_eq!(h.tab.markers.all()[0].actions.len(), 1, "removed again");
        h.tab.editing_marker = None;

        seek(&mut h, 280);
        play_until(&mut h, 300);
        assert!(!h.playing(), "paused by the marker");
        assert_eq!(h.frame_no(), 300);
        assert_eq!(h.tab.shown_frame(), Some(300), "and the view shows that frame");

        let armed = h
            .ctx
            .data(|d| d.get_temp::<Rect>(switch_id(h.tab.id, "armed")))
            .expect("armed switch");
        h.click_at(armed.center());
        assert!(!h.tab.marker_rt.armed());
        seek(&mut h, 290);
        play_until(&mut h, 305);
        assert!(h.frame_no() > 300, "plays through while disarmed");
    }

    /// 3.4's coaching flow: paused on a marker with binding on (`B`), a drawing goes into a
    /// layer shown when playback reaches the marker and hidden when it resumes; the marker gets
    /// the pause that stops there.
    #[test]
    fn drawings_bound_to_a_marker_show_there_until_resume() {
        use crate::viewer::overlay::layers;
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        seek(&mut h, 600);
        h.frame(vec![key(egui::Key::M, Modifiers::NONE)]);
        let marker = h.tab.markers.all()[0].id;
        h.frame(vec![key(egui::Key::B, Modifiers::NONE)]);
        assert!(h.tab.marker_rt.bind_drawings());
        assert!(h.note().contains("belong to the marker"), "{}", h.note());
        h.frame(vec![key(egui::Key::D, Modifiers::NONE)]);
        let (a, b) = (Pos2::new(300.0, 200.0), Pos2::new(400.0, 300.0));
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.frame(vec![Event::PointerMoved(a)]);
        h.frame(vec![button(a, true)]);
        h.frame(vec![Event::PointerMoved(b)]);
        h.frame(vec![button(b, false)]);
        h.frame(vec![key(egui::Key::D, Modifiers::NONE)]);
        let layer = h.tab.overlay.layers()[0].clone();
        assert!(
            layers::bound_until_resume(&layer, marker),
            "{:?}",
            layer.visibility
        );
        assert_eq!(layer.name, "Drawing @ Marker 1");
        assert!(
            matches!(
                h.tab.markers.all()[0].actions[..],
                [svr_core::types::MarkerAction::Pause { .. }]
            ),
            "the marker got a pause"
        );

        let shown = |h: &Harness| {
            let s = scene(
                h.tab.playback.as_ref(),
                &h.tab.markers,
                &h.tab.marker_rt,
                LayerSource::TwoD,
            );
            layers::shown(&h.tab.overlay.layers()[0], &s)
        };
        seek(&mut h, 570);
        assert!(!shown(&h));
        play_until(&mut h, 600);
        assert_eq!((h.frame_no(), h.playing()), (600, false));
        assert!(shown(&h), "shown on the marker");
        h.frame(vec![key(egui::Key::Space, Modifiers::NONE)]);
        assert!(h.playing());
        assert!(!shown(&h), "resuming hides it");
    }

    /// 3.5's "done when": a prepared tab walked through with only `Space` and `←` / `→`.
    #[test]
    fn presentation_walks_through_markers_with_space_and_arrows() {
        use svr_core::types::MarkerAction as Action;
        let mut h = Harness::new(fixture("ko-ps-roy-puff-v3.19.1.slp"));
        let arrows = uuid::Uuid::new_v4();
        for (f, actions) in [
            (
                300,
                vec![
                    Action::Pause {
                        auto_resume_after_ms: None,
                    },
                    Action::ShowLayer { layer_id: arrows },
                ],
            ),
            (
                400,
                vec![Action::Pause {
                    auto_resume_after_ms: None,
                }],
            ),
        ] {
            let id = h.tab.markers.add(f);
            let m = h.tab.markers.get_mut(id).unwrap();
            m.actions = actions;
            if f == 300 {
                m.note = Some("Watch his DI".into());
            }
        }
        h.tab.marker_rt.set_armed(false); // preparing
        seek(&mut h, 280);

        // Press and release, like a user: egui ignores clicks while a key is held.
        let press = |h: &mut Harness, k| {
            h.frame(vec![key(k, Modifiers::NONE)]);
            let up = Event::Key {
                key: k,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: Modifiers::NONE,
            };
            h.frame(vec![up]);
        };
        press(&mut h, egui::Key::P);
        assert!(h.tab.presenting());
        assert!(h.tab.marker_rt.armed(), "presenting arms the markers");
        assert!(!h.tab.markers_armed(), "but that's not what is saved");
        assert!(!h.tab.duplicate(&h.ctx).marker_rt.armed(), "or duplicated");
        assert_eq!(
            h.ctx
                .read_response(h.tab.id.with("side"))
                .map(|r| r.rect.width() > 1.0),
            None,
            "no side panel"
        );
        let caption = |h: &Harness| {
            let pb = h.tab.playback.as_ref().unwrap();
            present::caption(pb.frame(), pb.is_playing(), h.tab.markers.all()).map(String::from)
        };

        play_until(&mut h, 300); // Space
        assert_eq!(
            (h.frame_no(), h.playing()),
            (300, false),
            "stops at the first marker"
        );
        assert_eq!(h.tab.marker_rt.forced(), &[(arrows, true)]);
        assert_eq!(caption(&h).as_deref(), Some("Watch his DI"));
        play_until(&mut h, 400); // Space again
        assert_eq!((h.frame_no(), h.playing()), (400, false), "on to the next");
        assert_eq!(caption(&h), None);

        press(&mut h, egui::Key::ArrowLeft);
        assert_eq!((h.frame_no(), h.playing()), (300, false), "← goes back a marker");
        assert_eq!(h.tab.marker_rt.forced(), &[(arrows, true)], "as if reached");
        press(&mut h, egui::Key::ArrowRight);
        assert_eq!(h.frame_no(), 400, "→ to the next");
        assert_eq!(
            h.tab.marker_rt.forced(),
            &[],
            "the arrows were the first marker's"
        );
        press(&mut h, egui::Key::ArrowRight);
        assert_eq!(h.frame_no(), 400, "no marker after the last");
        press(&mut h, egui::Key::ArrowLeft);
        press(&mut h, egui::Key::ArrowLeft);
        assert_eq!(h.frame_no(), -123, "before the first marker: the start");

        press(&mut h, egui::Key::Escape);
        assert!(!h.tab.presenting(), "Esc leaves");
        assert!(!h.tab.marker_rt.armed(), "markers as they were");
        press(&mut h, egui::Key::ArrowRight);
        assert_eq!(h.frame_no(), -123 + SKIP_LARGE, "→ skips 10 s again");

        h.click(TransportAction::TogglePresentation);
        assert!(h.tab.presenting(), "the button enters");
        h.click(TransportAction::TogglePresentation);
        assert!(!h.tab.presenting(), "and leaves");
    }
}
