//! Cameras for the 2D renderer: which part of the world is shown, and the world → screen
//! transform. Pure functions of the frame, so seeking anywhere gives the same picture as
//! playing up to it (no camera state carried between frames).

use super::frames::GameFrames;
use super::stages::Stage;
use eframe::egui::{Pos2, Rect, pos2};
use svr_core::Frame;

/// A rectangle of the world (Melee units, y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub cx: f32,
    pub cy: f32,
    pub half_w: f32,
    pub half_h: f32,
}

impl View {
    pub fn from_box((left, right, bottom, top): (f32, f32, f32, f32)) -> Self {
        Self {
            cx: (left + right) / 2.0,
            cy: (bottom + top) / 2.0,
            half_w: ((right - left) / 2.0).abs(),
            half_h: ((top - bottom) / 2.0).abs(),
        }
    }

    /// Grow the view (never shrink it) to the aspect ratio `width / height`.
    pub fn fit_aspect(self, aspect: f32) -> Self {
        if !(aspect.is_finite() && aspect > 0.0) || self.half_h <= 0.0 {
            return self;
        }
        if self.half_w / self.half_h < aspect {
            Self {
                half_w: self.half_h * aspect,
                ..self
            }
        } else {
            Self {
                half_h: self.half_w / aspect,
                ..self
            }
        }
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        (x - self.cx).abs() <= self.half_w && (y - self.cy).abs() <= self.half_h
    }
}

/// Maps world coordinates into a screen rectangle (uniform scale, y flipped).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub view: View,
    pub screen: Rect,
    /// Screen points per world unit.
    pub scale: f32,
}

impl Transform {
    /// Show `view` in `screen`, growing the view to the screen's aspect ratio.
    pub fn new(view: View, screen: Rect) -> Self {
        let view = view.fit_aspect(screen.width() / screen.height());
        let scale = if view.half_w > 0.0 {
            screen.width() / (2.0 * view.half_w)
        } else {
            1.0
        };
        Self { view, screen, scale }
    }

    pub fn to_screen(self, x: f32, y: f32) -> Pos2 {
        let c = self.screen.center();
        pos2(
            c.x + (x - self.view.cx) * self.scale,
            c.y - (y - self.view.cy) * self.scale,
        )
    }

