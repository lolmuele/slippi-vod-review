//! `recovery` and `recovery-move`.
//!
//! - **Situation**: every 5.1 `recovery` event: knocked offstage and back on the stage or the
//!   ledge. `frame` is the first frame offstage they could act (out of hitstun and tumble), or
//!   the stretch's end if they never could. Recoveries that end in a death aren't counted (their
//!   route can't be told).
//! - **recovery options**: `ledge`; `high` (onto the stage, having been at least [`HIGH`] units
//!   above its surface in the last [`LOOK_BACK`] frames before landing); `low` (onto the stage
//!   without that).
//! - **recovery-move options**: the last of these the player started offstage: `special` (any
//!   character-specific move: up-B, side-B …, or the helpless fall after one), `air dodge`,
//!   `double jump` (Kirby's and Jigglypuff's mid-air jumps too); else `drift`.
//! - **Punished**: hit or grabbed from `frame` to [`WINDOW`] frames after getting back (an
//!   edgeguard or a ledge/landing trap). The hits that sent them off don't count.

use super::{Choice, RECOVERY, RECOVERY_MOVE, choice, index, starts};
use crate::events::{Ctx, states};
use crate::stats::state::is_damaged;
use svr_core::types::GameEvent;

/// Units above the stage's surface that make a high recovery.
pub const HIGH: f32 = 30.0;
/// Frames before getting back looked at for the height.
pub const LOOK_BACK: usize = 60;
/// Frames after getting back in which a hit or grab punishes the route.
pub const WINDOW: usize = 30;

pub(super) fn choices(cx: &Ctx, events: &[GameEvent], out: &mut Vec<Choice>) {
    let Some(stage) = cx.edges else { return };
    for e in events.iter().filter(|e| e.kind == "recovery") {
        let (Some(p), Some(s), Some(end)) = (
            e.actor_port,
            index(cx, e.frame_start),
            e.frame_end.and_then(|f| index(cx, f)),
        ) else {
            continue;
        };
        // The first frame they could act; hits before it are what sent them off.
        let from = (s + 1..end)
            .find(|&k| cx.post(k, p).is_some_and(|q| !is_damaged(q.state)))
            .unwrap_or(end);
        let route = if e.data.get("to").and_then(|t| t.as_str()) == Some("ledge") {
            "ledge"
        } else if (end.saturating_sub(LOOK_BACK).max(s)..end)
            .any(|k| cx.post(k, p).is_some_and(|q| q.y >= stage.y + HIGH))
        {
            "high"
        } else {
            "low"
        };
        // The helpless fall comes after the move that got them there; it only counts by itself.
        let mut fell = false;
        let mv = (s..end)
            .rev()
            .filter(|&k| starts(cx, p, k))
            .find_map(|k| {
                let q = cx.post(k, p)?;
                let st = q.state;
                if states::double_jumping(st) || states::multi_jump(q.character, st) {
                    Some("double jump")
                } else if st >= states::FIRST_CHARACTER_STATE {
                    Some("special")
                } else if st == states::AIR_DODGE {
                    Some("air dodge")
                } else {
                    fell |= (states::SPECIAL_FALL_FIRST..=states::SPECIAL_FALL_LAST).contains(&st);
                    None
                }
            })
            .unwrap_or(if fell { "special" } else { "drift" });
        let window = end - from + WINDOW;
        out.push(choice(cx, RECOVERY, p, from, route, window));
        out.push(choice(cx, RECOVERY_MOVE, p, from, mv, window));
    }
}
