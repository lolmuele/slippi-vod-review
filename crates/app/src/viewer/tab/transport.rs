//! The transport bar under the viewport: skip, step, play/pause, speed, the frame/time display,
//! and the side-panel and fullscreen toggles.
//!
//! Widgets only report [`TransportAction`]s; [`apply`] turns them into playback commands, so
//! buttons, the viewport and (in 2.4) keybindings all go through the same code.

use crate::viewer::playback::{Clock, PlaybackController};
use eframe::egui::{
    self, Align, Color32, FontId, Id, Layout, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, pos2, vec2,
};
use svr_core::Frame;
use svr_core::consts::{SKIP_LARGE, SPEED_PRESETS, format_frame_time};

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
    SetSpeed(f32),
    Seek(Frame),
    ToggleSidePanel,
    ToggleFullscreen,
    LeaveFullscreen,
}

/// The playback part of an action. Returns `false` for actions the tab handles itself
/// (side panel, fullscreen).
pub fn apply<C: Clock>(pb: &mut PlaybackController<C>, action: TransportAction) -> bool {
    use TransportAction::*;
    match action {
        SkipBack => pb.seek(pb.frame().saturating_sub(SKIP_LARGE)),
        StepBack => pb.step(-1),
        TogglePlay => pb.toggle(),
        StepForward => pb.step(1),
        SkipForward => pb.seek(pb.frame().saturating_add(SKIP_LARGE)),
        SetSpeed(s) => pb.set_speed(s),
        Seek(f) => pb.seek(f),
        ToggleSidePanel | ToggleFullscreen | LeaveFullscreen => return false,
    }
    true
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
}

/// Draw the bar and return what was clicked. With `state == None` (replay still loading or
/// unreadable) the playback controls are disabled.
pub fn bar(ui: &mut Ui, tab: Id, state: Option<&BarState>) -> Vec<TransportAction> {
    let mut actions = Vec::new();
    let s = state.unwrap_or(&BarState {
        frame: svr_core::consts::FIRST_FRAME,
        first_frame: svr_core::consts::FIRST_FRAME,
        last_frame: svr_core::consts::FIRST_FRAME,
        playing: false,
        speed: 1.0,
        side_panel: false,
        fullscreen: false,
    });
    let ready = state.is_some();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_enabled_ui(ready, |ui| {
            use TransportAction::*;
            let mut button = |ui: &mut Ui, action, icon, text: Option<&str>, tip: &str| {
                if icon_button(ui, button_id(tab, action), icon, text)
                    .on_hover_text(tip)
                    .clicked()
                {
                    actions.push(action);
                }
            };
            button(ui, SkipBack, Icon::SkipBack, Some("10 s"), "Back 10 seconds");
            button(ui, StepBack, Icon::StepBack, None, "Previous frame (,)");
            let (icon, tip) = if s.playing {
                (Icon::Pause, "Pause (Space)")
            } else {
                (Icon::Play, "Play (Space)")
            };
            button(ui, TogglePlay, icon, None, tip);
            button(ui, StepForward, Icon::StepForward, None, "Next frame (.)");
            button(
                ui,
                SkipForward,
                Icon::SkipForward,
                Some("10 s"),
                "Forward 10 seconds",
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
                .on_hover_text("Playback speed");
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
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            use TransportAction::*;
            let (icon, tip) = if s.fullscreen {
                (Icon::ExitFullscreen, "Leave fullscreen (Esc)")
            } else {
                (Icon::Fullscreen, "Fullscreen (or double-click the view)")
            };
            if icon_button(ui, button_id(tab, ToggleFullscreen), icon, None)
                .on_hover_text(tip)
                .clicked()
            {
                actions.push(ToggleFullscreen);
            }
            if !s.fullscreen {
                let tip = if s.side_panel {
                    "Hide the side panel"
                } else {
                    "Show the side panel (replay, display, markers, layers, events)"
                };
                let r = icon_button(ui, button_id(tab, ToggleSidePanel), Icon::SidePanel, None);
                if r.on_hover_text(tip).clicked() {
                    actions.push(ToggleSidePanel);
                }
            }
        });
    });
    actions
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
}

const ICON: f32 = 14.0;

/// A frameless button with a painted icon and optional text after it.
fn icon_button(ui: &mut Ui, id: Id, icon: Icon, text: Option<&str>) -> Response {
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
        let fill = if response.hovered() || response.has_focus() {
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
        let color = visuals.fg_stroke.color;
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
    };
}

