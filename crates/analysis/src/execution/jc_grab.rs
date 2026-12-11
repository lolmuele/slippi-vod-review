//! `jc-grab`: a grab out of a jumpsquat (jump-cancelled grab).
//!
//! Looked at on the first frame after each jumpsquat (`frame`):
//! - **Success**: the grab state follows the jumpsquat directly. `data.jumpsquatFrames` is how long
//!   the jumpsquat ran before the grab.
//! - **Miss `up-smash`**: an up-smash follows the jumpsquat, and a grab input (Z, or L/R with A;
//!   [`input::grab_input`]) was newly pressed within [`GRAB_AFTER_A`] frames after the A press:
//!   A came first and made an up-smash. `off_by` = frames between the A press and the grab press.
//! - **Miss `late`**: the jumpsquat ends in a jump, and Z was pressed in the first [`LATE`]
//!   airborne frames: the grab came after the player left the ground. `off_by` = frames late
//!   (1 = the first airborne frame).

use super::input::{self, View};
use super::{Draft, JC_GRAB, frames, name};
use crate::stats::state::{ATTACK_USMASH, GRAB};

const KNEE_BEND: u16 = 0x18;
/// Frames after the A press in which a grab press means a JC grab was meant.
pub const GRAB_AFTER_A: usize = 2;
/// Airborne frames in which a Z press counts as a late JC grab.
pub const LATE: usize = 2;

fn a_button(p: &crate::stats::Pre) -> bool {
    p.buttons & input::A != 0
}

fn z_button(p: &crate::stats::Pre) -> bool {
    p.buttons & input::Z != 0
}

pub(super) fn check(v: &View, out: &mut Vec<super::Attempt>) {
    for e in 1..v.len() {
        if v.state(e - 1) != Some(KNEE_BEND) || v.state(e) == Some(KNEE_BEND) {
            continue;
        }
        let who = name(v.game, v.port);
        let s = v.state_start(e - 1);
        let state = v.state(e).unwrap_or_default();
        if state == GRAB {
            let mut n = Draft::new(JC_GRAB, v, e, format!("{who} JC-grabbed"));
            n.data = serde_json::json!({ "jumpsquatFrames": e - s });
            out.push(n.into());
        } else if state == ATTACK_USMASH {
            let Some(a) = v.last_press(s.max(1), e, a_button) else {
                continue;
            };
            let Some(g) = (a..=(a + GRAB_AFTER_A).min(v.len().saturating_sub(1)))
                .find(|&k| v.pressed(k, input::grab_input) || (k > a && v.pressed(k, input::trigger)))
            else {
                continue;
            };
            let off = (g - a) as u32;
            let mut n = Draft::new(
                JC_GRAB,
                v,
                e,
                format!(
                    "{who} tried to JC-grab but got an up-smash: A pressed {} before the grab",
                    frames(off)
                ),
            );
            n.miss = Some("up-smash");
            n.off_by = Some(off);
            n.input_frame = Some(v.frame(g));
            n.data = serde_json::json!({ "jumpsquatFrames": e - s });
            out.push(n.into());
        } else if v.post(e).is_some_and(|p| p.airborne == Some(true)) {
            let Some(z) = v.first_press(e, (e + LATE - 1).min(v.len().saturating_sub(1)), z_button) else {
                continue;
            };
            // Z already pressed during the jumpsquat isn't a late grab.
            if v.pre(e - 1).is_some_and(z_button) {
                continue;
            }
            let off = (z - e + 1) as u32;
            let mut n = Draft::new(
                JC_GRAB,
                v,
                e,
                format!(
                    "{who} tried to JC-grab: Z pressed {} after leaving the ground",
                    frames(off)
                ),
            );
            n.miss = Some("late");
            n.off_by = Some(off);
            n.input_frame = Some(v.frame(z));
            n.data = serde_json::json!({ "jumpsquatFrames": e - s });
            out.push(n.into());
        }
    }
}
