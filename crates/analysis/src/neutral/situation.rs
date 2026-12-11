//! Where a player is and what a neutral came after.
//!
//! - **Position** at a frame: `offstage` (5.1's offstage: past a ledge or below the stage),
//!   `platform` (standing, not airborne, more than [`PLATFORM_ABOVE`] above the main surface), else
//!   by x on the main stage: `centre` (within [`CENTRE`] of the stage's half-width from the middle),
//!   `ledge` (within [`LEDGE_ZONE`] of it from a ledge), `middle` in between. Airborne players
//!   count by their x. `unknown` on stages without known edges.
//! - **Reset** of an opening: the last of these between the previous conversion's end (either
//!   player's) and the opening: someone left the ledge (5.1 `ledge-option`) → `ledge`, someone got
//!   back from offstage (`recovery`, by its end) → `recovery`, a tech or missed tech (`tech-chase`,
//!   `missed-tech`) → `tech`. With none: `game start` (no conversion before), `respawn` (the
//!   previous conversion killed) or `punish ended`.

use super::index;
use crate::events::Ctx;
use crate::stats::{Conversion, Stats};
use svr_core::Frame;
use svr_core::types::GameEvent;

/// Share of the stage's half-width around the middle that is the centre.
pub const CENTRE: f32 = 1.0 / 3.0;
/// Share of the stage's half-width next to each ledge that is near the ledge.
pub const LEDGE_ZONE: f32 = 1.0 / 3.0;
/// Units above the main surface where standing means being on a platform.
pub const PLATFORM_ABOVE: f32 = 5.0;

/// `p`'s position at frame index `i` (one of [`super::POSITIONS`]).
pub fn position(cx: &Ctx, p: u8, i: usize) -> &'static str {
    let (Some(stage), Some(q)) = (cx.edges, cx.post(i, p)) else {
        return "unknown";
    };
    if stage.offstage(q.x, q.y) {
        return "offstage";
    }
    if q.airborne == Some(false) && q.y > stage.y + PLATFORM_ABOVE {
        return "platform";
    }
    zone(stage.half, q.x)
}

/// `centre`, `middle` or `ledge` for an x on a stage of half-width `half`.
pub fn zone(half: f32, x: f32) -> &'static str {
    if x.abs() <= half * CENTRE {
        "centre"
    } else if x.abs() >= half * (1.0 - LEDGE_ZONE) {
        "ledge"
    } else {
        "middle"
    }
}

/// `p` is in the air at frame index `i`.
pub fn airborne(cx: &Ctx, p: u8, i: usize) -> bool {
    cx.post(i, p).and_then(|q| q.airborne).unwrap_or(false)
}

/// What the neutral that ended at `frame` came after (one of [`super::RESETS`]).
pub fn reset(stats: &Stats, events: &[GameEvent], frame: Frame) -> &'static str {
    let ended = |c: &&Conversion| c.combo.end_frame.is_some_and(|e| e < frame);
    let prev = stats
        .conversions
        .iter()
        .filter(ended)
        .max_by_key(|c| c.combo.end_frame);
    let from = prev.and_then(|c| c.combo.end_frame).unwrap_or(Frame::MIN);
    let last = events
        .iter()
        .filter_map(|e| {
            let (kind, at) = match e.kind.as_str() {
                "ledge-option" => ("ledge", e.frame_start),
                "recovery" => ("recovery", e.frame_end.unwrap_or(e.frame_start)),
                "tech-chase" | "missed-tech" => ("tech", e.frame_start),
                _ => return None,
            };
            (at > from && at < frame).then_some((at, kind))
        })
        .max_by_key(|(at, _)| *at);
    match (last, prev) {
        (Some((_, kind)), _) => kind,
        (None, None) => "game start",
        (None, Some(c)) if c.combo.did_kill => "respawn",
        (None, Some(_)) => "punish ended",
    }
}

/// Frame index of `frame`, clamped into the game.
pub(super) fn at(cx: &Ctx, frame: Frame) -> usize {
    index(cx, frame).unwrap_or(0).min(cx.len().saturating_sub(1))
}
