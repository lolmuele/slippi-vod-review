//! A mistake's evidence over the view (9.7): from where it began to the hit, a card with what it was, what
//! there is to see, and the punished player's controller on the frame shown. Like the pop-ups of events a
//! function of the frame alone, so playing, stepping and seeking show the same.

use super::model::Judged;
use super::{color32, unsure};
use crate::viewer::sources::twod::frames::{GameFrames, PlayerState};
use crate::viewer::sources::twod::paint::port_color;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, pos2, vec2,
};
use svr_core::Frame;
use svr_core::types::ReviewStatus;

/// The buttons with their bits in a replay's `buttons_physical`.
pub const BUTTONS: [(&str, u16); 6] = [
    ("A", 0x0100),
    ("B", 0x0200),
    ("X", 0x0400),
    ("Y", 0x0800),
    ("Z", 0x0010),
    ("S", 0x1000),
];
const L: u16 = 0x0040;
const R: u16 = 0x0020;

/// The frames a verdict's card shows on: from the first thing to see to the hit.
fn span(j: &Judged) -> (Frame, Frame) {
    let first = j.found.evidence.iter().map(|e| e.frame);
    let first = first.chain([j.at()]).min().unwrap_or(j.at());
    (first.min(j.found.frame), j.found.frame)
}

/// The verdict whose card shows at `frame`: the selected one if it's on, else the mistake that began last.
pub fn active<'a>(judged: &[Judged<'a>], selected: Option<super::Key>, frame: Frame) -> Option<Judged<'a>> {
    let on = |j: &&Judged| {
        let (a, b) = span(j);
        (a..=b).contains(&frame)
    };
    let chosen = judged.iter().filter(on).find(|j| selected == Some(j.key()));
    let latest = || {
        let mistakes = judged.iter().filter(on).filter(|j| j.is_mistake());
        mistakes.max_by_key(|j| span(j).0)
    };
    chosen.or_else(latest).copied()
}

/// The evidence as a marker's note.
pub fn notes(j: &Judged) -> String {
    let mut lines: Vec<&str> = j.found.evidence.iter().map(|e| e.note.as_str()).collect();
    if j.review != Some(ReviewStatus::Changed) || lines.is_empty() {
        lines.insert(0, &j.found.text);
    }
    lines.join("\n")
}

/// Draw the card in the top-left corner of `view`.
pub fn paint(painter: &Painter, view: Rect, j: &Judged, game: &GameFrames, frame: Frame) {
    let painter = painter.with_clip_rect(view);
    let k = (view.height() / 550.0).clamp(0.7, 2.0);
    let port = j.found.port;
    let title = format!("P{} {}{}", port + 1, j.name(), if unsure(j) { "?" } else { "" });
    let mut text = LayoutJob::default();
    text.wrap.max_width = view.width() * 0.32;
    let style = |size: f32, color| TextFormat::simple(FontId::proportional(size * k), color);
    text.append(&title, 0.0, style(15.0, color32(j.class)));
    let mut line = |s: &str, now: bool| {
        let c = if now {
            Color32::WHITE
        } else {
            Color32::from_gray(165)
        };
        text.append(&format!("\n{s}"), 0.0, style(13.0, c));
    };
    if j.found.evidence.is_empty() {
        line(&j.found.text, true);
    }
    for e in &j.found.evidence {
        // The one being looked at stands out; the others say how far away they are.
        match e.frame - frame {
            0 => line(&e.note, true),
            n => line(&format!("{} ({n:+} f)", e.note), false),
        }
    }
    let galley = painter.layout_job(text);
    let pad = vec2(8.0, 6.0) * k;
    let state = player(game, port, frame);
    let pad_size = if state.is_some() {
        CONTROLLER * k
    } else {
        vec2(0.0, 0.0)
    };
    let size = vec2(
        galley.size().x.max(pad_size.x) + 2.0 * pad.x + 4.0 * k,
        galley.size().y + pad_size.y + 2.0 * pad.y,
    );
    // Below the HUD's clock line, like the events' pop-ups on the other side.
    let rect = Rect::from_min_size(view.left_top() + vec2(10.0, 30.0) * k, size);
    let radius = 4.0 * k;
    painter.rect_filled(rect, radius, Color32::from_black_alpha(200));
    let stripe = Rect::from_min_size(rect.min, vec2(4.0 * k, rect.height()));
    painter.rect_filled(stripe, radius, port_color(port));
    let at = rect.min + pad + vec2(4.0 * k, 0.0);
    let below = at + vec2(0.0, galley.size().y);
    painter.galley(at, galley, Color32::WHITE);
    if let Some(s) = state {
        controller(&painter, below, k, s);
    }
}

