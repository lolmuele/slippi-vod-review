//! `landing`: the first action after landing near the opponent.
//!
//! - **Situation**: the first frame of a landing (normal landing, aerial landing, or a special
//!   landing from an air dodge: a waveland) from a jump, fall, aerial or air dodge (not from being
//!   hit), with an opponent within [`NEAR`] units on the x axis.
//! - **Options**: the first action once the landing lag is over, skipping standing still, within
//!   [`ACT_WITHIN`] frames: named by [`action::name`](super::action::name) (`dash toward`,
//!   `dash away`, `jump`, `shield`, `grab`, `jab`, `tilt`, `wavedash`, `crouch` …), or `wait`.
//!   `frame` is the action's first frame (the landing's end for `wait`).
//! - **Punished**: hit or grabbed from the landing to [`WINDOW`] frames after the choice.

use super::{Choice, LANDING, action, choice, starts, state_end};
use crate::events::{Ctx, states};
use crate::stats::state::{is_dead, is_punished};

/// Units (x) from the opponent within which a landing counts.
pub const NEAR: f32 = 50.0;
/// Frames after the landing lag in which the first action counts.
pub const ACT_WITHIN: usize = 30;
/// Frames after the choice in which a hit or grab punishes it.
pub const WINDOW: usize = 30;

const LANDING_STATE: u16 = 0x2a;

fn landing(s: u16) -> bool {
    s == LANDING_STATE || (0x46..=0x4a).contains(&s) || s == action::LANDING_FALL_SPECIAL
}

fn from_air(s: u16) -> bool {
    (0x19..=0x22).contains(&s) || (0x41..=0x45).contains(&s) || s == states::AIR_DODGE
}

pub(super) fn choices(cx: &Ctx, out: &mut Vec<Choice>) {
    for p in cx.ports() {
        for i in 1..cx.len() {
            if !starts(cx, p, i) {
                continue;
            }
            let (Some(prev), Some(cur)) = (cx.post(i - 1, p), cx.post(i, p)) else {
                continue;
            };
            if !landing(cur.state) || !from_air(prev.state) {
                continue;
            }
            let near = cx
                .opponent_of(i, p)
                .and_then(|o| cx.post(i, o))
                .is_some_and(|o| (o.x - cur.x).abs() <= NEAR);
            if !near {
                continue;
            }
            let end = state_end(cx, p, i);
            if end >= cx.len() {
                continue;
            }
            let first = (end..(end + ACT_WITHIN).min(cx.len()))
                .find(|&j| cx.post(j, p).is_some_and(|q| q.state != action::WAIT));
            // Hit or grabbed before they did anything: no choice, or the one to stand there.
            let caught = first.is_some_and(|j| {
                cx.post(j, p)
                    .is_some_and(|q| is_punished(q.state) || is_dead(q.state))
            });
            if caught && first == Some(end) {
                continue;
            }
            let c = match first.filter(|_| !caught) {
                Some(j) => {
                    let mut c = choice(cx, LANDING, p, j, action::name(cx, p, j), WINDOW);
                    // A hit during the landing lag punishes the landing too.
                    if let Some((k, by)) = super::punished(cx, p, i, j) {
                        c.punished_by = Some(by);
                        c.punished_at = Some(cx.frame(k));
                    }
                    c
                }
                None => choice(cx, LANDING, p, end, "wait", ACT_WITHIN),
            };
            out.push(c);
        }
    }
}
