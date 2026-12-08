//! The visible stretch of the timeline (zoom and pan) and the math between frames and screen
//! positions. Pure, no egui.

use svr_core::Frame;
use svr_core::consts::{FIRST_PLAYABLE_FRAME, FPS};

/// The narrowest view: half a second across the whole width.
pub const MIN_SPAN: Frame = FPS / 2;

/// The frames shown, `start..=end`, inside the replay's `first..=last`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub start: Frame,
    pub end: Frame,
}

impl View {
    /// The whole replay.
    pub fn fit(first: Frame, last: Frame) -> Self {
        Self {
            start: first,
            end: last.max(first),
        }
    }

    /// Frames across the width (at least 1, so a one-frame replay still maps).
    pub fn span(self) -> Frame {
        (self.end - self.start).max(1)
    }

    pub fn contains(self, frame: Frame) -> bool {
        (self.start..=self.end).contains(&frame)
    }

    /// Whether this shows less than all of `first..=last`.
    pub fn is_zoomed(self, first: Frame, last: Frame) -> bool {
        self.start > first || self.end < last
    }

    /// Screen x of `frame` on a rail from `left` to `right`.
    pub fn x_of(self, frame: Frame, left: f32, right: f32) -> f32 {
        let t = f64::from(frame - self.start) / f64::from(self.span());
        left + (t * f64::from(right - left)) as f32
    }

    /// The frame at screen x (rounded to the nearest frame, clamped to the view).
    pub fn frame_at(self, x: f32, left: f32, right: f32) -> Frame {
        if right <= left {
            return self.start;
        }
        let t = f64::from((x - left) / (right - left)).clamp(0.0, 1.0);
        (self.start + (t * f64::from(self.span())).round() as Frame).min(self.end)
    }

    /// Zoom by `factor` (< 1 zooms in) keeping `anchor` at the same place on screen, within
    /// `first..=last`. The span stays between [`MIN_SPAN`] and the whole replay.
    pub fn zoom(self, factor: f32, anchor: Frame, first: Frame, last: Frame) -> Self {
        let total = (last - first).max(1);
        let span = self.span();
        let new_span =
            ((f64::from(span) * f64::from(factor)).round() as Frame).clamp(MIN_SPAN.min(total), total);
        let anchor = anchor.clamp(self.start, self.end);
        // Keep the anchor's share of the width: (anchor - start) / span.
        let left_part =
            (f64::from(anchor - self.start) * f64::from(new_span) / f64::from(span)).round() as Frame;
        Self {
            start: anchor - left_part,
            end: anchor - left_part + new_span,
        }
        .clamped(first, last)
    }

    /// Move by `frames` (positive = later), keeping the span, within `first..=last`.
    pub fn pan(self, frames: Frame, first: Frame, last: Frame) -> Self {
        Self {
            start: self.start.saturating_add(frames),
            end: self.end.saturating_add(frames),
        }
        .clamped(first, last)
    }

    /// The same span moved so it lies inside `first..=last` (shrunk if it's wider).
    pub fn clamped(self, first: Frame, last: Frame) -> Self {
        let span = self.span().min((last - first).max(0));
        let start = self.start.clamp(first, (last - span).max(first));
        Self {
            start,
            end: (start + span).min(last.max(first)),
        }
    }

    /// The view to show `frame` while following playback: unchanged if `frame` is visible,
    /// else paged so `frame` sits a tenth of the way in from the left.
    pub fn follow(self, frame: Frame, first: Frame, last: Frame) -> Self {
        if self.contains(frame) {
            return self;
        }
        let span = self.span();
        Self {
            start: frame - span / 10,
            end: frame - span / 10 + span,
        }
        .clamped(first, last)
    }
}

/// Distances between ruler ticks to choose from, in frames: whole frames, then game-clock
/// seconds and minutes.
const TICK_STEPS: [Frame; 17] = [
    1,
    2,
    5,
    10,
    30,
    FPS,
    2 * FPS,
    5 * FPS,
    10 * FPS,
    15 * FPS,
    30 * FPS,
    60 * FPS,
    120 * FPS,
    300 * FPS,
    600 * FPS,
    1200 * FPS,
    3600 * FPS,
];

/// The smallest tick step that leaves at least `min_px` between ticks.
pub fn tick_step(view: View, width: f32, min_px: f32) -> Frame {
    let px_per_frame = width / view.span() as f32;
    TICK_STEPS
        .into_iter()
        .find(|&s| s as f32 * px_per_frame >= min_px)
        .unwrap_or(TICK_STEPS[TICK_STEPS.len() - 1])
}

/// Tick frames inside the view, aligned to the game clock (multiples of `step` counted from
/// the first playable frame, where the clock reads 0:00).
pub fn ticks(view: View, step: Frame) -> impl Iterator<Item = Frame> {
    let step = step.max(1);
    let rel = view.start - FIRST_PLAYABLE_FRAME;
    let first_tick =
        FIRST_PLAYABLE_FRAME + rel.div_euclid(step) * step + if rel.rem_euclid(step) == 0 { 0 } else { step };
    (0..)
        .map(move |k| first_tick + k * step)
        .take_while(move |&f| f <= view.end)
}

