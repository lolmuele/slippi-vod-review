//! Events popped up in the view as they happen (I.1): a small note in the view's top-right
//! corner ("Falcon wins neutral against Puff"), for types that would crowd the timeline.
//!
//! A pop-up is a function of the frame alone, like the rest of the view: it shows from the
//! event's first frame for [`SHOW_FRAMES`], fading out at the end. Playing, stepping, seeking
//! and pausing all show the same thing, and a paused view keeps its pop-up while the coach
//! talks about it.

use super::color32;
use eframe::egui::{Align2, Color32, FontId, Painter, Rect, pos2, vec2};
use svr_analysis::events::event_type;
use svr_core::Frame;
use svr_core::types::GameEvent;

/// How long a pop-up shows (2.5 s).
pub const SHOW_FRAMES: Frame = 150;
/// The last part of that, over which it fades out (0.5 s).
pub const FADE_FRAMES: Frame = 30;
/// At most this many at once (the newest).
pub const MAX_SHOWN: usize = 3;

#[derive(Clone, Debug, PartialEq)]
pub struct Popup {
    pub text: String,
    pub color: Color32,
    /// 1 while fully shown, down to 0 as it fades.
    pub opacity: f32,
}

/// The pop-ups showing at `frame`: events of `types` that started within the last
/// [`SHOW_FRAMES`] frames, newest first.
pub fn active(events: &[GameEvent], types: &[String], frame: Frame) -> Vec<Popup> {
    let mut on: Vec<&GameEvent> = events
        .iter()
        .filter(|e| types.contains(&e.kind))
        .filter(|e| (0..SHOW_FRAMES).contains(&(frame - e.frame_start)))
        .collect();
    // Newest first; for the same start, detection's order.
    on.sort_by_key(|e| std::cmp::Reverse(e.frame_start));
    on.into_iter()
        .take(MAX_SHOWN)
        .map(|e| {
            let left = SHOW_FRAMES - (frame - e.frame_start);
            Popup {
                text: e.label.clone(),
                color: event_type(&e.kind).map_or(Color32::GRAY, |t| color32(t.color)),
                opacity: (left as f32 / FADE_FRAMES as f32).min(1.0),
            }
        })
        .collect()
}

/// Draw `popups` in the top-right corner of `view`, stacked downwards, sized with the view.
pub fn paint(painter: &Painter, view: Rect, popups: &[Popup]) {
    if popups.is_empty() {
        return;
    }
    let painter = painter.with_clip_rect(view);
    let k = (view.height() / 550.0).clamp(0.7, 2.0);
    let font = FontId::proportional(13.0 * k);
    let pad = vec2(8.0, 5.0) * k;
    let bar = 4.0 * k;
    let max_text = view.width() * 0.4;
    let right = view.right() - 10.0 * k;
    // Below the HUD's clock line and the "no stage geometry" note.
    let mut top = view.top() + 30.0 * k;
    for p in popups {
        let text_color = Color32::WHITE.gamma_multiply(p.opacity);
        let galley = painter.layout(p.text.clone(), font.clone(), text_color, max_text);
        let size = galley.size() + 2.0 * pad + vec2(bar + pad.x * 0.5, 0.0);
        let rect = Align2::RIGHT_TOP.anchor_size(pos2(right, top), size);
        let radius = 4.0 * k;
        painter.rect_filled(rect, radius, Color32::from_black_alpha((190.0 * p.opacity) as u8));
        let stripe = Rect::from_min_size(rect.min, vec2(bar, rect.height()));
        painter.rect_filled(stripe, radius, p.color.gamma_multiply(p.opacity));
        painter.galley(rect.min + vec2(bar + pad.x, pad.y), galley, text_color);
        top = rect.bottom() + 4.0 * k;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, start: Frame, label: &str) -> GameEvent {
        GameEvent {
            kind: kind.into(),
            frame_start: start,
            frame_end: None,
            actor_port: Some(0),
            target_port: Some(1),
            label: label.into(),
            data: serde_json::Map::new(),
        }
    }

    #[test]
    fn pops_up_from_the_events_start_and_fades_out() {
        let events = [
            ev("neutral-win", 100, "Falcon wins neutral"),
            ev("edgeguard", 110, "Falcon edgeguards"),
            ev("missed-tech", 200, "Puff misses a tech"),
        ];
        let types = vec!["neutral-win".to_string(), "missed-tech".to_string()];
        let texts = |f| -> Vec<String> { active(&events, &types, f).into_iter().map(|p| p.text).collect() };
        assert!(texts(99).is_empty(), "not before it happens");
        assert_eq!(texts(100), ["Falcon wins neutral"]);
        // Types that aren't popped up never show.
        assert_eq!(texts(115), ["Falcon wins neutral"]);
        // Newest first.
        assert_eq!(texts(210), ["Puff misses a tech", "Falcon wins neutral"]);
        assert_eq!(texts(100 + SHOW_FRAMES), ["Puff misses a tech"]);

        let opacity = |f| {
            let all = active(&events, &types, f);
            all.iter()
                .find(|p| p.text == "Falcon wins neutral")
                .map(|p| p.opacity)
                .unwrap()
        };
        assert_eq!(opacity(100), 1.0);
        assert_eq!(opacity(100 + SHOW_FRAMES - FADE_FRAMES), 1.0);
        let fading = opacity(100 + SHOW_FRAMES - FADE_FRAMES / 2);
        assert!((fading - 0.5).abs() < 0.05, "{fading}");
    }

    #[test]
    fn only_the_newest_few_show() {
        let events: Vec<_> = (0..6)
            .map(|i| ev("neutral-win", i * 10, &format!("n{i}")))
            .collect();
        let shown = active(&events, &["neutral-win".to_string()], 55);
        let texts: Vec<_> = shown.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["n5", "n4", "n3"]);
    }
}
