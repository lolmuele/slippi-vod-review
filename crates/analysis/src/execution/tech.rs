//! `tech`: every time a player in hitstun or tumble hits the ground.
//!
//! - **Attempt**: the first frame of a ground tech (in place, forward, backward: a success) or of
//!   the missed-tech bounce (face up or down: a miss), right after a damage or tumble state. Wall
//!   and ceiling techs aren't judged. `frame` is that first frame (the ground hit).
//! - **The press**: a new L/R press ([`input::trigger`]). A press opens a [`WINDOW`]-frame window
//!   (the ground hit may come at most `WINDOW - 1` frames later), but a press within
//!   [`LOCKOUT`] frames of an earlier one is locked out and opens nothing. Frames are counted
//!   without hitlag ([`View::active`]).
//! - **Misses**: `lockout` (the last press was in time but came within 40 frames of an earlier
//!   one: mashing), `early` (`off_by` = how many frames too early the last press was), `late`
//!   (a press while bouncing on the ground; `off_by` = frames after the hit), `no-input`. Only
//!   presses since the player was hit count as early.
//! - `data`: `tech` (`in place`, `forward`, `backward`, `missed`), `framesBeforeGround` (the
//!   press that teched, or the last early one).

use super::input::{self, View};
use super::{Draft, TECH, frames, name};
use crate::events::states;
use crate::stats::state::is_damaged;

/// Frames in the tech window.
pub const WINDOW: u32 = 20;
/// Frames after a press in which another press is locked out.
pub const LOCKOUT: u32 = 40;
/// Frames looked back at most (the hit, and the lockout before it).
const LOOKBACK: usize = 180;
/// Frames looked forward for a late press.
const LATE: usize = 20;

fn kind(state: u16) -> Option<&'static str> {
    match state {
        states::TECH_IN_PLACE => Some("in place"),
        states::TECH_FORWARD => Some("forward"),
        states::TECH_BACKWARD => Some("backward"),
        states::DOWN_UP | states::DOWN_DOWN => Some("missed"),
        _ => None,
    }
}

pub(super) fn check(v: &View, out: &mut Vec<super::Attempt>) {
    for i in 1..v.len() {
        let (Some(prev), Some(cur)) = (v.post(i - 1), v.post(i)) else {
            continue;
        };
        let Some(tech) = kind(cur.state) else {
            continue;
        };
        if prev.state == cur.state || !is_damaged(prev.state) {
            continue;
        }
        out.push(judge(v, i, tech).into());
    }
}

/// The first frame of the damage/tumble stretch that ends at `i`.
fn hit_start(v: &View, i: usize) -> usize {
    let floor = i.saturating_sub(LOOKBACK - 40);
    let mut k = i;
    while k > floor && v.state(k - 1).is_some_and(is_damaged) {
        k -= 1;
    }
    k
}

fn judge(v: &View, i: usize, tech: &'static str) -> Draft {
    let who = name(v.game, v.port);
    let floor = i.saturating_sub(LOOKBACK).max(1);
    let presses: Vec<usize> = (floor..=i).filter(|&k| v.pressed(k, input::trigger)).collect();
    let locked = |p: usize| presses.iter().any(|&q| q < p && v.active(q, p) < LOCKOUT);
    let effective = presses.iter().rev().copied().find(|&p| !locked(p));
    let last = presses.last().copied().filter(|&p| p >= hit_start(v, i));
    let mut n = Draft::new(TECH, v, i, String::new());

    if tech != "missed" {
        let f = effective.map(|p| v.active(p, i));
        n.input_frame = effective.map(|p| v.frame(p));
        n.data = serde_json::json!({ "tech": tech, "framesBeforeGround": f });
        n.text = match f {
            Some(f) => format!(
                "{who} teched {tech}: pressed {} before hitting the ground",
                frames(f)
            ),
            None => format!("{who} teched {tech}"),
        };
        return n;
    }

    let in_window = |p: usize| v.active(p, i) < WINDOW;
    let late = v.first_press(i + 1, (i + LATE).min(v.len().saturating_sub(1)), input::trigger);
    let early_off = last.map(|p| v.active(p, i).saturating_sub(WINDOW - 1));
    let late_off = late.map(|p| v.active(i, p));
    n.data = serde_json::json!({ "tech": tech, "framesBeforeGround": last.map(|p| v.active(p, i)) });
    match (last, early_off, late_off) {
        (Some(p), _, _) if in_window(p) && locked(p) => {
            n.miss = Some("lockout");
            n.off_by = None;
            n.input_frame = Some(v.frame(p));
            n.text = format!(
                "{who} missed the tech: pressed {} before the ground, but within {LOCKOUT} frames of an earlier press (locked out)",
                frames(v.active(p, i))
            );
        }
        (Some(p), Some(e), l) if e > 0 && l.is_none_or(|l| e <= l) => {
            n.miss = Some("early");
            n.off_by = Some(e);
            n.input_frame = Some(v.frame(p));
            n.text = format!(
                "{who} missed the tech: pressed {} before the ground (window {WINDOW}), {} early",
                frames(v.active(p, i)),
                frames(e)
            );
        }
        (_, _, Some(l)) => {
            n.miss = Some("late");
            n.off_by = Some(l);
            n.input_frame = late.map(|p| v.frame(p));
            n.text = format!(
                "{who} missed the tech: pressed {} after hitting the ground",
                frames(l)
            );
        }
        (Some(p), _, None) => {
            // In the window, not locked, yet missed: the game disagrees with the model.
            n.miss = Some("unclear");
            n.off_by = None;
            n.confident = false;
            n.input_frame = Some(v.frame(p));
            n.text = format!(
                "{who} missed the tech, though L/R was pressed {} before the ground",
                frames(v.active(p, i))
            );
        }
        (None, _, None) => {
            n.miss = Some("no-input");
            n.off_by = None;
            n.text = format!("{who} missed the tech: no L/R press");
        }
    }
    n
}
