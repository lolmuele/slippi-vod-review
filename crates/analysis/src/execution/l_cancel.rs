//! `l-cancel`: every aerial landing the game judged for an L-cancel.
//!
//! - **Attempt**: every frame where the game sets the post-frame L-cancel status (1 = success,
//!   2 = miss) on landing from an aerial. The verdict is the game's; this check adds the timing.
//!   A miss whose landing slid off the edge within the L-cancelled landing lag isn't counted (the
//!   edge cancel made it cost nothing; slippi-js does the same), so the counts match slippi-js's
//!   `lCancelCount`.
//! - **The press**: the last new press of L/R/Z ([`input::l_cancel_input`]: analog or click,
//!   whichever came first) since the player left the ground. It works when it comes at most
//!   [`WINDOW`]` - 1` frames before landing, the landing frame itself included, counting only frames
//!   the player's logic ran ([`View::active`]: hitlag doesn't count). Checked on the fixtures:
//!   every success has its press 0–6 frames before landing, every early miss 7 or more.
//! - **Misses**: `early` (`off_by` = frames too early), `late` (a press during the landing lag;
//!   `off_by` = frames after landing), `no-input` (no new press: nothing, or a trigger held since
//!   before the jump). If both an early and a late press exist, the nearer one is the verdict.
//!   `unclear`: the game says missed but the press was in the window (shouldn't happen).
//! - `data`: `aerial` (nair, fair …), `framesBeforeLanding` (successes and early misses).

use super::input::{self, View};
use super::{Draft, L_CANCEL, edge_cancel, frames, name};
use crate::stats::framedata::landing_lag;
use crate::stats::state::{FALL, TEETER};
use svr_core::melee;

/// Frames in the L-cancel window: a press works up to `WINDOW - 1` frames before landing.
pub const WINDOW: u32 = 7;
/// Frames looked back for the press when the takeoff is too far back (or unknown).
const LOOKBACK: usize = 90;
/// Frames looked forward for a late press.
const LATE: usize = 15;

fn aerial(state: u16) -> &'static str {
    match state {
        0x46 => "nair",
        0x47 => "fair",
        0x48 => "bair",
        0x49 => "uair",
        0x4a => "dair",
        s => melee::action_state_name(s).unwrap_or("aerial"),
    }
}

pub(super) fn check(v: &View, out: &mut Vec<super::Attempt>) {
    for i in 1..v.len() {
        let (Some(prev), Some(cur)) = (v.post(i - 1), v.post(i)) else {
            continue;
        };
        let Some(status @ (1 | 2)) = cur.l_cancel else {
            continue;
        };
        if prev.l_cancel == cur.l_cancel && prev.state == cur.state {
            continue;
        }
        if status == 2 && edge_cancelled(v, i) {
            continue;
        }
        out.push(judge(v, i, status == 1).into());
    }
}

/// The landing at `i` slid off the edge before an L-cancelled landing would have ended (as
/// slippi-js judges it): the missed L-cancel cost nothing.
fn edge_cancelled(v: &View, i: usize) -> bool {
    let Some(post) = v.post(i) else {
        return false;
    };
    let end = v.state_end(i);
    let off = v.state(end).is_some_and(|s| s == FALL || s == TEETER);
    let lag = edge_cancel::aerial(post.state)
        .and_then(|(a, _)| landing_lag(post.character, a))
        .map(|(_, l_cancelled)| l_cancelled);
    off && lag.is_some_and(|l| (end - i) as u32 <= l)
}

/// The first frame of the airborne stretch that ends at landing frame `i`.
fn takeoff(v: &View, i: usize) -> usize {
    let floor = i.saturating_sub(LOOKBACK).max(1);
    (floor..i)
        .rev()
        .find(|&k| v.post(k - 1).is_some_and(|p| p.airborne == Some(false)))
        .unwrap_or(floor)
}

fn judge(v: &View, i: usize, success: bool) -> Draft {
    let who = name(v.game, v.port);
    let state = v.state(i).unwrap_or_default();
    let what = aerial(state);
    let early = v.last_press(takeoff(v, i), i, input::l_cancel_input);
    let early_frames = early.map(|p| v.active(p, i));
    let mut n = Draft::new(L_CANCEL, v, i, String::new());
    n.data = serde_json::json!({ "aerial": what, "framesBeforeLanding": early_frames });
    if success {
        n.input_frame = early.map(|p| v.frame(p));
        n.text = match early_frames {
            Some(f) => format!("{who} L-cancelled {what}: pressed {} before landing", frames(f)),
            None => format!("{who} L-cancelled {what}"),
        };
        return n;
    }
    // The landing lag ends where the landing state does.
    let lag_end = v.state_end(i).min(i + LATE + 1);
    let late = v.first_press(i + 1, lag_end.saturating_sub(1), input::l_cancel_input);
    let early_off = early_frames.map(|f| f.saturating_sub(WINDOW - 1));
    let late_off = late.map(|p| v.active(i, p));
    let use_late = match (early_off, late_off) {
        (Some(e), Some(l)) => l < e,
        (None, Some(_)) => true,
        _ => false,
    };
    if use_late {
        let off = late_off.unwrap_or(0);
        n.miss = Some("late");
        n.off_by = Some(off);
        n.input_frame = late.map(|p| v.frame(p));
        n.text = format!(
            "{who} missed the L-cancel on {what}: pressed {} after landing",
            frames(off)
        );
    } else if let (Some(p), Some(f), Some(off)) = (early, early_frames, early_off) {
        n.input_frame = Some(v.frame(p));
        if off == 0 {
            n.miss = Some("unclear");
            n.off_by = None;
            n.confident = false;
            n.text = format!(
                "{who} missed the L-cancel on {what}, though L/R/Z was pressed {} before landing",
                frames(f)
            );
        } else {
            n.miss = Some("early");
            n.off_by = Some(off);
            n.text = format!(
                "{who} missed the L-cancel on {what}: pressed {} before landing (window {WINDOW}), {} early",
                frames(f),
                frames(off)
            );
        }
    } else {
        let held = v.pre(i).is_some_and(input::l_cancel_input);
        n.miss = Some("no-input");
        n.off_by = None;
        n.text = if held {
            format!(
                "{who} missed the L-cancel on {what}: the trigger was held from before the jump, no new press"
            )
        } else {
            format!("{who} missed the L-cancel on {what}: no L/R/Z press")
        };
    }
    n
}
