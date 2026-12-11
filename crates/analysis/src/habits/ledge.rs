//! `ledge`: what a player does when they let go of the ledge.
//!
//! - **Situation**: every 5.1 `ledge-option` event (letting go of the ledge, not by being hit).
//! - **Options**: the event's option: `get up`, `get-up attack`, `roll`, `jump`, `drop`,
//!   `drop jump`, `ledgedash`. Slow (above 100%) and normal versions are the same option.
//! - **Punished**: hit or grabbed within [`WINDOW`] frames of letting go.

use super::{Choice, LEDGE, choice, index};
use crate::events::Ctx;
use svr_core::types::GameEvent;

/// Frames after letting go in which a hit punishes the option (a get-up or roll lasts ~30–50).
pub const WINDOW: usize = 50;

pub(super) fn choices(cx: &Ctx, events: &[GameEvent], out: &mut Vec<Choice>) {
    for e in events.iter().filter(|e| e.kind == "ledge-option") {
        let (Some(p), Some(i)) = (e.actor_port, index(cx, e.frame_start)) else {
            continue;
        };
        let Some(option) = e.data.get("option").and_then(|o| o.as_str()) else {
            continue;
        };
        out.push(choice(cx, LEDGE, p, i, option, WINDOW));
    }
}
