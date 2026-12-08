//! Pure geometry for the drawing overlay: the aspect-ratio box the source is shown in,
//! normalised ⇄ screen coordinates, pen smoothing, arrow heads, and the eraser's hit test.

use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use svr_core::types::{NPoint, Shape};

/// Aspect ratio of the viewport box (the 2D source is drawn into it, letterboxed). Drawings are
/// stored relative to this box, so they stay on the same spot of the game picture whatever the
/// window's size.
pub const VIEW_ASPECT: f32 = 16.0 / 9.0;

/// The largest rectangle of `aspect` (width / height) centred in `rect`.
pub fn fit_box(rect: Rect, aspect: f32) -> Rect {
    if !(aspect.is_finite() && aspect > 0.0) || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return rect;
    }
    let size = if rect.width() / rect.height() > aspect {
        vec2(rect.height() * aspect, rect.height())
    } else {
        vec2(rect.width(), rect.width() / aspect)
    };
    Rect::from_center_size(rect.center(), size)
}

/// The box on screen that normalised coordinates refer to: (0, 0) is its top-left corner,
/// (1, 1) its bottom-right. Lengths (stroke widths, text sizes) are fractions of its height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewBox(pub Rect);

impl ViewBox {
    fn size(self) -> Vec2 {
        self.0.size().max(vec2(1e-3, 1e-3))
    }

    pub fn to_norm(self, p: Pos2) -> NPoint {
        let s = self.size();
        NPoint {
            x: (p.x - self.0.left()) / s.x,
            y: (p.y - self.0.top()) / s.y,
        }
    }

    pub fn to_screen(self, p: NPoint) -> Pos2 {
        let s = self.size();
        pos2(self.0.left() + p.x * s.x, self.0.top() + p.y * s.y)
    }

    /// A normalised length in pixels.
    pub fn px(self, len: f32) -> f32 {
        len * self.size().y
    }
}

/// Chaikin corner cutting: rounds a hand-drawn polyline off. Keeps both end points.
pub fn chaikin(points: &[Pos2], iterations: usize) -> Vec<Pos2> {
    let mut pts = points.to_vec();
    for _ in 0..iterations {
        let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else {
            break;
        };
        if pts.len() < 3 {
            break;
        }
        let mut out = Vec::with_capacity(pts.len() * 2);
        out.push(first);
        for w in pts.windows(2) {
            out.push(w[0].lerp(w[1], 0.25));
            out.push(w[0].lerp(w[1], 0.75));
        }
        out.push(last);
        pts = out;
    }
    pts
}

/// Ramer–Douglas–Peucker: drops points that are within `epsilon` of the line through their
/// neighbours. Keeps both end points.
pub fn simplify(points: &[Pos2], epsilon: f32) -> Vec<Pos2> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0, points.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let mut far = (0.0, 0);
        for i in a + 1..b {
            let d = dist_to_segment(points[i], points[a], points[b]);
            if d > far.0 {
                far = (d, i);
            }
        }
        if far.0 > epsilon {
            keep[far.1] = true;
            stack.push((a, far.1));
            stack.push((far.1, b));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(*p))
        .collect()
}

/// The finished pen stroke from the points the pointer went through (screen space).
pub fn smooth_stroke(points: &[Pos2]) -> Vec<Pos2> {
    simplify(&chaikin(points, 2), 0.3)
}

