//! The transport bar under the viewport: skip, step, play/pause, speed, the frame/time display,
//! the sound, and the side-panel and fullscreen toggles.
//!
//! Widgets only report [`TransportAction`]s; [`apply`] turns them into playback commands, so
//! buttons, the viewport and keybindings ([`for_command`]) all go through the same code.

use crate::app::keybinds::{CommandId, Keymap};
use crate::viewer::playback::{Clock, PlaybackController};
use crate::viewer::sources::video::Sound;
use crate::viewer::tab::views::{VIEWS, view_name};
use eframe::egui::{
    self, Align, Color32, FontId, Id, Layout, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, pos2, vec2,
};
use svr_core::Frame;
use svr_core::consts::{SKIP_LARGE, SKIP_SMALL, SPEED_PRESETS, format_frame_time};
use svr_core::types::SourceKind;

/// Something the user asked the viewer to do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransportAction {
    /// −10 s (keeps playing).
    SkipBack,
    /// Pause, then −1 frame.
    StepBack,
    TogglePlay,
    /// Pause, then +1 frame.
    StepForward,
    /// +10 s (keeps playing).
    SkipForward,
    /// −1 s (keeps playing).
    NudgeBack,
    /// +1 s (keeps playing).
    NudgeForward,
    /// The next slower / faster speed preset.
    Slower,
    Faster,
    SetSpeed(f32),
    Seek(Frame),
    /// 2D, 3D or the HQ video (11.2).
    SetView(SourceKind),
    ToggleSidePanel,
    ToggleFullscreen,
    LeaveFullscreen,
    /// Enter (pausing) or leave draw mode.
    ToggleDrawMode,
    /// Enter or leave presentation mode (3.5).
    TogglePresentation,
    /// Mute or unmute the HQ video (I.1) and the 3D view (6.8).
    ToggleMute,
    /// Their volume in percent; also unmutes.
    SetVolume(u8),
}

/// The playback part of an action. Returns `false` for actions the tab handles itself
/// (side panel, fullscreen, draw mode).
pub fn apply<C: Clock>(pb: &mut PlaybackController<C>, action: TransportAction) -> bool {
    use TransportAction::*;
    match action {
        SkipBack => pb.seek(pb.frame().saturating_sub(SKIP_LARGE)),
        StepBack => pb.step(-1),
        TogglePlay => pb.toggle(),
        StepForward => pb.step(1),
        SkipForward => pb.seek(pb.frame().saturating_add(SKIP_LARGE)),
        NudgeBack => pb.seek(pb.frame().saturating_sub(SKIP_SMALL)),
        NudgeForward => pb.seek(pb.frame().saturating_add(SKIP_SMALL)),
        Slower => pb.slower(),
        Faster => pb.faster(),
        SetSpeed(s) => pb.set_speed(s),
        Seek(f) => pb.seek(f),
        ToggleSidePanel | ToggleFullscreen | LeaveFullscreen | ToggleDrawMode | TogglePresentation
        | ToggleMute | SetVolume(_) | SetView(_) => {
            return false;
        }
    }
    true
}

/// The viewer action a keyboard command stands for (`None`: not a viewer command, or not
/// built yet). `Back` (Esc) leaves fullscreen (the tab first leaves draw mode, then presentation
/// mode, with it).
pub fn for_command(cmd: CommandId) -> Option<TransportAction> {
    use TransportAction::*;
    Some(match cmd {
        CommandId::TogglePlay => TogglePlay,
        CommandId::SkipBack => SkipBack,
        CommandId::SkipForward => SkipForward,
        CommandId::NudgeBack => NudgeBack,
        CommandId::NudgeForward => NudgeForward,
        CommandId::StepBack => StepBack,
        CommandId::StepForward => StepForward,
        CommandId::Slower => Slower,
        CommandId::Faster => Faster,
        CommandId::NormalSpeed => SetSpeed(1.0),
        CommandId::Fullscreen => ToggleFullscreen,
        CommandId::SidePanel => ToggleSidePanel,
        CommandId::Back => LeaveFullscreen,
        CommandId::ToggleDrawMode => ToggleDrawMode,
        CommandId::Presentation => TogglePresentation,
        CommandId::ToggleMute => ToggleMute,
        _ => return None,
    })
}

