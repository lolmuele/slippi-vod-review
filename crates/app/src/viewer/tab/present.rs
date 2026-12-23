//! Presentation mode (plan 3.5): the tab without its editing chrome, for walking students
//! through a prepared replay. The side panel and the app's bars are hidden, the timeline keeps
//! only the markers' row, marker actions are on, and `←` / `→` (and `N` / `Shift+N`) go to the
//! previous / next marker as if playback had reached it. `Space` on a marker that paused plays on
//! to the next pause. A marker's note can be shown as a caption while paused on it.

use eframe::egui::{Align2, Color32, FontId, Rect, Ui, pos2, vec2};
use svr_core::Frame;
use svr_core::types::Marker;

/// What the presentation keys do instead of their usual commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Previous,
    Next,
}

/// The caption for this moment: the note of the marker paused on, if it has one.
pub fn caption(frame: Frame, playing: bool, markers: &[Marker]) -> Option<&str> {
    if playing {
        return None;
    }
    markers
        .iter()
        .find(|m| m.frame == frame)
        .and_then(|m| m.note.as_deref())
        .map(str::trim)
        .filter(|n| !n.is_empty())
}

/// Where `step` goes from `frame`: the marker to arrive at, or (`Previous` with none before)
/// `None`, meaning the start of the replay.
pub fn target(step: Step, frame: Frame, markers: &[Marker]) -> Option<&Marker> {
    let pick = |f: Frame| markers.iter().find(|m| m.frame == f);
    match step {
        Step::Previous => markers
            .iter()
            .map(|m| m.frame)
            .filter(|&f| f < frame)
            .max()
            .and_then(pick),
        Step::Next => markers
            .iter()
            .map(|m| m.frame)
            .filter(|&f| f > frame)
            .min()
            .and_then(pick),
    }
}

/// Paint `text` as a caption at the top of the viewport box `view` (the bottom has the
/// percentages).
pub fn paint_caption(ui: &Ui, view: Rect, text: &str) {
    let size = (view.height() / 22.0).clamp(14.0, 34.0);
    paint_box(ui, view, text, size, Align2::CENTER_TOP, 0.05);
}

/// Paint a short note about what a key or button did: smaller, and low in the view, so that it
/// covers neither a caption nor the evidence at the top.
pub fn paint_note(ui: &Ui, view: Rect, text: &str) {
    let size = (view.height() / 32.0).clamp(13.0, 20.0);
    paint_box(ui, view, text, size, Align2::CENTER_BOTTOM, 0.84);
}

/// A dark box with `text`, its `anchor` in the middle of `view` at this part of its height.
fn paint_box(ui: &Ui, view: Rect, text: &str, size: f32, anchor: Align2, height: f32) {
    let wrap = view.width() * 0.8;
    let galley = ui
        .painter()
        .layout(text.to_string(), FontId::proportional(size), Color32::WHITE, wrap);
    let pad = vec2(size * 0.7, size * 0.4);
    let at = pos2(view.center().x, view.top() + view.height() * height);
    let box_rect = anchor.anchor_size(at, galley.size() + 2.0 * pad);
    let painter = ui.painter_at(view);
    painter.rect_filled(box_rect, size * 0.3, Color32::from_black_alpha(190));
    painter.galley(box_rect.min + pad, galley, Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use svr_core::types::Rgba;
    use uuid::Uuid;

    fn marker(frame: Frame, note: Option<&str>) -> Marker {
        Marker {
            id: Uuid::new_v4(),
            frame,
            label: format!("M{frame}"),
            color: Rgba::WHITE,
            note: note.map(String::from),
            actions: Vec::new(),
            take_over: None,
        }
    }

    #[test]
    fn captions_are_the_note_of_the_marker_paused_on() {
        let ms = [
            marker(100, Some("  Watch his DI  ")),
            marker(200, Some("   ")),
            marker(300, None),
        ];
        assert_eq!(caption(100, false, &ms), Some("Watch his DI"));
        assert_eq!(caption(100, true, &ms), None, "not while playing");
        assert_eq!(caption(101, false, &ms), None);
        assert_eq!(caption(200, false, &ms), None, "blank note");
        assert_eq!(caption(300, false, &ms), None);
    }

    #[test]
    fn steps_go_to_the_neighbouring_markers() {
        let ms = [marker(300, None), marker(100, None), marker(200, None)];
        let f = |step, frame| target(step, frame, &ms).map(|m| m.frame);
        assert_eq!(f(Step::Next, 0), Some(100));
        assert_eq!(f(Step::Next, 100), Some(200), "strictly after");
        assert_eq!(f(Step::Next, 300), None);
        assert_eq!(f(Step::Previous, 250), Some(200));
        assert_eq!(f(Step::Previous, 200), Some(100), "strictly before");
        assert_eq!(f(Step::Previous, 100), None, "before the first: the start");
    }
}
