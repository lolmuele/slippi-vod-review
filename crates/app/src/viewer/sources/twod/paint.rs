//! Painting one frame with egui's `Painter`: stage, items, players (shapes, no character art),
//! and a HUD. Everything here is a function of the frame, so seeking costs the same as playing.

use super::camera::{CameraMode, Transform, view_at};
use super::frames::{GameFrames, Hurtbox, PlayerState, PlayerTrack};
use super::stages::Stage;
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::melee;

/// What the 2D view shows; toggled from the viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TwoDOptions {
    pub camera: CameraMode,
    pub show_hud: bool,
    /// Action-state name under each player.
    pub show_action_names: bool,
    pub show_items: bool,
}

impl Default for TwoDOptions {
    fn default() -> Self {
        Self {
            camera: CameraMode::Fixed,
            show_hud: true,
            show_action_names: false,
            show_items: true,
        }
    }
}

const BACKGROUND: Color32 = Color32::from_rgb(0x15, 0x17, 0x1c);
const STAGE_FILL: Color32 = Color32::from_rgb(0x2b, 0x30, 0x3b);
const SURFACE: Color32 = Color32::from_rgb(0xc8, 0xcd, 0xd6);
const BLAST_LINE: Color32 = Color32::from_rgb(0x4a, 0x2a, 0x2a);
const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe8, 0xec);
const DIM_TEXT: Color32 = Color32::from_rgb(0x9a, 0xa0, 0xab);
/// Height of the HUD band at the bottom (percent, stocks, names).
/// The HUD band under the world, as a share of the view's height. A share, not a fixed size,
/// so the world fills the same part of the view at every size: drawings are stored relative to
/// the view and must stay on the stage when the window is resized or presented fullscreen.
const HUD_SHARE: f32 = 0.12;
/// The view height at which the HUD is drawn at its base size; it scales with the view.
const HUD_BASE_HEIGHT: f32 = 550.0;

/// Port colours as in Melee's HUD (P1 red, P2 blue, P3 yellow, P4 green).
pub fn port_color(port: u8) -> Color32 {
    match port {
        0 => Color32::from_rgb(0xe8, 0x4f, 0x4f),
        1 => Color32::from_rgb(0x4f, 0x80, 0xe8),
        2 => Color32::from_rgb(0xe8, 0xc5, 0x4f),
        3 => Color32::from_rgb(0x4f, 0xb8, 0x64),
        _ => Color32::GRAY,
    }
}

/// Rough standing height of each character (external id), in world units. Only for the shape's
/// size; the replay has no hurtbox or ECB data.
fn body_height(character: u8) -> f32 {
    const H: [f32; 26] = [
        17.0, 18.0, 13.0, 12.0, 9.0, 19.0, 16.0, 14.0, 13.0, 16.0, 17.0, 11.0, 15.0, 9.0, 10.0, 9.0, 17.0,
        14.0, 16.0, 14.0, 14.0, 12.0, 13.0, 15.0, 8.0, 18.0,
    ];
    H.get(usize::from(character)).copied().unwrap_or(14.0)
}

/// How a player's shape is drawn for an action state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pose {
    Hidden,
    Standing,
    Crouching,
    Lying,
    Shielding,
}

pub fn pose(state: u16) -> Pose {
    match state {
        0..=10 => Pose::Hidden,
        39..=41 => Pose::Crouching,
        183..=185 | 191..=193 | 207 | 208 => Pose::Lying,
        178..=182 => Pose::Shielding,
        _ => Pose::Standing,
    }
}

/// Short label for an action state: its name, or the raw id for character-specific ones.
pub fn action_label(state: u16) -> String {
    melee::action_state_name(state).map_or_else(|| format!("special {state}"), str::to_string)
}

fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

fn lighten(c: Color32, t: f32) -> Color32 {
    let l = |v: u8| (f32::from(v) + (255.0 - f32::from(v)) * t) as u8;
    Color32::from_rgb(l(c.r()), l(c.g()), l(c.b()))
}