/// A button's tooltip with its current key, if it has one: "Pause (Space)".
fn tip(keys: &Keymap, text: &str, cmd: CommandId) -> String {
    match keys.label(cmd) {
        Some(k) => format!("{text} ({k})"),
        None => text.to_string(),
    }
}

/// `1×`, `0.25×`: speeds as shown in the dropdown.
pub fn speed_label(speed: f32) -> String {
    format!("{speed}×")
}

/// The id of a transport button, so tests (and later the cheat sheet) can find it.
pub fn button_id(tab: Id, action: TransportAction) -> Id {
    tab.with(("transport", format!("{action:?}")))
}

/// What the bar shows; read from the playback controller each frame.
pub struct BarState {
    pub frame: Frame,
    pub first_frame: Frame,
    pub last_frame: Frame,
    pub playing: bool,
    pub speed: f32,
    pub side_panel: bool,
    pub fullscreen: bool,
    pub draw_mode: bool,
    pub presenting: bool,
    /// The sound, while the HQ video or the 3D view with its sounds is shown (the 2D view has none).
    pub sound: Option<Sound>,
    /// The view on screen, and why each of [`VIEWS`] can't be shown, if it can't.
    pub view: SourceKind,
    pub view_problems: [Option<String>; 3],
    /// How far the HQ video is (0–1), while it's being made.
    pub video_progress: Option<f32>,
}

/// Draw the bar and return what was clicked. With `state == None` (replay still loading or
/// unreadable) the playback controls are disabled.
pub fn bar(ui: &mut Ui, tab: Id, state: Option<&BarState>, keys: &Keymap) -> Vec<TransportAction> {
    let mut actions = Vec::new();
    let nothing = BarState {
        frame: svr_core::consts::FIRST_FRAME,
        first_frame: svr_core::consts::FIRST_FRAME,
        last_frame: svr_core::consts::FIRST_FRAME,
        playing: false,
        speed: 1.0,
        side_panel: false,
        fullscreen: false,
        draw_mode: false,
        presenting: false,
        sound: None,
        view: SourceKind::TwoD,
        view_problems: Default::default(),
        video_progress: None,
    };
    let s = state.unwrap_or(&nothing);
    let ready = state.is_some();
    // Both groups on one row when they fit (their widths from the last frame), else the right
    // group gets its own row: an overflowing row widened the panel's content, and the timeline
    // under it then ran on under the side panel, its end out of reach.
    let widths_id = tab.with("transport-widths");
    let (left_w, right_w) = ui
        .data(|d| d.get_temp::<(f32, f32)>(widths_id))
        .unwrap_or_default();
    let gap = 16.0;
    let one_row = left_w + gap + right_w <= ui.available_width();
    let mut widths = (left_w, right_w);
    if one_row {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            widths.0 = left_group(ui, tab, s, ready, keys, &mut actions);
            widths.1 = right_group(ui, tab, s, ready, keys, &mut actions);
        });
    } else {
        // Wrapped if even the left group alone is too wide. Its width is kept from the one-row
        // layout (a wrapped width would make the row look like it fits next frame, and flip).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            widths.0 = left_w.max(left_group(ui, tab, s, ready, keys, &mut actions));
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            widths.1 = right_group(ui, tab, s, ready, keys, &mut actions);
        });
    }
    if widths != (left_w, right_w) {
        ui.data_mut(|d| d.insert_temp(widths_id, widths));
        ui.ctx().request_repaint();
    }
    actions
}