pub fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= f32::EPSILON {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Distance from `p` to a polyline (to the point itself if there is only one).
pub fn dist_to_polyline(p: Pos2, points: &[Pos2]) -> f32 {
    match points {
        [] => f32::INFINITY,
        [only] => p.distance(*only),
        _ => points
            .windows(2)
            .map(|w| dist_to_segment(p, w[0], w[1]))
            .fold(f32::INFINITY, f32::min),
    }
}

/// The outline of the ellipse inscribed in `r`, closed (first point repeated).
pub fn ellipse_outline(r: Rect, segments: usize) -> Vec<Pos2> {
    let (c, rad) = (r.center(), r.size() / 2.0);
    (0..=segments)
        .map(|i| {
            let a = i as f32 / segments as f32 * std::f32::consts::TAU;
            pos2(c.x + rad.x * a.cos(), c.y + rad.y * a.sin())
        })
        .collect()
}

/// The outline of `r`, closed.
pub fn rect_outline(r: Rect) -> Vec<Pos2> {
    vec![
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ]
}

/// Arrow head for an arrow from `from` to `to` drawn `width` px thick: the tip, the two back
/// corners, and where the shaft should end (the head's base). The head never gets longer than
/// the arrow.
pub fn arrow_head(from: Pos2, to: Pos2, width: f32) -> ([Pos2; 3], Pos2) {
    let d = to - from;
    let len = d.length();
    if len <= f32::EPSILON {
        return ([to, to, to], to);
    }
    let dir = d / len;
    let head = (width * 4.0).max(10.0).min(len);
    let base = to - dir * head;
    let side = dir.rot90() * head * 0.5;
    ([to, base + side, base - side], base)
}

/// Shift held while dragging: lines and arrows snap to 45° steps, rectangles and ellipses
/// become squares and circles.
pub fn constrain(from: Pos2, to: Pos2, square: bool) -> Pos2 {
    let d = to - from;
    if square {
        let s = d.x.abs().max(d.y.abs());
        return from + vec2(s.copysign(d.x), s.copysign(d.y));
    }
    let len = d.length();
    if len <= f32::EPSILON {
        return to;
    }
    let step = std::f32::consts::FRAC_PI_4;
    let a = (d.y.atan2(d.x) / step).round() * step;
    from + vec2(a.cos(), a.sin()) * len
}

/// Whether the eraser at `p` with `radius` px touches the shape's stroke (not its inside).
/// Text has no stroke: the caller tests its box (it needs the font to measure it).
pub fn touches(shape: &Shape, vb: ViewBox, p: Pos2, radius: f32) -> bool {
    let near = |outline: &[Pos2], width: f32| dist_to_polyline(p, outline) <= radius + vb.px(width) / 2.0;
    let s = |n: NPoint| vb.to_screen(n);
    match shape {
        Shape::Pen { points, stroke } => {
            let pts: Vec<_> = points.iter().map(|&n| s(n)).collect();
            near(&pts, stroke.width)
        }
        Shape::Line { from, to, stroke } | Shape::Arrow { from, to, stroke } => {
            near(&[s(*from), s(*to)], stroke.width)
        }
        Shape::Rect { min, max, stroke } => {
            near(&rect_outline(Rect::from_two_pos(s(*min), s(*max))), stroke.width)
        }
        Shape::Ellipse { min, max, stroke } => near(
            &ellipse_outline(Rect::from_two_pos(s(*min), s(*max)), 64),
            stroke.width,
        ),
        Shape::Text { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use svr_core::types::{Rgba, Stroke};

    fn close(a: Pos2, b: Pos2) -> bool {
        a.distance(b) < 1e-3
    }

    #[test]
    fn the_box_keeps_its_aspect_and_is_centred() {
        let wide = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 400.0));
        let b = fit_box(wide, VIEW_ASPECT);
        assert!((b.height() - 400.0).abs() < 1e-3);
        assert!((b.width() / b.height() - VIEW_ASPECT).abs() < 1e-4);
        assert!(close(b.center(), wide.center()));
        let tall = Rect::from_min_size(pos2(10.0, 20.0), vec2(320.0, 900.0));
        let b = fit_box(tall, VIEW_ASPECT);
        assert!((b.width() - 320.0).abs() < 1e-3);
        assert!(close(b.center(), tall.center()));
        assert_eq!(fit_box(wide, f32::NAN), wide);
    }

    /// A point keeps its place in the picture when the window is resized.
    #[test]
    fn normalised_points_follow_the_box() {
        let small = ViewBox(fit_box(
            Rect::from_min_size(Pos2::ZERO, vec2(800.0, 450.0)),
            VIEW_ASPECT,
        ));
        let big = ViewBox(fit_box(
            Rect::from_min_size(pos2(0.0, 30.0), vec2(1920.0, 1200.0)),
            VIEW_ASPECT,
        ));
        let on_small = pos2(200.0, 300.0);
        let n = small.to_norm(on_small);
        assert!((n.x - 0.25).abs() < 1e-4 && (n.y - 300.0 / 450.0).abs() < 1e-4);
        assert!(close(small.to_screen(n), on_small));
        let on_big = big.to_screen(n);
        // Same fraction of the box, in the bigger box.
        assert!((on_big.x - big.0.left() - 0.25 * big.0.width()).abs() < 1e-3);
        assert!(close(big.to_screen(big.to_norm(on_big)), on_big));
        assert!((big.px(0.01) - big.0.height() * 0.01).abs() < 1e-4);
    }

    #[test]
    fn smoothing_keeps_the_ends_and_rounds_corners() {
        let pts = [pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(10.0, 10.0)];
        let s = chaikin(&pts, 2);
        assert!(close(s[0], pts[0]) && close(*s.last().unwrap(), pts[2]));
        assert!(s.len() > pts.len());
        // The corner is cut: no point is at (10, 0) any more.
        assert!(s.iter().all(|p| p.distance(pos2(10.0, 0.0)) > 1.0));
        assert_eq!(chaikin(&pts[..2], 3), pts[..2]);
        assert!(chaikin(&[], 2).is_empty());
    }

    #[test]
    fn simplify_drops_points_on_a_straight_line() {
        let line: Vec<_> = (0..=100).map(|i| pos2(i as f32, 0.01 * (i % 2) as f32)).collect();
        assert_eq!(simplify(&line, 0.3), [pos2(0.0, 0.0), pos2(100.0, 0.0)]);
        let corner = [pos2(0.0, 0.0), pos2(5.0, 5.0), pos2(10.0, 0.0)];
        assert_eq!(simplify(&corner, 0.3), corner);
        // A dense, jittery stroke shrinks a lot but stays close to the drawn path.
        let wavy: Vec<_> = (0..400)
            .map(|i| pos2(i as f32 * 0.5, (i as f32 * 0.05).sin() * 30.0))
            .collect();
        let s = smooth_stroke(&wavy);
        assert!(s.len() < wavy.len() / 2, "{} points", s.len());
        assert!(wavy.iter().all(|&p| dist_to_polyline(p, &s) < 1.0));
    }

    #[test]
    fn distances() {
        let (a, b) = (pos2(0.0, 0.0), pos2(10.0, 0.0));
        assert_eq!(dist_to_segment(pos2(5.0, 3.0), a, b), 3.0);
        assert_eq!(dist_to_segment(pos2(-4.0, 3.0), a, b), 5.0);
        assert_eq!(dist_to_segment(pos2(3.0, 4.0), a, a), 5.0);
        assert_eq!(dist_to_polyline(pos2(3.0, 4.0), &[a]), 5.0);
        assert_eq!(dist_to_polyline(a, &[]), f32::INFINITY);
        let e = ellipse_outline(Rect::from_min_max(pos2(-10.0, -5.0), pos2(10.0, 5.0)), 64);
        assert!(close(e[0], pos2(10.0, 0.0)) && close(*e.last().unwrap(), e[0]));
        assert!(e.iter().any(|p| close(*p, pos2(0.0, 5.0))));
    }

    #[test]
    fn arrow_heads_point_at_the_tip_and_fit_the_arrow() {
        let ([tip, l, r], base) = arrow_head(pos2(0.0, 0.0), pos2(100.0, 0.0), 4.0);
        assert_eq!(tip, pos2(100.0, 0.0));
        assert!(close(base, pos2(84.0, 0.0)));
        assert!(close(l, pos2(84.0, 8.0)) || close(l, pos2(84.0, -8.0)));
        assert!((l.y + r.y).abs() < 1e-3);
        let (_, base) = arrow_head(pos2(0.0, 0.0), pos2(5.0, 0.0), 4.0);
        assert!(close(base, pos2(0.0, 0.0)), "short arrow: all head");
    }

    #[test]
    fn shift_snaps_angles_and_squares() {
        let o = pos2(0.0, 0.0);
        let s = constrain(o, pos2(100.0, 10.0), false);
        assert!(close(s, pos2(100.498_76, 0.0)));
        let s = constrain(o, pos2(50.0, -45.0), false);
        assert!((s.x + s.y).abs() < 1e-3 && s.x > 0.0, "{s:?}");
        assert_eq!(constrain(o, pos2(30.0, -10.0), true), pos2(30.0, -30.0));
        assert_eq!(constrain(o, pos2(-5.0, 20.0), true), pos2(-20.0, 20.0));
    }

    #[test]
    fn the_eraser_touches_strokes_not_insides() {
        let vb = ViewBox(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 900.0)));
        let stroke = Stroke {
            color: Rgba::RED,
            width: 0.01, // 9 px
        };
        let n = |x: f32, y: f32| vb.to_norm(pos2(x, y));
        let rect = Shape::Rect {
            min: n(100.0, 100.0),
            max: n(300.0, 200.0),
            stroke: stroke.clone(),
        };
        assert!(touches(&rect, vb, pos2(200.0, 100.0), 5.0));
        assert!(
            touches(&rect, vb, pos2(200.0, 90.0), 6.0),
            "within radius + half the stroke"
        );
        assert!(
            !touches(&rect, vb, pos2(200.0, 150.0), 5.0),
            "inside isn't the stroke"
        );
        let ellipse = Shape::Ellipse {
            min: n(100.0, 100.0),
            max: n(300.0, 200.0),
            stroke: stroke.clone(),
        };
        assert!(touches(&ellipse, vb, pos2(300.0, 150.0), 5.0));
        assert!(!touches(&ellipse, vb, pos2(200.0, 150.0), 5.0));
        let pen = Shape::Pen {
            points: vec![n(0.0, 0.0), n(50.0, 50.0)],
            stroke: stroke.clone(),
        };
        assert!(touches(&pen, vb, pos2(25.0, 30.0), 5.0));
        assert!(!touches(&pen, vb, pos2(25.0, 50.0), 5.0));
        let arrow = Shape::Arrow {
            from: n(0.0, 500.0),
            to: n(400.0, 500.0),
            stroke,
        };
        assert!(touches(&arrow, vb, pos2(390.0, 505.0), 5.0));
    }
}