fn player(game: &GameFrames, port: u8, frame: Frame) -> Option<&PlayerState> {
    let track = game.players.iter().find(|t| t.port == port && !t.follower)?;
    track.at(usize::try_from(frame.checked_sub(game.first)?).ok()?)
}

/// The room the controller takes.
const CONTROLLER: eframe::egui::Vec2 = vec2(150.0, 54.0);
const IDLE: Color32 = Color32::from_gray(90);

/// The sticks, the triggers and the buttons as they are held.
fn controller(painter: &Painter, at: Pos2, k: f32, s: &PlayerState) {
    let at = at + vec2(0.0, 6.0 * k);
    let on = Color32::from_rgb(120, 220, 130);
    // The triggers over the sticks: how far they are pressed, bright when they click.
    for (n, (name, bit)) in [("L", L), ("R", R)].into_iter().enumerate() {
        let x = at.x + n as f32 * 34.0 * k;
        let bar = Rect::from_min_size(pos2(x, at.y), vec2(28.0, 12.0) * k);
        let held = s.buttons & bit != 0;
        let far = s.triggers[n].clamp(0.0, 1.0);
        let filled = Rect::from_min_size(
            bar.min,
            vec2(bar.width() * if held { 1.0 } else { far }, bar.height()),
        );
        painter.rect_filled(filled, 2.0 * k, if held { on } else { Color32::from_gray(140) });
        painter.rect_stroke(bar, 2.0 * k, Stroke::new(1.0, IDLE), StrokeKind::Inside);
        label(
            painter,
            bar.center(),
            name,
            k,
            if held { Color32::BLACK } else { Color32::WHITE },
        );
    }
    for (n, (stick, color)) in [
        (s.stick, Color32::WHITE),
        (s.cstick, Color32::from_rgb(250, 210, 60)),
    ]
    .into_iter()
    .enumerate()
    {
        let r = 14.0 * k;
        let c = pos2(at.x + r + n as f32 * 34.0 * k, at.y + 32.0 * k);
        painter.circle_stroke(c, r, Stroke::new(1.0, IDLE));
        let knob = c + vec2(stick[0].clamp(-1.0, 1.0), -stick[1].clamp(-1.0, 1.0)) * (r - 3.0 * k);
        painter.line_segment([c, knob], Stroke::new(1.5 * k, color.gamma_multiply(0.6)));
        painter.circle_filled(knob, 3.5 * k, color);
    }
    let side = 18.0 * k;
    for (n, (name, bit)) in BUTTONS.into_iter().enumerate() {
        let (col, row) = ((n % 3) as f32, (n / 3) as f32);
        let min = pos2(at.x + 76.0 * k + col * 23.0 * k, at.y + 2.0 * k + row * 23.0 * k);
        let rect = Rect::from_min_size(min, vec2(side, side));
        let held = s.buttons & bit != 0;
        let round = CornerRadius::same((side / 2.0).min(255.0) as u8);
        if held {
            painter.rect_filled(rect, round, on);
        }
        painter.rect_stroke(rect, round, Stroke::new(1.0, IDLE), StrokeKind::Inside);
        label(
            painter,
            rect.center(),
            name,
            k,
            if held {
                Color32::BLACK
            } else {
                Color32::from_gray(170)
            },
        );
    }
}

fn label(painter: &Painter, at: Pos2, text: &str, k: f32, color: Color32) {
    painter.text(
        at,
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(10.0 * k),
        color,
    );
}
