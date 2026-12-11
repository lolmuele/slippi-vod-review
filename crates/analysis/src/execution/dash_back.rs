//! `dash-back`: turning around during a dash.
//!
//! Looked at when a dash ends in a turn (`frame` = the turn's first frame):
//! - **Success**: a dash the other way follows (in Melee the turn lasts one frame, then the new
//!   dash starts), or the dash restarts facing the other way directly.
//! - **Miss `turn`**: the turn lasts [`SLOW_TURN`] frames or more without a new dash, while the
//!   stick is held at least [`HELD`] the other way: the stick didn't reach the dash threshold in
//!   time, so a slow turn came out. A turn into a jumpsquat, an attack or anything else on its
//!   second frame (a pivot) isn't counted.
//!
//! `data`: `turnFrames`.

use super::input::View;
use super::{DASH_BACK, Draft, name};
use crate::stats::state::{DASH, TURN};

/// Turn frames that make a slow turn.
pub const SLOW_TURN: usize = 2;
/// Stick x (towards the new direction) that counts as held the other way.
pub const HELD: f32 = 0.3;

pub(super) fn check(v: &View, out: &mut Vec<super::Attempt>) {
    for i in 1..v.len() {
        let (Some(prev), Some(cur)) = (v.post(i - 1), v.post(i)) else {
            continue;
        };
        if prev.state != DASH {
            continue;
        }
        let who = name(v.game, v.port);
        if cur.state == DASH && prev.direction != cur.direction {
            let mut n = Draft::new(DASH_BACK, v, i, format!("{who} dashed back"));
            n.data = serde_json::json!({ "turnFrames": 0 });
            out.push(n.into());
            continue;
        }
        if cur.state != TURN {
            continue;
        }
        let end = v.state_end(i);
        let turn = end - i;
        let back = v
            .post(end)
            .filter(|p| p.state == DASH && p.direction != prev.direction);
        if back.is_some() && turn < SLOW_TURN {
            let mut n = Draft::new(DASH_BACK, v, i, format!("{who} dashed back"));
            n.data = serde_json::json!({ "turnFrames": turn });
            out.push(n.into());
            continue;
        }
        // The new direction is the opposite of the dash's.
        let toward = -prev.direction.signum();
        let held =
            (i..(i + SLOW_TURN).min(end)).all(|k| v.pre(k).is_some_and(|p| p.joystick[0] * toward >= HELD));
        if turn >= SLOW_TURN && held {
            let mut n = Draft::new(
                DASH_BACK,
                v,
                i,
                format!("{who} tried to dash back but turned slowly ({turn} frames)"),
            );
            n.miss = Some("turn");
            n.off_by = None;
            n.data = serde_json::json!({ "turnFrames": turn });
            out.push(n.into());
        }
    }
}