/// Play, step, skip, speed, time and frame. Returns the group's width.
fn left_group(
    ui: &mut Ui,
    tab: Id,
    s: &BarState,
    ready: bool,
    keys: &Keymap,
    actions: &mut Vec<TransportAction>,
) -> f32 {
    ui.add_enabled_ui(ready, |ui| {
        use TransportAction::*;
        let mut button = |ui: &mut Ui, action, icon, text: Option<&str>, tip: String| {
            if icon_button(ui, button_id(tab, action), icon, text)
                .on_hover_text(tip)
                .clicked()
            {
                actions.push(action);
            }
        };
        let t = |text, cmd| tip(keys, text, cmd);
        button(
            ui,
            SkipBack,
            Icon::SkipBack,
            Some("10 s"),
            t("Back 10 seconds", CommandId::SkipBack),
        );
        button(
            ui,
            StepBack,
            Icon::StepBack,
            None,
            t("Previous frame", CommandId::StepBack),
        );
        let (icon, text) = if s.playing {
            (Icon::Pause, "Pause")
        } else {
            (Icon::Play, "Play")
        };
        button(ui, TogglePlay, icon, None, t(text, CommandId::TogglePlay));
        button(
            ui,
            StepForward,
            Icon::StepForward,
            None,
            t("Next frame", CommandId::StepForward),
        );
        button(
            ui,
            SkipForward,
            Icon::SkipForward,
            Some("10 s"),
            t("Forward 10 seconds", CommandId::SkipForward),
        );

        ui.separator();
        let mut speed = s.speed;
        egui::ComboBox::from_id_salt(tab.with("speed"))
            .selected_text(speed_label(speed))
            .width(64.0)
            .show_ui(ui, |ui| {
                for p in SPEED_PRESETS {
                    ui.selectable_value(&mut speed, p, speed_label(p));
                }
            })
            .response
            .on_hover_text(speed_tip(keys));
        if speed != s.speed {
            actions.push(SetSpeed(speed));
        }

        ui.separator();
        ui.monospace(format!(
            "{} / {}",
            format_frame_time(s.frame),
            format_frame_time(s.last_frame)
        ))
        .on_hover_text("Game time (m:ss.ff, ff = frame within the second)");
        let mut frame = s.frame;
        let drag = egui::DragValue::new(&mut frame)
            .range(s.first_frame..=s.last_frame)
            .speed(1.0)
            .prefix("frame ");
        if ui
            .add(drag)
            .on_hover_text("Slippi frame number: drag to scrub, click to type one")
            .changed()
        {
            actions.push(Seek(frame));
        }

        if let Some(sound) = s.sound {
            ui.separator();
            sound_controls(ui, tab, sound, keys, actions);
        }
    })
    .response
    .rect
    .width()
}

/// A speaker button that mutes and unmutes, and a volume slider.
fn sound_controls(ui: &mut Ui, tab: Id, sound: Sound, keys: &Keymap, actions: &mut Vec<TransportAction>) {
    let (icon, text) = if sound.muted {
        (Icon::Muted, "Unmute")
    } else {
        (Icon::Speaker, "Mute")
    };
    if icon_button(ui, button_id(tab, TransportAction::ToggleMute), icon, None)
        .on_hover_text(tip(keys, text, CommandId::ToggleMute))
        .clicked()
    {
        actions.push(TransportAction::ToggleMute);
    }
    let mut volume = sound.volume.min(100);
    let shown = if sound.muted { 0 } else { volume };
    let mut slider_value = shown;
    let r = ui
        .scope(|ui| {
            ui.spacing_mut().slider_width = 70.0;
            ui.add(egui::Slider::new(&mut slider_value, 0..=100).show_value(false))
        })
        .inner;
    if slider_value != shown {
        volume = slider_value;
        actions.push(TransportAction::SetVolume(volume));
    }
    r.on_hover_text(format!(
        "Volume: {}",
        if sound.muted {
            "muted".to_string()
        } else {
            format!("{volume} %")
        }
    ));
}