/// Paint `frame` into `rect`.
pub fn paint(
    painter: &Painter,
    rect: Rect,
    game: &GameFrames,
    stage: &Stage,
    frame: Frame,
    opts: &TwoDOptions,
) {
    let painter = painter.with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, BACKGROUND);
    let t = Transform::new(
        view_at(opts.camera, game, stage, frame),
        world_rect(rect, opts.show_hud),
    );

    paint_stage(&painter, &t, game, stage, frame);
    if opts.show_items {
        for item in game.items(frame) {
            let color = item
                .owner
                .map_or(Color32::LIGHT_GRAY, |p| lighten(port_color(p), 0.3));
            painter.circle(
                t.to_screen(item.x, item.y),
                t.len(1.6).max(2.5),
                color,
                Stroke::new(1.0, BACKGROUND),
            );
        }
    }
    let i = game.index(frame);
    // Followers (Nana) behind, then players in port order.
    for track in game
        .players
        .iter()
        .filter(|t| t.follower)
        .chain(game.players.iter().filter(|t| !t.follower))
    {
        if let Some(s) = track.at(i) {
            paint_player(&painter, &t, track, s, opts);
        }
    }
    if opts.show_hud {
        paint_hud(&painter, rect, game, frame);
    }
    if !stage.known {
        painter.text(
            rect.right_top() + vec2(-8.0, 8.0),
            Align2::RIGHT_TOP,
            format!("{}: no stage geometry", stage.name),
            FontId::proportional(12.0),
            DIM_TEXT,
        );
    }
}

/// Where the world is drawn in the view `rect`: above the HUD band, so the HUD never covers a
/// player.
fn world_rect(rect: Rect, show_hud: bool) -> Rect {
    let mut world = rect;
    if show_hud {
        world.max.y -= rect.height() * HUD_SHARE;
    }
    world
}

fn paint_stage(painter: &Painter, t: &Transform, game: &GameFrames, stage: &Stage, frame: Frame) {
    let bz = &stage.blast;
    let blast = Rect::from_two_pos(t.to_screen(bz.left, bz.top), t.to_screen(bz.right, bz.bottom));
    painter.rect_stroke(blast, 0.0, Stroke::new(1.0, BLAST_LINE), StrokeKind::Middle);
    if !stage.known {
        return;
    }
    let m = &stage.main;
    let (l, r, y) = (m.left, m.right, m.y);
    let body = vec![
        t.to_screen(l, y),
        t.to_screen(r, y),
        t.to_screen(r, y - 4.0),
        t.to_screen(r * 0.7, y - stage.depth),
        t.to_screen(l * 0.7, y - stage.depth),
        t.to_screen(l, y - 4.0),
    ];
    painter.add(Shape::convex_polygon(body, STAGE_FILL, Stroke::NONE));
    let surface = Stroke::new(t.len(0.8).clamp(1.5, 3.0), SURFACE);
    if stage.edge_rise > 0.0 {
        let rise = y + stage.edge_rise;
        let pts = vec![
            t.to_screen(l, rise),
            t.to_screen(l * 0.8, y),
            t.to_screen(r * 0.8, y),
            t.to_screen(r, rise),
        ];
        painter.add(Shape::line(pts, surface));
    } else {
        painter.line_segment([t.to_screen(l, y), t.to_screen(r, y)], surface);
    }
    // Ledges.
    let ledge = t.len(1.5).max(3.0);
    for x in [l, r] {
        painter.circle_filled(t.to_screen(x, y + stage.edge_rise), ledge * 0.5, SURFACE);
    }
    let platform = Stroke::new(t.len(1.0).clamp(2.0, 4.0), SURFACE);
    for p in &stage.platforms {
        painter.line_segment([t.to_screen(p.left, p.y), t.to_screen(p.right, p.y)], platform);
    }
    if let (Some(fod), Some(heights)) = (&stage.fod_platforms, game.fod_platforms(frame)) {
        for (k, &(_, left, right)) in fod.iter().enumerate() {
            let py = heights[k];
            // Lowered all the way, the platforms sink into the stage.
            if py > y + 1.0 {
                painter.line_segment([t.to_screen(left, py), t.to_screen(right, py)], platform);
            }
        }
    }
}

