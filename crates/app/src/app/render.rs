//! HQ renders (6.2): the "Make HQ video" button's state and the "HQ videos" window (the queue with
//! progress, cancel and retry, "render all open tabs", and the cache's size with "Clear cache").
//! The renders themselves run in the Dolphin service (`svr_dolphin::render`).

use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use svr_core::consts::FIRST_FRAME;
use svr_core::msg::{DolphinCommand, RenderCacheUsage, RenderInfo, RenderState};
use svr_core::settings::Settings;

/// The command that renders `replay` with the Dolphin and ISO from the settings.
pub fn render_command(settings: Option<&Settings>, replay: &Path, hidden: bool) -> DolphinCommand {
    DolphinCommand::Render {
        replay: replay.to_path_buf(),
        dolphin: settings.and_then(|s| s.dolphin_path.clone()),
        iso: settings.and_then(|s| s.iso_path.clone()),
        hidden,
    }
}

/// How far along a render is, from 0 to 1 (`None`: not started or over). Dumping is most of
/// the time (real time); encoding takes a few seconds per minute of game.
pub fn progress(state: &RenderState) -> Option<f32> {
    const DUMP_SHARE: f32 = 0.9;
    match state {
        RenderState::Dumping { frame, last } => {
            let total = (last - FIRST_FRAME).max(1) as f32;
            Some(((frame - FIRST_FRAME) as f32 / total).clamp(0.0, 1.0) * DUMP_SHARE)
        }
        RenderState::Encoding { done, total } => {
            Some(DUMP_SHARE + (1.0 - DUMP_SHARE) * (*done as f32 / (*total).max(1) as f32).min(1.0))
        }
        _ => None,
    }
}

/// A render that hasn't ended yet.
pub fn in_progress(state: &RenderState) -> bool {
    matches!(
        state,
        RenderState::Queued
            | RenderState::Starting
            | RenderState::Dumping { .. }
            | RenderState::Encoding { .. }
    )
}

/// What a render's state is called in the window and on the button.
pub fn describe(state: &RenderState) -> String {
    match state {
        RenderState::Queued => "Waiting".into(),
        RenderState::Starting => "Starting Dolphin…".into(),
        RenderState::Dumping { frame, last } => format!(
            "Dolphin plays the game: {} / {}",
            svr_core::consts::format_frame_time(*frame),
            svr_core::consts::format_frame_time(*last)
        ),
        RenderState::Encoding { .. } => "Making the video…".into(),
        RenderState::Done { info, .. } if info.verified => "Done".into(),
        RenderState::Done { .. } => "Done (the frame check didn't pass: may be off by a few frames)".into(),
        RenderState::Failed(e) => format!("Failed: {e}"),
        RenderState::Cancelled => "Cancelled".into(),
    }
}

fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else {
        format!("{mb:.0} MB")
    }
}

/// The ids of the window's buttons (for tests): `.with(("cancel", i))`, `.with(("retry", i))`,
/// `.with("all")`, `.with("clear")`, `.with("clear-yes")`.
pub fn renders_id() -> egui::Id {
    egui::Id::unique("renders")
}

#[derive(Default)]
pub struct Renders {
    pub open: bool,
    /// Run Dolphin on a virtual display (Linux with Xvfb).
    pub hidden: bool,
    /// Renders asked for in this run, in order, with their latest state.
    jobs: Vec<(PathBuf, RenderState)>,
    usage: Option<RenderCacheUsage>,
    /// "Clear cache" was clicked and waits for its confirmation.
    confirm_clear: bool,
    /// Renders from earlier runs, by replay (6.4): `None` while the cache is being asked, then
    /// what it answered.
    found: HashMap<PathBuf, Option<Option<(PathBuf, RenderInfo)>>>,
    was_open: bool,
}

impl Renders {
    pub fn on_update(&mut self, replay: PathBuf, state: RenderState) {
        match self.jobs.iter_mut().find(|(r, _)| *r == replay) {
            Some((_, s)) => *s = state,
            None => self.jobs.push((replay, state)),
        }
    }

