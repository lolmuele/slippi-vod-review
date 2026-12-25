//! `hop`: short hop or full hop, for jumps from the jump button (X/Y).
//!
//! Melee decides on the jumpsquat's last frame: the button still held there gives a full hop,
//! released before it a short hop (checked on the fixtures: Falcon's and Fox's jumps rise about
//! 14 and 10 units when released before the last frame, 24–38 and 30 when held through it).
//! Looked at on the first airborne frame after a jumpsquat started by a new X/Y press (`frame`):
//! - **Success**: a short hop, or a full hop with the button still held on the second airborne
//!   frame or later (clearly meant).
//! - **Miss `full-hop`**: a full hop with the button released on the first airborne frame: held
//!   through the jumpsquat's last frame and no longer, most likely a short hop held one frame too
//!   long (`off_by` 1). Not confident.
//! - Jumps from the stick (tap jump) and jumps out of a jumpsquat that didn't start with a new
//!   X/Y press aren't judged.
//!
//! `data`: `hop` (`short` or `full`), `held` (frames the button was held from the jumpsquat's
//! first frame), `jumpsquatFrames`.

use super::input::{self, View};
use super::wavedash::MAX_AIR;
use super::{Draft, HOP, name};
use crate::events::states::AIR_DODGE;

const KNEE_BEND: u16 = 0x18;

pub(super) fn check(v: &View, out: &mut Vec<super::Attempt>) {
    for e in 1..v.len() {
        if v.state(e - 1) != Some(KNEE_BEND) || v.state(e) == Some(KNEE_BEND) {
            continue;
        }
        if !v
            .post(e)
            .is_some_and(|p| p.airborne == Some(true) && matches!(p.state, 0x19 | 0x1a))
        {
            continue;
        }
        let s = v.state_start(e - 1);
        // The jumpsquat must start with a new X/Y press (within its first frames, for a buffered press).
        if !(s.saturating_sub(2).max(1)..=s).any(|k| v.pressed(k, input::jump_button)) {
            continue;
        }
        let held = (s..v.len().min(s + 60))
            .take_while(|&k| v.pre(k).is_some_and(input::jump_button))
            .count();
        let squat = e - s;
        let full = held >= squat;
        // Frames held past the jumpsquat.
        let past = held.saturating_sub(squat);
        let who = name(v.game, v.port);
        let mut n = Draft::new(HOP, v, e, String::new());
        n.data = serde_json::json!({
            "hop": if full { "full" } else { "short" }, "held": held, "jumpsquatFrames": squat,
        });
        if !full {
            n.text = format!("{who} short-hopped");
        } else if past > 0 {
            n.text = format!("{who} full-hopped");
        } else if (e..=e + MAX_AIR).any(|k| v.state(k) == Some(AIR_DODGE)) {
            continue; // a wavedash: how high the jump would go doesn't matter
        } else {
            n.miss = Some("full-hop");
            n.off_by = Some(1);
            n.confident = false;
            n.input_frame = Some(v.frame(s + held));
            n.text = format!(
                "{who} full-hopped, releasing jump on the first airborne frame: likely a short hop held 1 frame too long"
            );
        }
        out.push(n.into());
    }
}
