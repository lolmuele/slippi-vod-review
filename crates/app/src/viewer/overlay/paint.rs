//! Paints drawings ([`svr_core::types::Shape`], stored in normalised coordinates) on screen.

use super::geom::{self, ViewBox};
use eframe::egui::{self, Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, pos2, vec2};
use std::sync::Arc;
use svr_core::types::{NPoint, Rgba, Shape};

pub fn color32(c: Rgba) -> Color32 {
    let [r, g, b, a] = c.0;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub fn rgba(c: Color32) -> Rgba {
    Rgba(c.to_srgba_unmultiplied())
}

/// The smallest text size painted, in px (smaller would be unreadable anyway).
const MIN_TEXT_PX: f32 = 6.0;

/// Text in a normalised `size` (fraction of the box height), laid out for this box.
pub fn text_galley(painter: &Painter, vb: ViewBox, text: &str, size: f32) -> Arc<egui::Galley> {
    let font = FontId::proportional(vb.px(size).max(MIN_TEXT_PX));
    painter.layout_no_wrap(text.to_string(), font, Color32::PLACEHOLDER)
}

/// The screen rectangle a text shape covers.
pub fn text_rect(painter: &Painter, vb: ViewBox, at: NPoint, text: &str, size: f32) -> Rect {
    let g = text_galley(painter, vb, text, size);
    Rect::from_min_size(vb.to_screen(at), g.size())
}

/// Paint one shape. `faded` paints it see-through (the eraser is over it).
pub fn shape(painter: &Painter, vb: ViewBox, shape: &Shape, faded: bool) {
    let fade = |c: Color32| if faded { c.gamma_multiply(0.3) } else { c };
    let s = |n: NPoint| vb.to_screen(n);
    let stroke =
        |st: &svr_core::types::Stroke| Stroke::new(vb.px(st.width).max(1.0), fade(color32(st.color)));
    match shape {
        Shape::Pen { points, stroke: st } => {
            let pts: Vec<Pos2> = points.iter().map(|&n| s(n)).collect();
            polyline(painter, pts, stroke(st));
        }
        Shape::Line { from, to, stroke: st } => polyline(painter, vec![s(*from), s(*to)], stroke(st)),
        Shape::Arrow { from, to, stroke: st } => arrow(painter, s(*from), s(*to), stroke(st)),
        Shape::Rect { min, max, stroke: st } => {
            let r = Rect::from_two_pos(s(*min), s(*max));
            painter.rect_stroke(r, 0.0, stroke(st), egui::StrokeKind::Middle);
        }
        Shape::Ellipse { min, max, stroke: st } => {
            let r = Rect::from_two_pos(s(*min), s(*max));
            painter.add(egui::Shape::ellipse_stroke(
                r.center(),
                r.size() / 2.0,
                stroke(st),
            ));
        }
        Shape::Text {
            at,
            text,
            color,
            size,
        } => {
            let g = text_galley(painter, vb, text, *size);
            let pos = s(*at);
            // A soft shadow keeps light text readable on light stage parts and vice versa.
            let shadow = fade(Color32::from_black_alpha(160));
            painter.galley(pos + vec2(1.0, 1.0), g.clone(), shadow);
            painter.galley(pos, g, fade(color32(*color)));
        }
    }
}

/// A line through `pts` with round ends; a single point (or a stroke that didn't move) is a dot.
pub fn polyline(painter: &Painter, pts: Vec<Pos2>, stroke: Stroke) {
    let r = stroke.width / 2.0;
    let (Some(&first), Some(&last)) = (pts.first(), pts.last()) else {
        return;
    };
    if pts.iter().all(|p| p.distance(first) < 0.5) {
        painter.circle_filled(first, r.max(1.5), stroke.color);
        return;
    }
    painter.add(egui::Shape::line(pts, stroke));
    if stroke.width > 2.0 {
        painter.circle_filled(first, r, stroke.color);
        painter.circle_filled(last, r, stroke.color);
    }
}

pub fn arrow(painter: &Painter, from: Pos2, to: Pos2, stroke: Stroke) {
    let (head, base) = geom::arrow_head(from, to, stroke.width);
    if from.distance(base) > 0.5 {
        polyline(painter, vec![from, base], stroke);
    }
    painter.add(egui::Shape::convex_polygon(
        head.to_vec(),
        stroke.color,
        Stroke::NONE,
    ));
}

/// A small label in the box's bottom-left corner ("Drawings hidden").
pub fn corner_note(painter: &Painter, vb: ViewBox, text: &str) {
    let pos = pos2(vb.0.left() + 8.0, vb.0.bottom() - 8.0);
    let font = FontId::proportional(12.0);
    let g = painter.layout_no_wrap(text.to_string(), font, Color32::from_gray(220));
    let rect = Align2::LEFT_BOTTOM.anchor_size(pos, g.size()).expand(4.0);
    painter.rect_filled(rect, 3.0, Color32::from_black_alpha(150));
    painter.galley(rect.min + vec2(4.0, 4.0), g, Color32::from_gray(220));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_round_trip() {
        for c in [
            Rgba::RED,
            Rgba::WHITE,
            Rgba([10, 200, 30, 255]),
            Rgba([0, 0, 0, 255]),
        ] {
            assert_eq!(rgba(color32(c)), c);
        }
    }
}