    pub fn on_usage(&mut self, usage: RenderCacheUsage) {
        self.usage = Some(usage);
    }

    pub fn state(&self, replay: &Path) -> Option<&RenderState> {
        self.jobs.iter().find(|(r, _)| r == replay).map(|(_, s)| s)
    }

    /// The finished video of `replay`: made in this run, or found in the cache.
    pub fn video(&self, replay: &Path) -> Option<(&Path, &RenderInfo)> {
        match self.state(replay) {
            Some(RenderState::Done { video, info }) => Some((video, info)),
            // A new render replaces (or is replacing) a found one.
            Some(_) => None,
            None => match self.found.get(replay) {
                Some(Some(Some((video, info)))) => Some((video, info)),
                _ => None,
            },
        }
    }

    /// Ask the cache about `replay` once (a render from an earlier run): the command to send.
    pub fn find(&mut self, replay: &Path) -> Option<DolphinCommand> {
        if self.found.contains_key(replay) || self.state(replay).is_some() {
            return None;
        }
        self.found.insert(replay.to_path_buf(), None);
        Some(DolphinCommand::FindRender {
            replay: replay.to_path_buf(),
        })
    }

    /// Take a render off the list. A finished one's video stays known; otherwise the cache is asked again.
    fn remove(&mut self, i: usize) {
        match self.jobs.remove(i) {
            (replay, RenderState::Done { video, info }) => {
                self.found.insert(replay, Some(Some((video, info))));
            }
            (replay, _) => {
                self.found.remove(&replay);
            }
        }
    }

    /// The cache's answer to [`Renders::find`].
    pub fn on_found(&mut self, replay: PathBuf, video: Option<(PathBuf, RenderInfo)>) {
        self.found.insert(replay, Some(video));
    }

    pub fn active(&self) -> usize {
        self.jobs.iter().filter(|(_, s)| in_progress(s)).count()
    }

    /// Ask for a render of `replay` (shown as waiting until the service answers).
    pub fn request(&mut self, settings: Option<&Settings>, replay: &Path) -> DolphinCommand {
        if !self.state(replay).is_some_and(in_progress) {
            self.on_update(replay.to_path_buf(), RenderState::Queued);
        }
        render_command(settings, replay, self.hidden)
    }

    /// The top bar's button for the shown tab's replay: "Make HQ video", its progress, or done.
    /// Returns a command when a render is asked for.
    pub fn button(
        &mut self,
        ui: &mut egui::Ui,
        settings: Option<&Settings>,
        replay: &Path,
    ) -> Option<DolphinCommand> {
        let state = match self.state(replay) {
            None => self.video(replay).map(|(video, info)| RenderState::Done {
                video: video.to_path_buf(),
                info: info.clone(),
            }),
            s => s.cloned(),
        };
        let (text, hover) = match &state {
            Some(s) if in_progress(s) => (
                match progress(s) {
                    Some(p) => format!("Making the HQ video: {:.0} %", p * 100.0),
                    None => "Making the HQ video…".into(),
                },
                describe(s),
            ),
            Some(RenderState::Done { .. }) => ("HQ video ready".into(), "Shown with the \"HQ video\" switch below the view. Click for the list of videos.".into()),
            _ => (
                "Make HQ video".into(),
                "Record this game as the real game shows it, with Slippi's playback Dolphin. It is made once, in the background, \
                 and takes up to as long as the game did."
                    .into(),
            ),
        };
        let clicked = ui.button(text).on_hover_text(hover).clicked();
        match state {
            None | Some(RenderState::Failed(_) | RenderState::Cancelled) if clicked => {
                self.open = true;
                Some(self.request(settings, replay))
            }
            _ => {
                if clicked {
                    self.open = true;
                }
                None
            }
        }
    }