/// A ruler label: `1:05` for whole seconds, `1:05.30` when ticks are closer than a second.
pub fn tick_label(frame: Frame, step: Frame) -> String {
    let rel = frame - FIRST_PLAYABLE_FRAME;
    let sign = if rel < 0 { "-" } else { "" };
    let rel = rel.abs();
    let (secs, ff) = (rel / FPS, rel % FPS);
    if step % FPS == 0 {
        format!("{sign}{}:{:02}", secs / 60, secs % 60)
    } else {
        format!("{sign}{}:{:02}.{ff:02}", secs / 60, secs % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: Frame = -123;
    const LAST: Frame = 28_677; // an 8-minute replay

    #[test]
    fn frames_and_positions_map_both_ways() {
        let v = View { start: 0, end: 100 };
        assert_eq!(v.x_of(0, 10.0, 110.0), 10.0);
        assert_eq!(v.x_of(50, 10.0, 110.0), 60.0);
        assert_eq!(v.frame_at(60.0, 10.0, 110.0), 50);
        assert_eq!(v.frame_at(60.4, 10.0, 110.0), 50);
        assert_eq!(v.frame_at(-5.0, 10.0, 110.0), 0, "clamped left");
        assert_eq!(v.frame_at(500.0, 10.0, 110.0), 100, "clamped right");
        assert_eq!(v.frame_at(50.0, 10.0, 10.0), 0, "empty rail");
        let one = View::fit(5, 5);
        assert_eq!(one.frame_at(80.0, 0.0, 100.0), 5, "one-frame replay");
        // Every frame of an 8-minute replay is reachable on a 1000 px rail at full zoom-out
        // (to within the pixel's frames).
        let all = View::fit(FIRST, LAST);
        for f in [FIRST, -39, 0, 14_000, LAST] {
            let x = all.x_of(f, 0.0, 1000.0);
            assert!((all.frame_at(x, 0.0, 1000.0) - f).abs() <= 15, "{f}");
        }
    }

    #[test]
    fn zoom_keeps_the_anchor_in_place_and_stays_in_bounds() {
        let all = View::fit(FIRST, LAST);
        let anchor = 10_000;
        let x = all.x_of(anchor, 0.0, 1000.0);
        let z = all.zoom(0.5, anchor, FIRST, LAST);
        assert_eq!(z.span(), all.span() / 2);
        assert!((z.x_of(anchor, 0.0, 1000.0) - x).abs() < 0.1);
        // Zooming in a lot stops at MIN_SPAN; zooming out stops at the whole replay.
        let mut v = all;
        for _ in 0..40 {
            v = v.zoom(0.5, anchor, FIRST, LAST);
        }
        assert_eq!(v.span(), MIN_SPAN);
        assert!(v.contains(anchor));
        for _ in 0..40 {
            v = v.zoom(2.0, anchor, FIRST, LAST);
        }
        assert_eq!(v, all);
        // Zooming at the edge doesn't leave the replay.
        let edge = all.zoom(0.1, LAST, FIRST, LAST);
        assert_eq!(edge.end, LAST);
        let edge = all.zoom(0.1, FIRST, FIRST, LAST);
        assert_eq!(edge.start, FIRST);
    }

    #[test]
    fn pan_and_follow_stay_in_bounds() {
        let v = View {
            start: 1000,
            end: 2000,
        };
        assert_eq!(
            v.pan(500, FIRST, LAST),
            View {
                start: 1500,
                end: 2500
            }
        );
        assert_eq!(
            v.pan(-50_000, FIRST, LAST),
            View {
                start: FIRST,
                end: FIRST + 1000
            }
        );
        assert_eq!(
            v.pan(50_000, FIRST, LAST),
            View {
                start: LAST - 1000,
                end: LAST
            }
        );
        // Following: visible frames don't move the view; others page it.
        assert_eq!(v.follow(1500, FIRST, LAST), v);
        assert_eq!(
            v.follow(2001, FIRST, LAST),
            View {
                start: 1901,
                end: 2901
            }
        );
        assert_eq!(
            v.follow(FIRST, FIRST, LAST),
            View {
                start: FIRST,
                end: FIRST + 1000
            }
        );
        // A view wider than the replay shrinks to it.
        assert_eq!(
            View {
                start: -500,
                end: 90_000
            }
            .clamped(FIRST, LAST),
            View::fit(FIRST, LAST)
        );
    }

    #[test]
    fn ticks_follow_the_game_clock() {
        let all = View::fit(FIRST, LAST);
        let step = tick_step(all, 1000.0, 60.0);
        assert_eq!(step, 30 * FPS, "8 minutes on 1000 px: a tick every 30 s");
        let t: Vec<_> = ticks(all, step).take(3).collect();
        assert_eq!(
            t,
            [
                FIRST_PLAYABLE_FRAME,
                FIRST_PLAYABLE_FRAME + 1800,
                FIRST_PLAYABLE_FRAME + 3600
            ]
        );
        assert_eq!(tick_label(t[1], step), "0:30");
        let close = View { start: 100, end: 160 };
        let step = tick_step(close, 1000.0, 60.0);
        assert_eq!(step, 5);
        let t: Vec<_> = ticks(close, step).collect();
        assert_eq!(
            t.first(),
            Some(&101),
            "-39 + 140 = 101 is the first multiple of 5 in view"
        );
        assert_eq!(tick_label(101, step), "0:02.20");
        assert_eq!(
            tick_label(FIRST, FPS),
            "-0:01",
            "the countdown before the clock starts"
        );
    }
}
