//! A minimal replay window around the 2D renderer and the playback controller, until the
//! viewer tab (2.3) exists. Opened from the library (double-click / Enter) or with
//! `--replay <file>`.

use super::TwoDSource;
use super::camera::CameraMode;
use crate::viewer::playback::PlaybackController;
use eframe::egui;
use std::path::PathBuf;
use svr_core::Frame;
use svr_core::consts::{SKIP_LARGE, SPEED_PRESETS, format_frame_time};

pub struct ReplayPreview {
    pub open: bool,
    id: egui::Id,
    title: String,
    source: TwoDSource,
    playback: Option<PlaybackController>,
    start_frame: Option<Frame>,
}

impl ReplayPreview {
    pub fn new(path: PathBuf, ctx: &egui::Context, start_frame: Option<Frame>) -> Self {
        let title = path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Replay".into());
        let wake = ctx.clone();
        Self {
            open: true,
            id: egui::Id::unique(("replay-preview", &path)),
            title,
            source: TwoDSource::open(path, move || wake.request_repaint()),
            playback: None,
            start_frame,
        }
    }

    /// The frame on screen once the replay is loaded.
    pub fn shown_frame(&self) -> Option<Frame> {
        self.playback.as_ref().map(|_| self.source.frame())
    }

    pub fn path(&self) -> &std::path::Path {
        self.source.path()
    }

    pub fn error(&self) -> Option<&str> {
        self.source.error()
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        if self.source.poll()
            && let Some((first, last)) = self.source.frame_range()
        {
            let mut pb = PlaybackController::new(Default::default(), first, last);
            if let Some(f) = self.start_frame {
                pb.seek(f);
            }
            self.playback = Some(pb);
        }
        if let Some(pb) = &mut self.playback {
            pb.tick(&mut self.source);
            pb.take_events();
            if pb.is_animating() {
                ctx.request_repaint();
            }
        }
        let mut open = self.open;
        egui::Window::new(&self.title)
            .id(self.id)
            .open(&mut open)
            .default_size([960.0, 640.0])
            .resizable(true)
            .show(ctx, |ui| self.contents(ui));
        self.open = open;
    }

    fn contents(&mut self, ui: &mut egui::Ui) {
        if let Some(pb) = &mut self.playback {
            controls(ui, pb, &mut self.source);
            if let Some(d) = self.source.loaded().and_then(|l| l.damage.clone()) {
                ui.colored_label(ui.visuals().warn_fg_color, format!("Incomplete replay: {d}."));
            }
        }
        let size = ui.available_size().max(egui::vec2(160.0, 90.0));
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        if response.clicked()
            && let Some(pb) = &mut self.playback
        {
            pb.toggle();
        }
        self.source.paint(ui.painter(), rect);
    }
}

fn controls(ui: &mut egui::Ui, pb: &mut PlaybackController, source: &mut TwoDSource) {
    // Mouse-only controls for now; the keybinding system is 2.4. Space / , / . act on the
    // window under the pointer, when no text field has focus.
    if ui.ui_contains_pointer() && !ui.ctx().egui_wants_keyboard_input() {
        let (space, comma, period) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::Comma),
                i.key_pressed(egui::Key::Period),
            )
        });
        if space {
            pb.toggle();
        }
        if comma {
            pb.step(-1);
        }
        if period {
            pb.step(1);
        }
    }
    ui.horizontal(|ui| {
        if ui.button("|<").on_hover_text("First frame").clicked() {
            pb.seek(pb.first_frame());
        }
        if ui.button("-10 s").clicked() {
            pb.skip_seconds(-(SKIP_LARGE as f32) / 60.0);
        }
        if ui.button("-1 f").on_hover_text("Previous frame (,)").clicked() {
            pb.step(-1);
        }
        let play = if pb.is_playing() { "Pause" } else { "Play" };
        if ui.button(play).on_hover_text("Space").clicked() {
            pb.toggle();
        }
        if ui.button("+1 f").on_hover_text("Next frame (.)").clicked() {
            pb.step(1);
        }
        if ui.button("+10 s").clicked() {
            pb.skip_seconds(SKIP_LARGE as f32 / 60.0);
        }
        let mut speed = pb.speed();
        egui::ComboBox::from_id_salt("speed")
            .selected_text(format!("{speed}x"))
            .width(60.0)
            .show_ui(ui, |ui| {
                for s in SPEED_PRESETS {
                    ui.selectable_value(&mut speed, s, format!("{s}x"));
                }
            });
        if speed != pb.speed() {
            pb.set_speed(speed);
        }
        ui.monospace(format!("{}  ({})", format_frame_time(pb.frame()), pb.frame()));
    });
    ui.horizontal(|ui| {
        let o = &mut source.options;
        let mut follow = o.camera == CameraMode::Follow;
        ui.checkbox(&mut follow, "Follow camera");
        o.camera = if follow {
            CameraMode::Follow
        } else {
            CameraMode::Fixed
        };
        ui.checkbox(&mut o.show_hud, "HUD");
        ui.checkbox(&mut o.show_action_names, "Action names");
        ui.checkbox(&mut o.show_items, "Items");
    });
    let mut frame = pb.frame();
    let width = ui.available_width();
    ui.spacing_mut().slider_width = width;
    let slider = egui::Slider::new(&mut frame, pb.first_frame()..=pb.last_frame()).show_value(false);
    if ui.add(slider).changed() {
        pb.seek(frame);
    }
}