    /// The "HQ videos" window. `tabs` are the open tabs' replays (for "Make videos of all open tabs").
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        settings: Option<&Settings>,
        tabs: &[PathBuf],
    ) -> Vec<DolphinCommand> {
        let mut commands = Vec::new();
        if self.open && !self.was_open {
            commands.push(DolphinCommand::RenderCacheUsage);
        }
        self.was_open = self.open;
        if !self.open {
            return commands;
        }
        let mut open = true;
        crate::app::windows::centred(ctx, egui::Window::new("HQ videos"))
            .open(&mut open)
            .collapsible(false)
            .default_width(560.0)
            .show(ctx, |ui| self.contents(ui, settings, tabs, &mut commands));
        self.open = open;
        commands
    }

    fn contents(
        &mut self,
        ui: &mut egui::Ui,
        settings: Option<&Settings>,
        tabs: &[PathBuf],
        commands: &mut Vec<DolphinCommand>,
    ) {
        let id = renders_id();
        let store = |ui: &egui::Ui, key: egui::Id, r: &egui::Response| {
            ui.ctx().data_mut(|d| d.insert_temp(key, r.rect))
        };
        ui.label(
            "An HQ video shows a replay exactly as the game does. Slippi's playback Dolphin plays the game through once while \
             it is recorded, one replay at a time; keep working meanwhile.",
        );
        if svr_dolphin::render::display::available() {
            ui.checkbox(&mut self.hidden, "Hide Dolphin meanwhile")
                .on_hover_text("Dolphin draws on a virtual screen (Xvfb) instead of a window; much slower than real time");
        }
        ui.add_space(4.0);
        let todo: Vec<&PathBuf> = tabs
            .iter()
            .filter(|t| self.video(t).is_none() && !self.state(t).is_some_and(in_progress))
            .collect();
        let b = ui.add_enabled(
            !todo.is_empty(),
            egui::Button::new(format!("Make videos of all open tabs ({})", todo.len())),
        );
        store(ui, id.with("all"), &b);
        if b.clicked() {
            let todo: Vec<PathBuf> = todo.into_iter().cloned().collect();
            for t in todo {
                commands.push(self.request(settings, &t));
            }
        }
        ui.separator();
        if self.jobs.is_empty() {
            ui.weak(
                "None made since the app started. Open a replay and press \"Make HQ video\" in the top bar.",
            );
        }
        let mut remove = None;
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (i, (replay, state)) in self.jobs.iter().enumerate() {
                let name = replay.file_name().map_or_else(
                    || replay.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                ui.horizontal(|ui| {
                    ui.label(name).on_hover_text(replay.display().to_string());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if in_progress(state) {
                            let b = ui.button("Cancel");
                            store(ui, id.with(("cancel", i)), &b);
                            if b.clicked() {
                                commands.push(DolphinCommand::CancelRender {
                                    replay: replay.clone(),
                                });
                            }
                        } else {
                            if ui
                                .small_button("×")
                                .on_hover_text("Remove from the list")
                                .clicked()
                            {
                                remove = Some(i);
                            }
                            if matches!(state, RenderState::Failed(_) | RenderState::Cancelled) {
                                let b = ui.button("Try again");
                                store(ui, id.with(("retry", i)), &b);
                                if b.clicked() {
                                    commands.push(render_command(settings, replay, self.hidden));
                                }
                            }
                        }
                    });
                });
                if let Some(p) = progress(state) {
                    ui.add(egui::ProgressBar::new(p).text(describe(state)));
                } else {
                    let text = describe(state);
                    match state {
                        RenderState::Failed(_) => ui.colored_label(ui.visuals().error_fg_color, text),
                        RenderState::Done { info, video } if !info.verified => ui
                            .colored_label(ui.visuals().warn_fg_color, text)
                            .on_hover_text(video.display().to_string()),
                        RenderState::Done { video, .. } => {
                            ui.weak(text).on_hover_text(video.display().to_string())
                        }
                        _ => ui.weak(text),
                    };
                }
                ui.add_space(4.0);
            }
        });
        if let Some(i) = remove {
            self.remove(i);
        }
        ui.separator();
        ui.horizontal(|ui| {
            match &self.usage {
                Some(u) => {
                    ui.label(format!(
                        "Stored: {} {}, {}",
                        u.videos,
                        if u.videos == 1 { "video" } else { "videos" },
                        megabytes(u.bytes)
                    ));
                    if let Some(e) = &u.error {
                        ui.colored_label(ui.visuals().error_fg_color, format!("Couldn't clear it: {e}"));
                    }
                }
                None => {
                    ui.spinner();
                }
            }
            if self.confirm_clear {
                ui.label("Delete every HQ video? They can be made again.");
                let yes = ui.button("Delete");
                store(ui, id.with("clear-yes"), &yes);
                if yes.clicked() {
                    self.confirm_clear = false;
                    self.usage = None;
                    commands.push(DolphinCommand::ClearRenderCache);
                    self.jobs.retain(|(_, s)| in_progress(s));
                    self.found.clear();
                }
                if ui.button("Keep").clicked() {
                    self.confirm_clear = false;
                }
            } else {
                let b = ui.add_enabled(
                    self.usage.as_ref().is_some_and(|u| u.bytes > 0),
                    egui::Button::new("Delete all…"),
                );
                store(ui, id.with("clear"), &b);
                if b.clicked() {
                    self.confirm_clear = true;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> RenderInfo {
        RenderInfo {
            start_frame: -123,
            frame_count: 300,
            fps: 60,
            verified: true,
            padded_head: 2,
            padded_tail: 3,
        }
    }

    #[test]
    fn progress_runs_from_dolphin_to_ffmpeg() {
        assert_eq!(progress(&RenderState::Queued), None);
        assert_eq!(
            progress(&RenderState::Dumping {
                frame: -123,
                last: 177
            }),
            Some(0.0)
        );
        let half = progress(&RenderState::Dumping { frame: 27, last: 177 }).unwrap();
        assert!((half - 0.45).abs() < 1e-6, "{half}");
        assert_eq!(
            progress(&RenderState::Encoding { done: 0, total: 300 }),
            Some(0.9)
        );
        assert_eq!(
            progress(&RenderState::Encoding {
                done: 300,
                total: 300
            }),
            Some(1.0)
        );
        assert_eq!(progress(&RenderState::Encoding { done: 0, total: 0 }), Some(0.9));
    }

    #[test]
    fn a_video_taken_off_the_list_is_still_there() {
        let mut r = Renders::default();
        let a = PathBuf::from("/r/a.slp");
        assert!(r.find(&a).is_some());
        r.on_found(a.clone(), None);
        r.on_update(
            a.clone(),
            RenderState::Done {
                video: "/c/a.mp4".into(),
                info: info(),
            },
        );
        r.remove(0);
        assert_eq!(r.video(&a).map(|(v, _)| v), Some(Path::new("/c/a.mp4")));
        // One that failed: the cache is asked again.
        r.on_update(a.clone(), RenderState::Cancelled);
        r.remove(0);
        assert_eq!(r.video(&a), None);
        assert!(r.find(&a).is_some());
    }

    #[test]
    fn renders_from_earlier_runs_are_asked_for_once() {
        let mut r = Renders::default();
        let a = PathBuf::from("/r/a.slp");
        let b = PathBuf::from("/r/b.slp");
        assert_eq!(r.find(&a), Some(DolphinCommand::FindRender { replay: a.clone() }));
        assert_eq!(r.find(&a), None, "asked already");
        assert_eq!(r.video(&a), None, "no answer yet");
        r.on_found(a.clone(), Some(("/c/a.mp4".into(), info())));
        r.on_found(b.clone(), None);
        assert_eq!(r.video(&a).map(|(v, _)| v), Some(Path::new("/c/a.mp4")));
        assert_eq!(r.video(&b), None);
        assert_eq!(r.find(&b), None);
        // A new render of it hides the old video until it's done.
        r.request(None, &a);
        assert_eq!(r.video(&a), None);
        r.on_update(
            a.clone(),
            RenderState::Done {
                video: "/c/a2.mp4".into(),
                info: info(),
            },
        );
        assert_eq!(r.video(&a).map(|(v, _)| v), Some(Path::new("/c/a2.mp4")));
        // A replay rendered in this run isn't looked up.
        let c = PathBuf::from("/r/c.slp");
        r.request(None, &c);
        assert_eq!(r.find(&c), None);
    }

    #[test]
    fn jobs_follow_the_service() {
        let mut r = Renders::default();
        let a = PathBuf::from("/r/a.slp");
        let cmd = r.request(None, &a);
        assert!(matches!(cmd, DolphinCommand::Render { ref replay, hidden: false, .. } if *replay == a));
        assert_eq!(r.state(&a), Some(&RenderState::Queued));
        assert_eq!(r.active(), 1);
        r.on_update(a.clone(), RenderState::Dumping { frame: 0, last: 100 });
        r.on_update(
            a.clone(),
            RenderState::Done {
                video: "/c/x.mp4".into(),
                info: info(),
            },
        );
        assert_eq!(r.active(), 0);
        assert_eq!(
            r.video(&a).map(|(v, _)| v.to_path_buf()),
            Some(PathBuf::from("/c/x.mp4"))
        );
        assert_eq!(r.jobs.len(), 1, "one row per replay");
        assert!(
            describe(&RenderState::Done {
                video: "/x".into(),
                info: RenderInfo {
                    verified: false,
                    ..info()
                }
            })
            .contains("frame check")
        );
    }

    fn screen() -> egui::RawInput {
        let size = egui::vec2(1280.0, 800.0);
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        }
    }

    fn click(ctx: &egui::Context, r: &mut Renders, key: egui::Id, tabs: &[PathBuf]) -> Vec<DolphinCommand> {
        let rect: egui::Rect = ctx.data(|d| d.get_temp(key)).expect("button drawn");
        let pos = rect.center();
        let mut commands = Vec::new();
        for pressed in [None, Some(true), Some(false)] {
            let mut raw = screen();
            raw.events.push(egui::Event::PointerMoved(pos));
            if let Some(pressed) = pressed {
                raw.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            let mut out = ctx.run_ui(raw, |ui| commands.extend(r.show(ui.ctx(), None, tabs)));
            out.textures_delta.clear();
        }
        commands
    }

    #[test]
    fn window_renders_all_tabs_cancels_retries_and_clears() {
        let ctx = egui::Context::default();
        let mut r = Renders {
            open: true,
            ..Default::default()
        };
        let tabs = [PathBuf::from("/r/a.slp"), PathBuf::from("/r/b.slp")];
        let frame = |r: &mut Renders| {
            let mut commands = Vec::new();
            let mut out = ctx.run_ui(screen(), |ui| commands.extend(r.show(ui.ctx(), None, &tabs)));
            out.textures_delta.clear();
            commands
        };
        assert_eq!(
            frame(&mut r),
            [DolphinCommand::RenderCacheUsage],
            "asked when opened"
        );
        frame(&mut r);
        let c = click(&ctx, &mut r, renders_id().with("all"), &tabs);
        assert_eq!(c.len(), 2, "{c:?}");
        assert_eq!(r.active(), 2);
        frame(&mut r);
        let c = click(&ctx, &mut r, renders_id().with(("cancel", 0)), &tabs);
        assert_eq!(
            c,
            [DolphinCommand::CancelRender {
                replay: tabs[0].clone()
            }]
        );
        r.on_update(tabs[0].clone(), RenderState::Cancelled);
        frame(&mut r);
        let c = click(&ctx, &mut r, renders_id().with(("retry", 0)), &tabs);
        assert!(matches!(&c[..], [DolphinCommand::Render { replay, .. }] if *replay == tabs[0]));

        r.on_usage(RenderCacheUsage {
            videos: 2,
            bytes: 5_000_000,
            error: None,
        });
        frame(&mut r);
        click(&ctx, &mut r, renders_id().with("clear"), &tabs);
        frame(&mut r);
        let c = click(&ctx, &mut r, renders_id().with("clear-yes"), &tabs);
        assert_eq!(c, [DolphinCommand::ClearRenderCache]);
    }
}