fn paint_player(painter: &Painter, t: &Transform, track: &PlayerTrack, s: &PlayerState, opts: &TwoDOptions) {
    let pose = pose(s.state);
    if pose == Pose::Hidden {
        return;
    }
    let base = port_color(track.port);
    let color = if track.follower { lighten(base, 0.35) } else { base };
    let h = body_height(s.character);
    let (w, hh) = match pose {
        Pose::Crouching => (h * 0.6, h * 0.6),
        Pose::Lying => (h * 1.1, h * 0.35),
        _ => (h * 0.55, h),
    };
    let feet = t.to_screen(s.x, s.y);
    // Off screen: an arrow at the edge pointing at the player.
    if !t.view.contains(s.x, s.y + hh / 2.0) {
        paint_offscreen(painter, t, track, s, color);
        return;
    }
    let center = t.to_screen(s.x, s.y + hh / 2.0);
    let radius = vec2(t.len(w / 2.0).max(3.0), t.len(hh / 2.0).max(3.0));
    let fill = match s.hurtbox {
        Hurtbox::Vulnerable => color,
        Hurtbox::Invulnerable | Hurtbox::Intangible => with_alpha(lighten(color, 0.6), 150),
    };
    painter.add(Shape::ellipse_filled(center, radius, fill));
    let outline = if s.hitlag > 0.0 {
        Stroke::new(2.5, Color32::WHITE)
    } else if s.hurtbox != Hurtbox::Vulnerable {
        Stroke::new(1.5, Color32::from_rgb(0xdd, 0xf4, 0xff))
    } else {
        Stroke::new(1.0, lighten(color, 0.5))
    };
    painter.add(Shape::ellipse_stroke(center, radius, outline));

    // Facing: a small nose at eye height.
    let eye_y = s.y + hh * 0.7;
    let tip = t.to_screen(s.x + s.facing * (w / 2.0 + h * 0.25), eye_y);
    let back = s.x + s.facing * (w / 2.0 - h * 0.05);
    let nose = vec![
        t.to_screen(back, eye_y + h * 0.12),
        tip,
        t.to_screen(back, eye_y - h * 0.12),
    ];
    painter.add(Shape::convex_polygon(nose, lighten(color, 0.6), Stroke::NONE));

    if pose == Pose::Shielding {
        let health = (s.shield / 60.0).clamp(0.0, 1.0);
        let r = t.len(h * 0.6 * (0.35 + 0.65 * health));
        let shield_center = t.to_screen(s.x, s.y + h / 2.0);
        painter.circle(
            shield_center,
            r,
            with_alpha(color, 70),
            Stroke::new(1.5, with_alpha(lighten(color, 0.4), 200)),
        );
    }

    let label = if track.follower {
        "Nana".to_string()
    } else {
        format!("P{}", track.port + 1)
    };
    let top = t.to_screen(s.x, s.y + hh);
    painter.text(
        top - vec2(0.0, 3.0),
        Align2::CENTER_BOTTOM,
        label,
        FontId::proportional(12.0),
        color,
    );
    if opts.show_action_names {
        painter.text(
            feet + vec2(0.0, 3.0),
            Align2::CENTER_TOP,
            action_label(s.state),
            FontId::proportional(11.0),
            TEXT,
        );
    }
}

fn paint_offscreen(painter: &Painter, t: &Transform, track: &PlayerTrack, s: &PlayerState, color: Color32) {
    let r = t.screen.shrink(14.0);
    let c = r.center();
    let target = t.to_screen(s.x, s.y);
    let d = target - c;
    if d.length() < 1.0 || r.width() <= 0.0 || r.height() <= 0.0 {
        return;
    }
    // Where the ray from the centre to the player leaves the screen.
    let k = (r.width() / 2.0 / d.x.abs()).min(r.height() / 2.0 / d.y.abs());
    let at = c + d * k;
    let dir = d.normalized();
    let side = vec2(-dir.y, dir.x);
    let arrow = vec![
        at + dir * 10.0,
        at - dir * 6.0 + side * 7.0,
        at - dir * 6.0 - side * 7.0,
    ];
    painter.add(Shape::convex_polygon(arrow, color, Stroke::new(1.0, BACKGROUND)));
    if !track.follower {
        painter.text(
            at - dir * 14.0,
            Align2::CENTER_CENTER,
            format!("P{}", track.port + 1),
            FontId::proportional(11.0),
            color,
        );
    }
}