/// The seek bar in the timeline's place until the timeline (2.5) replaces it.
pub fn scrubber(ui: &mut Ui, tab: Id, state: Option<&BarState>) -> Option<TransportAction> {
    let s = state?;
    let mut frame = s.frame;
    ui.spacing_mut().slider_width = ui.available_width();
    let slider = egui::Slider::new(&mut frame, s.first_frame..=s.last_frame).show_value(false);
    let r = ui.push_id(tab.with("scrubber"), |ui| ui.add(slider)).inner;
    // egui's slider ignores a click whose press and release arrive in the same UI pass (a quick
    // tap; it reports neither a click nor a pointer position then). Seek to the tapped spot,
    // using the slider's rail (inset by its handle).
    let tapped = ui.input(|i| i.pointer.primary_pressed() && i.pointer.primary_released());
    if frame == s.frame
        && tapped
        && r.hovered()
        && let Some(pos) = r.hover_pos()
    {
        let inset = r.rect.height() / 2.5;
        frame = frame_at(
            pos.x,
            r.rect.left() + inset,
            r.rect.right() - inset,
            s.first_frame,
            s.last_frame,
        );
    }
    r.on_hover_text(format!("{} (frame {})", format_frame_time(s.frame), s.frame));
    (frame != s.frame).then_some(TransportAction::Seek(frame))
}

/// The frame under `x` on a rail from `left` (first frame) to `right` (last frame), clamped.
pub fn frame_at(x: f32, left: f32, right: f32, first: Frame, last: Frame) -> Frame {
    if right <= left || last <= first {
        return first;
    }
    let t = f64::from(((x - left) / (right - left)).clamp(0.0, 1.0));
    let span = f64::from(last) - f64::from(first);
    (f64::from(first) + (t * span).round()) as Frame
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
    fn speed_and_seek() {
        let mut pb = controller();
        apply(&mut pb, TransportAction::SetSpeed(0.25));
        assert_eq!(pb.speed(), 0.25);
        apply(&mut pb, TransportAction::Seek(-10_000));
        assert_eq!(pb.frame(), FIRST_FRAME);
        apply(&mut pb, TransportAction::Seek(321));
        assert_eq!(pb.frame(), 321);
    }

    #[test]
    fn window_actions_are_left_to_the_tab() {
        let mut pb = controller();
        for a in [
            TransportAction::ToggleSidePanel,
            TransportAction::ToggleFullscreen,
            TransportAction::LeaveFullscreen,
        ] {
            assert!(!apply(&mut pb, a));
        }
        assert_eq!(pb.frame(), FIRST_FRAME);
    }

    #[test]
    fn rail_positions_map_to_frames() {
        assert_eq!(frame_at(10.0, 10.0, 110.0, -123, 877), -123);
        assert_eq!(frame_at(110.0, 10.0, 110.0, -123, 877), 877);
        assert_eq!(frame_at(60.0, 10.0, 110.0, -123, 877), 377);
        assert_eq!(frame_at(-50.0, 10.0, 110.0, -123, 877), -123);
        assert_eq!(frame_at(500.0, 10.0, 110.0, -123, 877), 877);
        assert_eq!(frame_at(50.0, 10.0, 10.0, -123, 877), -123, "empty rail");
        assert_eq!(frame_at(50.0, 10.0, 110.0, 5, 5), 5, "one-frame replay");
    }

    /// A quick tap (press and release in one UI pass) on the scrubber seeks there.
    #[test]
    fn scrubber_seeks_on_a_quick_tap() {
        use egui::{Event, Modifiers, PointerButton, RawInput};
        let ctx = egui::Context::default();
        let state = BarState {
            frame: FIRST_FRAME,
            first_frame: FIRST_FRAME,
            last_frame: 877,
            playing: false,
            speed: 1.0,
            side_panel: false,
            fullscreen: false,
        };
        let run = |events: Vec<Event>| {
            let (mut action, mut rect) = (None, Rect::NOTHING);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 100.0))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                action = scrubber(ui, Id::unique("tab"), Some(&state));
                rect = ui.min_rect();
            });
            out.textures_delta.clear();
            (action, rect)
        };
        let (none, rect) = run(Vec::new());
        assert_eq!(none, None);
        let mid = rect.center();
        run(vec![Event::PointerMoved(mid)]);
        let button = |pressed| Event::PointerButton {
            pos: mid,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let (action, _) = run(vec![button(true), button(false)]);
        let Some(TransportAction::Seek(f)) = action else {
            panic!("no seek: {action:?}");
        };
        assert!((f - 377).abs() <= 2, "seeked to {f}");
    }

    #[test]
    fn speed_labels() {
        assert_eq!(speed_label(1.0), "1×");
        assert_eq!(speed_label(0.25), "0.25×");
        assert_eq!(speed_label(1.5), "1.5×");
    }
}
