//! The small charts of a report: one number per game as dots, and a line through the average of the last few.
//! [`Plot`] is where they go, for the view and the page alike.

use eframe::egui::{self, Color32, FontId, Sense, Stroke, Ui, pos2, vec2};
use svr_analysis::report::{Report, Trend};

/// Games the line averages over.
const WINDOW: usize = 5;

pub const ABOUT: &str = "Each dot is a game, oldest first; the line is the average of the last five.";

pub struct Dot {
    /// Across and up, 0 to 1.
    pub at: (f64, f64),
    /// Index into the report's games.
    pub game: usize,
    /// Its value with the unit.
    pub label: String,
}

pub struct Plot {
    pub dots: Vec<Dot>,
    pub line: Vec<(f64, f64)>,
    /// The line's last value.
    pub last: String,
}

impl Plot {
    /// `None` with fewer than three games to draw. The scale begins at 0.
    pub fn new(t: &Trend) -> Option<Plot> {
        let known: Vec<(usize, f64)> = t
            .points
            .iter()
            .enumerate()
            .filter_map(|(i, p)| p.filter(|v| v.is_finite()).map(|v| (i, v)))
            .collect();
        if known.len() < 3 {
            return None;
        }
        let top = known.iter().map(|k| k.1).fold(0.0, f64::max).max(1.0);
        let last_game = (t.points.len() - 1).max(1) as f64;
        let at = |i: usize, v: f64| (i as f64 / last_game, (v / top).clamp(0.0, 1.0));
        let label = |v: f64| match t.unit {
            "" => format!("{v:.1}"),
            u => format!("{v:.0}{u}"),
        };
        let mean = |n: usize| {
            let from = (n + 1).saturating_sub(WINDOW);
            let part = &known[from..=n];
            part.iter().map(|k| k.1).sum::<f64>() / part.len() as f64
        };
        Some(Plot {
            line: known.iter().enumerate().map(|(n, k)| at(k.0, mean(n))).collect(),
            last: label(mean(known.len() - 1)),
            dots: known
                .iter()
                .map(|&(game, v)| Dot {
                    at: at(game, v),
                    game,
                    label: label(v),
                })
                .collect(),
        })
    }
}

/// Draw one in the view; returns the game that was clicked.
pub fn show(ui: &mut Ui, r: &Report, t: &Trend) -> Option<usize> {
    let plot = Plot::new(t)?;
    let mark = if ui.visuals().dark_mode {
        Color32::from_rgb(74, 148, 234)
    } else {
        Color32::from_rgb(37, 125, 224)
    };
    ui.vertical(|ui| {
        ui.label(t.name);
        let (rect, resp) = ui.allocate_exact_size(vec2(230.0, 70.0), Sense::click());
        let area = egui::Rect::from_min_max(rect.min + vec2(4.0, 6.0), rect.max - vec2(42.0, 6.0));
        let at = |(x, y): (f64, f64)| {
            pos2(
                area.left() + x as f32 * area.width(),
                area.bottom() - y as f32 * area.height(),
            )
        };
        let p = ui.painter();
        let soft = ui.visuals().weak_text_color();
        p.hline(
            area.x_range(),
            area.bottom(),
            Stroke::new(1.0, soft.gamma_multiply(0.4)),
        );
        for d in &plot.dots {
            p.circle_filled(at(d.at), 2.0, mark.gamma_multiply(0.45));
        }
        let line = plot.line.iter().map(|&q| at(q)).collect();
        p.add(egui::Shape::line(line, Stroke::new(2.0, mark)));
        if let Some(&end) = plot.line.last() {
            let to = at(end) + vec2(6.0, 0.0);
            let ink = ui.visuals().text_color();
            p.text(
                to,
                egui::Align2::LEFT_CENTER,
                &plot.last,
                FontId::proportional(12.0),
                ink,
            );
        }
        // The nearest game across, wherever the pointer is.
        let near = resp.hover_pos().and_then(|h| {
            let away = |d: &&Dot| (at(d.at).x - h.x).abs();
            plot.dots.iter().min_by(|a, b| away(a).total_cmp(&away(b)))
        });
        let clicked = resp.clicked();
        if let Some(d) = near {
            p.circle(at(d.at), 4.0, mark, Stroke::new(2.0, ui.visuals().panel_fill));
            let game = r.games.get(d.game).map_or("", |g| g.label.as_str());
            resp.on_hover_text(format!("{game}\n{}: {}\nClick to open the game", t.name, d.label));
        }
        near.filter(|_| clicked).map(|d| d.game)
    })
    .inner
}