/// Side panel, presentation, draw mode and fullscreen, right-aligned. Returns the buttons' width.
fn right_group(
    ui: &mut Ui,
    tab: Id,
    s: &BarState,
    ready: bool,
    keys: &Keymap,
    actions: &mut Vec<TransportAction>,
) -> f32 {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        use TransportAction::*;
        let (icon, text) = if s.fullscreen {
            (
                Icon::ExitFullscreen,
                tip(keys, "Leave fullscreen", CommandId::Back),
            )
        } else {
            let t = tip(keys, "Fullscreen", CommandId::Fullscreen);
            (Icon::Fullscreen, format!("{t}; or double-click the view"))
        };
        if icon_button(ui, button_id(tab, ToggleFullscreen), icon, None)
            .on_hover_text(text)
            .clicked()
        {
            actions.push(ToggleFullscreen);
        }
        let text = if s.draw_mode {
            "Leave draw mode"
        } else {
            "Draw on the replay (pauses)"
        };
        let r = icon_button_sel(
            ui,
            button_id(tab, ToggleDrawMode),
            Icon::Pen,
            Some("Draw"),
            s.draw_mode,
        );
        if r.on_hover_text(tip(keys, text, CommandId::ToggleDrawMode))
            .clicked()
        {
            actions.push(ToggleDrawMode);
        }
        let text = if s.presenting {
            "Leave presentation mode"
        } else {
            "Present: only the replay and your drawings; ← / → go from marker to marker"
        };
        let r = icon_button_sel(
            ui,
            button_id(tab, TogglePresentation),
            Icon::Present,
            None,
            s.presenting,
        );
        if r.on_hover_text(tip(keys, text, CommandId::Presentation))
            .clicked()
        {
            actions.push(TogglePresentation);
        }
        if s.presenting {
            let hint = match keys.label(CommandId::Back) {
                Some(k) => format!("Presenting · {k} to leave"),
                None => "Presenting".to_string(),
            };
            ui.label(egui::RichText::new(hint).weak());
        } else if !s.fullscreen {
            let text = if s.side_panel {
                "Hide the side panel"
            } else {
                "Show the side panel (mistakes, events, notes, replay)"
            };
            let r = icon_button(ui, button_id(tab, ToggleSidePanel), Icon::SidePanel, None);
            if r.on_hover_text(tip(keys, text, CommandId::SidePanel)).clicked() {
                actions.push(ToggleSidePanel);
            }
        }
        if ready && !s.presenting {
            ui.separator();
            view_switch(ui, tab, s, keys, actions);
        }
    })
    .response
    .rect
    .width()
}

/// "2D | 3D | HQ video". One that can't be shown is weak, and a click on it says why. (Laid out
/// from the right, like the group it is in.)
fn view_switch(ui: &mut Ui, tab: Id, s: &BarState, keys: &Keymap, actions: &mut Vec<TransportAction>) {
    for (v, problem) in VIEWS.into_iter().zip(&s.view_problems).rev() {
        let on = s.view == v;
        let mut text = view_name(v).to_string();
        if let (SourceKind::Video, Some(p)) = (v, s.video_progress) {
            text += &format!(" {:.0} %", p * 100.0);
        }
        let mut text = egui::RichText::new(text);
        if problem.is_some() {
            text = text.weak();
        }
        let what = match v {
            SourceKind::TwoD => "Shapes on a simple stage",
            SourceKind::ThreeD => "The stage and characters from your Melee disc, with the game's sounds",
            SourceKind::Video => "The recording from the real game",
        };
        let what = match problem {
            Some(p) => format!("{what}.\n{p}."),
            None => format!("{}.", tip(keys, what, CommandId::SwitchSource)),
        };
        let r = ui.selectable_label(on, text).on_hover_text(what);
        let id = button_id(tab, TransportAction::SetView(v));
        ui.data_mut(|d| d.insert_temp(id, r.rect));
        if r.clicked() && !on {
            actions.push(TransportAction::SetView(v));
        }
    }
}

/// "Playback speed (slower [, faster ], 1× \)" with the current keys.
fn speed_tip(keys: &Keymap) -> String {
    let parts: Vec<_> = [
        ("slower", CommandId::Slower),
        ("faster", CommandId::Faster),
        ("1×", CommandId::NormalSpeed),
    ]
    .into_iter()
    .filter_map(|(what, cmd)| keys.label(cmd).map(|k| format!("{what} {k}")))
    .collect();
    if parts.is_empty() {
        "Playback speed".into()
    } else {
        format!("Playback speed ({})", parts.join(", "))
    }
}