    /// A world length in screen points.
    pub fn len(self, world: f32) -> f32 {
        world * self.scale
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CameraMode {
    /// Frames the whole stage (and its surroundings); never moves.
    #[default]
    Fixed,
    /// Follows the players, smoothed over the last [`FOLLOW_WINDOW`] frames.
    Follow,
}

/// Frames averaged by the follow camera (a third of a second).
pub const FOLLOW_WINDOW: i32 = 20;
/// Smallest follow view, as half extents (world units).
const FOLLOW_MIN_HALF: (f32, f32) = (70.0, 40.0);
/// Room around the players in the follow view (sides, below, above; characters stand on `y`).
const FOLLOW_PAD: (f32, f32, f32) = (30.0, 20.0, 40.0);

/// Whether a player is in play (not in a death or respawn state, inside the blast zones).
fn in_play(stage: &Stage, s: &super::frames::PlayerState) -> bool {
    s.state > 10
        && s.x > stage.blast.left
        && s.x < stage.blast.right
        && s.y > stage.blast.bottom
        && s.y < stage.blast.top
}

/// The view for `frame` in `mode`.
pub fn view_at(mode: CameraMode, game: &GameFrames, stage: &Stage, frame: Frame) -> View {
    let fixed = View::from_box(stage.camera_box());
    match mode {
        CameraMode::Fixed => fixed,
        CameraMode::Follow => follow(game, stage, frame).unwrap_or(fixed),
    }
}

fn follow(game: &GameFrames, stage: &Stage, frame: Frame) -> Option<View> {
    let mut sum = [0.0f32; 4];
    let mut n = 0.0f32;
    let from = (frame - FOLLOW_WINDOW + 1).max(game.first);
    for f in from..=frame.min(game.last) {
        let i = game.index(f);
        let mut bb: Option<[f32; 4]> = None;
        for s in game
            .players
            .iter()
            .filter_map(|t| t.at(i))
            .filter(|s| in_play(stage, s))
        {
            let b = bb.get_or_insert([s.x, s.x, s.y, s.y]);
            *b = [b[0].min(s.x), b[1].max(s.x), b[2].min(s.y), b[3].max(s.y)];
        }
        if let Some(b) = bb {
            for k in 0..4 {
                sum[k] += b[k];
            }
            n += 1.0;
        }
    }
    if n == 0.0 {
        return None;
    }
    let [l, r, b, t] = sum.map(|v| v / n);
    let mut v = View::from_box((
        l - FOLLOW_PAD.0,
        r + FOLLOW_PAD.0,
        b - FOLLOW_PAD.1,
        t + FOLLOW_PAD.2,
    ));
    v.half_w = v.half_w.max(FOLLOW_MIN_HALF.0);
    v.half_h = v.half_h.max(FOLLOW_MIN_HALF.1);
    // Keep the view inside the blast zones where it fits.
    let bz = &stage.blast;
    let clamp = |c: f32, half: f32, lo: f32, hi: f32| {
        if hi - lo <= 2.0 * half {
            (lo + hi) / 2.0
        } else {
            c.clamp(lo + half, hi - half)
        }
    };
    v.cx = clamp(v.cx, v.half_w, bz.left, bz.right);
    v.cy = clamp(v.cy, v.half_h, bz.bottom, bz.top);
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::super::stages::stage;
    use super::*;
    use eframe::egui::vec2;

    #[test]
    fn transform_maps_the_view_into_the_screen() {
        let screen = Rect::from_min_size(pos2(10.0, 20.0), vec2(200.0, 100.0));
        let t = Transform::new(View::from_box((-50.0, 50.0, -25.0, 25.0)), screen);
        assert_eq!(t.scale, 2.0);
        assert_eq!(t.to_screen(0.0, 0.0), screen.center());
        // y is up in the world, down on screen.
        assert_eq!(t.to_screen(-50.0, 25.0), screen.min);
        assert_eq!(t.to_screen(50.0, -25.0), screen.max);
        assert_eq!(t.len(3.0), 6.0);
    }

    #[test]
    fn aspect_fitting_only_grows_the_view() {
        let v = View::from_box((-100.0, 100.0, -50.0, 50.0));
        let tall = v.fit_aspect(1.0);
        assert_eq!((tall.half_w, tall.half_h), (100.0, 100.0));
        let wide = v.fit_aspect(4.0);
        assert_eq!((wide.half_w, wide.half_h), (200.0, 50.0));
        assert_eq!(v.fit_aspect(f32::NAN), v);
        // A tall screen letterboxes vertically: the whole view is still visible.
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 400.0));
        let t = Transform::new(v, screen);
        assert!(t.to_screen(-100.0, 0.0).x >= -0.001 && t.to_screen(100.0, 0.0).x <= 100.001);
    }

    fn fixture(name: &str) -> GameFrames {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name);
        GameFrames::from_replay(&svr_replay::read_frames(&p).unwrap()).unwrap()
    }

    #[test]
    fn follow_camera_keeps_players_in_view_and_is_deterministic() {
        let g = fixture("ko-fd-puff-falcon-v3.20.slp");
        let st = stage(g.stage);
        let fixed = view_at(CameraMode::Fixed, &g, &st, 0);
        assert_eq!(fixed, View::from_box(st.camera_box()));
        let mut moved = false;
        for f in (g.first..=g.last).step_by(37) {
            let v = view_at(CameraMode::Follow, &g, &st, f);
            assert_eq!(
                v,
                view_at(CameraMode::Follow, &g, &st, f),
                "same frame, same view"
            );
            assert!(v.half_w >= FOLLOW_MIN_HALF.0 && v.half_h >= FOLLOW_MIN_HALF.1);
            assert!(v.cx - v.half_w >= st.blast.left - 0.01 && v.cx + v.half_w <= st.blast.right + 0.01);
            moved |= (v.cx - fixed.cx).abs() > 1.0;
            // Players standing still for the whole window are inside the view.
            let i = g.index(f);
            let still = |t: &super::super::frames::PlayerTrack| {
                (f - FOLLOW_WINDOW..=f)
                    .all(|k| t.at(g.index(k)).map(|s| (s.x, s.y)) == t.at(i).map(|s| (s.x, s.y)))
            };
            for t in g.players.iter().filter(|t| still(t)) {
                if let Some(s) = t.at(i).filter(|s| in_play(&st, s)) {
                    assert!(v.contains(s.x, s.y), "frame {f}: {s:?} outside {v:?}");
                }
            }
        }
        assert!(moved, "the follow camera should move during a game");
    }
}
