//! `out-of-shield` and `shield-pressure`.
//!
//! **out-of-shield**
//! - **Situation**: the end of shieldstun (a hit on the shield). If the shield is hit again before
//!   the player acts, only the last hit's situation counts.
//! - **Options**: the first action that isn't holding shield, within [`ACT_WITHIN`] frames of the
//!   stun's end, named by [`action::name`](super::action::name): `grab`, `jump`, `wavedash`,
//!   `up-smash`, `roll toward`, `spot dodge`, `drop shield`, `drop through`, `special` …; or
//!   `held shield` when they keep shielding that long (or get hit or grabbed while shielding).
//!   `frame` is the action's first frame (the stun's end for `held shield`).
//! - **Punished**: hit or grabbed within [`WINDOW`] frames of the choice.
//!
//! **shield-pressure**: the same, for the stun after the last hit of a 5.1 `shield-pressure`
//! event (3+ hits in a row on the shield, by default).

use super::{Choice, OUT_OF_SHIELD, SHIELD_PRESSURE, action, choice, index, state_end};
use crate::events::{Ctx, states};
use crate::stats::state::{is_dead, is_grabbed, is_punished};
use svr_core::types::GameEvent;

/// Frames after the stun in which the first action counts as the out-of-shield option.
pub const ACT_WITHIN: usize = 30;
/// Frames after the choice in which a hit or grab punishes it.
pub const WINDOW: usize = 30;

fn shielding(s: u16) -> bool {
    s == action::GUARD_ON || s == action::GUARD
}

pub(super) fn choices(cx: &Ctx, events: &[GameEvent], out: &mut Vec<Choice>) {
    for p in cx.ports() {
        // The stun ends after each shield pressure's last hit.
        let pressure_ends: Vec<usize> = events
            .iter()
            .filter(|e| e.kind == "shield-pressure" && e.target_port == Some(p))
            .filter_map(|e| e.frame_end.and_then(|f| index(cx, f)))
            .map(|last| state_end(cx, p, last))
            .collect();
        for i in 1..cx.len() {
            let (Some(prev), Some(cur)) = (cx.post(i - 1, p), cx.post(i, p)) else {
                continue;
            };
            if prev.state != states::SHIELDSTUN || cur.state == states::SHIELDSTUN {
                continue;
            }
            let Some(c) = respond(cx, p, i) else { continue };
            if pressure_ends.contains(&i) {
                out.push(Choice {
                    situation: SHIELD_PRESSURE.to_string(),
                    ..c.clone()
                });
            }
            out.push(c);
        }
    }
}

/// The option after the stun that ended at frame index `i`.
fn respond(cx: &Ctx, p: u8, i: usize) -> Option<Choice> {
    for j in i..(i + ACT_WITHIN).min(cx.len()) {
        let s = cx.post(j, p)?.state;
        if s == states::SHIELDSTUN || states::shield_broken(s) || is_dead(s) {
            return None;
        }
        if is_punished(s) || is_grabbed(s) {
            return Some(choice(cx, OUT_OF_SHIELD, p, i, "held shield", j - i));
        }
        if !shielding(s) {
            return Some(choice(cx, OUT_OF_SHIELD, p, j, action::name(cx, p, j), WINDOW));
        }
    }
    (i + ACT_WITHIN < cx.len()).then(|| choice(cx, OUT_OF_SHIELD, p, i, "held shield", ACT_WITHIN + WINDOW))
}