/// The HUD: time and frame at the top left, each player's percent, stocks and name at the bottom
/// (the 3D view draws it too).
pub(crate) fn paint_hud(painter: &Painter, rect: Rect, game: &GameFrames, frame: Frame) {
    // Sized with the view, like the game's own HUD; readable when small, not huge when large.
    let k = (rect.height() / HUD_BASE_HEIGHT).clamp(0.7, 2.5);
    painter.text(
        rect.left_top() + vec2(8.0, 6.0) * k,
        Align2::LEFT_TOP,
        format!("{}   frame {frame}", format_frame_time(frame)),
        FontId::monospace(13.0 * k),
        TEXT,
    );
    let i = game.index(frame);
    let players: Vec<(&PlayerTrack, &PlayerState)> = game
        .players
        .iter()
        .filter(|t| !t.follower)
        .filter_map(|t| t.at(i).map(|s| (t, s)))
        .collect();
    if players.is_empty() {
        return;
    }
    let slot = (rect.width() / players.len() as f32).min(220.0 * k);
    let total = slot * players.len() as f32;
    let y = rect.bottom() - 12.0 * k;
    for (n, (track, s)) in players.iter().enumerate() {
        let x = rect.center().x - total / 2.0 + slot * (n as f32 + 0.5);
        let color = port_color(track.port);
        let name = melee::character_short_name(s.character);
        let who = match &track.name {
            Some(n) => format!("P{} {n} ({name})", track.port + 1),
            None if track.cpu => format!("P{} CPU ({name})", track.port + 1),
            None => format!("P{} {name}", track.port + 1),
        };
        painter.text(
            pos2(x, y),
            Align2::CENTER_BOTTOM,
            who,
            FontId::proportional(12.0 * k),
            color,
        );
        painter.text(
            pos2(x, y - 16.0 * k),
            Align2::CENTER_BOTTOM,
            format!("{:.0}%", s.percent.floor()),
            FontId::proportional(24.0 * k),
            TEXT,
        );
        // Stocks as dots.
        let stocks = usize::from(s.stocks.min(9));
        let dot = 4.0 * k;
        let x0 = x - (stocks as f32 - 1.0) * (dot * 2.5) / 2.0;
        for d in 0..stocks {
            painter.circle_filled(Pos2::new(x0 + d as f32 * dot * 2.5, y - 48.0 * k), dot, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_world_fills_the_same_part_of_the_view_at_every_size() {
        // Drawings are stored relative to the view: a stage point must stay at the same relative
        // place when the view grows (window resized, presentation, fullscreen).
        let view = super::super::camera::View::from_box((-200.0, 200.0, -100.0, 120.0));
        let relative = |size: f32| {
            let rect = Rect::from_min_size(pos2(13.0, 40.0), vec2(size * 16.0 / 9.0, size));
            let t = Transform::new(view, world_rect(rect, true));
            let p = t.to_screen(68.4, 0.0); // FD's right ledge
            (
                (p.x - rect.left()) / rect.width(),
                (p.y - rect.top()) / rect.height(),
            )
        };
        let small = relative(300.0);
        for size in [405.0, 560.0, 1080.0] {
            let other = relative(size);
            assert!(
                (other.0 - small.0).abs() < 1e-4 && (other.1 - small.1).abs() < 1e-4,
                "{size}: {other:?} vs {small:?}"
            );
        }
    }

    #[test]
    fn poses() {
        assert_eq!(pose(0), Pose::Hidden);
        assert_eq!(pose(10), Pose::Hidden);
        assert_eq!(pose(14), Pose::Standing);
        assert_eq!(pose(40), Pose::Crouching);
        assert_eq!(pose(179), Pose::Shielding);
        assert_eq!(pose(183), Pose::Lying);
        assert_eq!(pose(186), Pose::Standing);
        assert_eq!(pose(253), Pose::Standing);
    }

    #[test]
    fn labels_and_sizes() {
        assert_eq!(action_label(253), "Ledge hang");
        assert_eq!(action_label(350), "special 350");
        assert!(body_height(15) < body_height(0), "Puff is smaller than Falcon");
        assert_eq!(body_height(200), 14.0);
        assert_ne!(port_color(0), port_color(1));
    }
}