/// Transport icons, painted as shapes (the default egui fonts have no media-control glyphs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    StepBack,
    StepForward,
    SkipBack,
    SkipForward,
    Fullscreen,
    ExitFullscreen,
    SidePanel,
    Pen,
    Present,
    Speaker,
    Muted,
}

const ICON: f32 = 14.0;

/// A frameless button with a painted icon and optional text after it.
fn icon_button(ui: &mut Ui, id: Id, icon: Icon, text: Option<&str>) -> Response {
    icon_button_sel(ui, id, icon, text, false)
}

/// [`icon_button`] that can be shown switched on (draw mode).
fn icon_button_sel(ui: &mut Ui, id: Id, icon: Icon, text: Option<&str>, selected: bool) -> Response {
    let font = FontId::proportional(13.0);
    let galley = text.map(|t| {
        ui.painter()
            .layout_no_wrap(t.to_string(), font.clone(), Color32::PLACEHOLDER)
    });
    let pad = vec2(7.0, 4.0);
    let text_w = galley.as_ref().map_or(0.0, |g| g.size().x + 4.0);
    let size = vec2(
        ICON + text_w,
        ICON.max(ui.spacing().interact_size.y - 2.0 * pad.y),
    ) + 2.0 * pad;
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    if ui.is_rect_visible(rect) {
        let visuals = ui.style().interact(&response);
        let fill = if selected {
            ui.visuals().selection.bg_fill
        } else if response.hovered() || response.has_focus() {
            visuals.weak_bg_fill
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect(
            rect,
            visuals.corner_radius,
            fill,
            visuals.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let color = if selected {
            ui.visuals().selection.stroke.color
        } else {
            visuals.fg_stroke.color
        };
        let icon_rect = Rect::from_center_size(
            pos2(rect.left() + pad.x + ICON / 2.0, rect.center().y),
            vec2(ICON, ICON),
        );
        paint_icon(ui.painter(), icon_rect, icon, color);
        if let Some(g) = galley {
            let pos = pos2(icon_rect.right() + 4.0, rect.center().y - g.size().y / 2.0);
            ui.painter().galley(pos, g, color);
        }
    }
    response
}

fn triangle(c: Pos2, half: f32, right: bool, color: Color32) -> Shape {
    let (tip, back) = if right { (half, -half) } else { (-half, half) };
    Shape::convex_polygon(
        vec![
            pos2(c.x + back, c.y - half),
            pos2(c.x + tip, c.y),
            pos2(c.x + back, c.y + half),
        ],
        color,
        Stroke::NONE,
    )
}

fn paint_icon(painter: &egui::Painter, r: Rect, icon: Icon, color: Color32) {
    let c = r.center();
    let h = r.height() / 2.0;
    let bar = |x: f32| Rect::from_min_max(pos2(x - 1.25, c.y - h * 0.8), pos2(x + 1.25, c.y + h * 0.8));
    let stroke = Stroke::new(1.6, color);
    match icon {
        Icon::Play => {
            painter.add(triangle(pos2(c.x + 1.0, c.y), h * 0.85, true, color));
        }
        Icon::Pause => {
            painter.rect_filled(bar(c.x - 3.0), 0.5, color);
            painter.rect_filled(bar(c.x + 3.0), 0.5, color);
        }
        Icon::StepBack => {
            painter.rect_filled(bar(c.x - h * 0.65), 0.5, color);
            painter.add(triangle(pos2(c.x + 1.5, c.y), h * 0.65, false, color));
        }
        Icon::StepForward => {
            painter.add(triangle(pos2(c.x - 1.5, c.y), h * 0.65, true, color));
            painter.rect_filled(bar(c.x + h * 0.65), 0.5, color);
        }
        Icon::SkipBack => {
            painter.add(triangle(pos2(c.x - h * 0.45, c.y), h * 0.55, false, color));
            painter.add(triangle(pos2(c.x + h * 0.45, c.y), h * 0.55, false, color));
        }
        Icon::SkipForward => {
            painter.add(triangle(pos2(c.x - h * 0.45, c.y), h * 0.55, true, color));
            painter.add(triangle(pos2(c.x + h * 0.45, c.y), h * 0.55, true, color));
        }
        Icon::Fullscreen | Icon::ExitFullscreen => {
            // Four corners, pointing out (enter) or in (leave).
            let k = h * 0.45;
            let out = icon == Icon::Fullscreen;
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = if out {
                    pos2(c.x + sx * h * 0.9, c.y + sy * h * 0.8)
                } else {
                    pos2(c.x + sx * h * 0.3, c.y + sy * h * 0.25)
                };
                let (dx, dy) = if out { (-sx * k, -sy * k) } else { (sx * k, sy * k) };
                painter.line(
                    vec![
                        pos2(corner.x + dx, corner.y),
                        corner,
                        pos2(corner.x, corner.y + dy),
                    ],
                    stroke,
                );
            }
        }
        Icon::SidePanel => {
            let frame = Rect::from_center_size(c, vec2(r.width(), r.height() * 0.8));
            painter.rect_stroke(frame, 1.5, stroke, egui::StrokeKind::Inside);
            let x = frame.right() - frame.width() * 0.33;
            painter.line_segment([pos2(x, frame.top()), pos2(x, frame.bottom())], stroke);
        }
        Icon::Present => {
            // A screen with a play triangle on it.
            let screen = Rect::from_center_size(c, vec2(r.width(), r.height() * 0.78));
            painter.rect_stroke(screen, 1.5, stroke, egui::StrokeKind::Inside);
            painter.add(triangle(pos2(c.x + 0.5, c.y), h * 0.38, true, color));
        }
        Icon::Speaker | Icon::Muted => {
            // A speaker: a box and a cone, then sound waves or a cross.
            let x0 = r.left() + 1.0;
            let body = Rect::from_min_max(pos2(x0, c.y - h * 0.3), pos2(x0 + h * 0.45, c.y + h * 0.3));
            painter.rect_filled(body, 0.5, color);
            let cone_end = x0 + h * 1.05;
            painter.add(Shape::convex_polygon(
                vec![
                    pos2(body.right() - 0.5, c.y - h * 0.3),
                    pos2(cone_end, c.y - h * 0.8),
                    pos2(cone_end, c.y + h * 0.8),
                    pos2(body.right() - 0.5, c.y + h * 0.3),
                ],
                color,
                Stroke::NONE,
            ));
            let right = r.right() - 0.5;
            if icon == Icon::Muted {
                let a = cone_end + 2.5;
                let k = (right - a) / 2.0;
                let m = pos2((a + right) / 2.0, c.y);
                painter.line_segment([pos2(m.x - k, m.y - k), pos2(m.x + k, m.y + k)], stroke);
                painter.line_segment([pos2(m.x - k, m.y + k), pos2(m.x + k, m.y - k)], stroke);
            } else {
                for radius in [h * 0.45, h * 0.85] {
                    let centre = pos2(cone_end - 1.0, c.y);
                    let arc: Vec<Pos2> = (-3..=3)
                        .map(|i| {
                            let a = i as f32 * 0.22;
                            pos2(centre.x + radius * a.cos(), centre.y + radius * a.sin())
                        })
                        .collect();
                    painter.add(Shape::line(arc, stroke));
                }
            }
        }
        Icon::Pen => {
            // A pencil, tip at the bottom left.
            let tip = pos2(r.left() + 1.0, r.bottom() - 1.0);
            let end = pos2(r.right() - 1.0, r.top() + 1.0);
            let dir = (end - tip).normalized();
            let side = dir.rot90() * 2.2;
            let neck = tip + dir * 4.0;
            painter.add(Shape::convex_polygon(
                vec![neck + side, end + side, end - side, neck - side],
                color,
                Stroke::NONE,
            ));
            painter.add(Shape::convex_polygon(
                vec![tip, neck - side, neck + side],
                color,
                Stroke::NONE,
            ));
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use svr_core::consts::FIRST_FRAME;

    /// Time stands still: only commands move the frame.
    struct Still;
    impl Clock for Still {
        fn now(&self) -> Duration {
            Duration::ZERO
        }
    }

    fn controller() -> PlaybackController<Still> {
        PlaybackController::new(Still, FIRST_FRAME, 5000)
    }

    #[test]
    fn skips_are_ten_seconds_and_clamped() {
        let mut pb = controller();
        pb.seek(1000);
        assert!(apply(&mut pb, TransportAction::SkipForward));
        assert_eq!(pb.frame(), 1600);
        apply(&mut pb, TransportAction::SkipBack);
        apply(&mut pb, TransportAction::SkipBack);
        assert_eq!(pb.frame(), 400);
        pb.seek(4800);
        apply(&mut pb, TransportAction::SkipForward);
        assert_eq!(pb.frame(), 5000);
        pb.seek(FIRST_FRAME + 30);
        apply(&mut pb, TransportAction::SkipBack);
        assert_eq!(pb.frame(), FIRST_FRAME);
    }

    #[test]
    fn skipping_keeps_playing_and_stepping_pauses() {
        let mut pb = controller();
        pb.seek(100);
        apply(&mut pb, TransportAction::TogglePlay);
        assert!(pb.is_playing());
        apply(&mut pb, TransportAction::SkipForward);
        assert!(pb.is_playing());
        apply(&mut pb, TransportAction::StepForward);
        assert!(!pb.is_playing());
        assert_eq!(pb.frame(), 701);
        apply(&mut pb, TransportAction::StepBack);
        apply(&mut pb, TransportAction::StepBack);
        assert_eq!(pb.frame(), 699);
        apply(&mut pb, TransportAction::TogglePlay);
        apply(&mut pb, TransportAction::TogglePlay);
        assert!(!pb.is_playing());
    }

    #[test]
    fn nudges_are_one_second_and_speed_keys_walk_the_presets() {
        let mut pb = controller();
        pb.seek(1000);
        apply(&mut pb, TransportAction::TogglePlay);
        apply(&mut pb, TransportAction::NudgeForward);
        assert_eq!(pb.frame(), 1060);
        apply(&mut pb, TransportAction::NudgeBack);
        apply(&mut pb, TransportAction::NudgeBack);
        assert_eq!(pb.frame(), 940);
        assert!(pb.is_playing(), "nudging keeps playing");
        apply(&mut pb, TransportAction::Slower);
        assert_eq!(pb.speed(), 0.75);
        apply(&mut pb, TransportAction::Faster);
        apply(&mut pb, TransportAction::Faster);
        assert_eq!(pb.speed(), 1.5);
        apply(&mut pb, for_command(CommandId::NormalSpeed).unwrap());
        assert_eq!(pb.speed(), 1.0);
    }

    #[test]
    fn viewer_commands_map_to_actions() {
        use crate::app::keybinds::COMMANDS;
        assert_eq!(
            for_command(CommandId::TogglePlay),
            Some(TransportAction::TogglePlay)
        );
        assert_eq!(
            for_command(CommandId::Back),
            Some(TransportAction::LeaveFullscreen)
        );
        assert_eq!(
            for_command(CommandId::Fullscreen),
            Some(TransportAction::ToggleFullscreen)
        );
        assert_eq!(for_command(CommandId::AddMarker), None, "not built yet");
        assert_eq!(for_command(CommandId::Shortcuts), None, "handled by the app");
        // Every playback command that's available does something in the viewer.
        for d in COMMANDS {
            if d.group == crate::app::keybinds::commands::Group::Playback {
                assert!(for_command(d.cmd).is_some(), "{}", d.id);
            }
        }
    }

    #[test]
    fn tooltips_show_the_current_key() {
        let keys = Keymap::defaults();
        assert_eq!(tip(&keys, "Play", CommandId::TogglePlay), "Play (Space)");
        assert_eq!(tip(&keys, "Side panel", CommandId::SidePanel), "Side panel");
        assert_eq!(speed_tip(&keys), "Playback speed (slower [, faster ], 1× \\)");
    }

    #[test]
    fn speed_and_seek() {
        let mut pb = controller();
        apply(&mut pb, TransportAction::SetSpeed(0.25));
        assert_eq!(pb.speed(), 0.25);
        apply(&mut pb, TransportAction::Seek(-10_000));
        assert_eq!(pb.frame(), FIRST_FRAME);
        apply(&mut pb, TransportAction::Seek(321));
        assert_eq!(pb.frame(), 321);
    }

    /// Draw the bar once with `events`, at frame `time`; what it asked for.
    fn bar_frame(
        ctx: &egui::Context,
        state: &BarState,
        time: f64,
        events: Vec<egui::Event>,
    ) -> Vec<TransportAction> {
        let raw = egui::RawInput {
            time: Some(time),
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 200.0))),
            events,
            ..Default::default()
        };
        let mut actions = Vec::new();
        let mut out = ctx.run_ui(raw, |ui| {
            actions = bar(ui, Id::unique("tab"), Some(state), &Keymap::defaults());
        });
        out.textures_delta.clear();
        actions
    }

    /// Click at `pos`, changing `state` as the tab would; what the bar asked for.
    fn click(ctx: &egui::Context, state: &mut BarState, time: &mut f64, pos: Pos2) -> Vec<TransportAction> {
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut actions = Vec::new();
        for events in [
            vec![egui::Event::PointerMoved(pos)],
            vec![press(true)],
            vec![press(false)],
            vec![egui::Event::PointerGone],
        ] {
            *time += 1.0 / 60.0;
            let new = bar_frame(ctx, state, *time, events);
            for &a in &new {
                state.sound = state.sound.and_then(|s| s.after(a));
            }
            actions.extend(new);
        }
        // Apart enough that the next click isn't a double click.
        *time += 1.0;
        actions
    }

    #[test]
    fn the_hq_video_has_a_mute_button_and_a_volume_slider() {
        let ctx = egui::Context::default();
        let tab = Id::unique("tab");
        let mut state = BarState {
            frame: 0,
            first_frame: FIRST_FRAME,
            last_frame: 5000,
            playing: false,
            speed: 1.0,
            side_panel: true,
            fullscreen: false,
            draw_mode: false,
            presenting: false,
            sound: None,
            view: SourceKind::TwoD,
            view_problems: Default::default(),
            video_progress: None,
        };
        let mute = button_id(tab, TransportAction::ToggleMute);
        let mut time = 0.0;
        for _ in 0..3 {
            time += 1.0;
            bar_frame(&ctx, &state, time, Vec::new());
        }
        assert!(ctx.read_response(mute).is_none(), "no sound without the video");

        state.sound = Some(Sound {
            volume: 80,
            muted: false,
        });
        for _ in 0..3 {
            time += 1.0;
            bar_frame(&ctx, &state, time, Vec::new());
        }
        let button = ctx
            .read_response(mute)
            .expect("a mute button with the video")
            .rect;
        assert_eq!(
            click(&ctx, &mut state, &mut time, button.center()),
            vec![TransportAction::ToggleMute]
        );
        assert!(state.sound.is_some_and(|s| s.muted));

        // The slider follows the button (70 px): a click a quarter along sets about 25 % and
        // unmutes.
        let quarter = pos2(button.right() + 4.0 + 70.0 / 4.0, button.center().y);
        let actions = click(&ctx, &mut state, &mut time, quarter);
        assert!(
            matches!(actions.as_slice(), [TransportAction::SetVolume(v)] if (15..=35).contains(v)),
            "{actions:?}"
        );
        assert!(state.sound.is_some_and(|s| !s.muted));
    }

    #[test]
    fn window_actions_are_left_to_the_tab() {
        let mut pb = controller();
        for a in [
            TransportAction::ToggleSidePanel,
            TransportAction::ToggleFullscreen,
            TransportAction::LeaveFullscreen,
            TransportAction::ToggleMute,
            TransportAction::SetVolume(30),
        ] {
            assert!(!apply(&mut pb, a));
        }
        assert_eq!(pb.frame(), FIRST_FRAME);
    }

    #[test]
    fn speed_labels() {
        assert_eq!(speed_label(1.0), "1×");
        assert_eq!(speed_label(0.25), "0.25×");
        assert_eq!(speed_label(1.5), "1.5×");
    }
}
