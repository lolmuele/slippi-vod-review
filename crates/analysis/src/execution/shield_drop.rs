//! `shield-drop`: dropping through a platform out of shield.
//!
//! - **Attempt / success**: shielding (shield start, hold or release) on a platform, then the
//!   platform drop state on the next frame. `frame` is the drop's first frame.
//! - **Miss `spot-dodge`**: shielding on a platform, then a spot dodge with the control stick
//!   (not the C-stick) pointing down, where the stick was held sideways (at least [`SIDEWAYS`])
//!   on one of the [`ROLL_FRAMES`] frames before: the stick was rolled from the side down to the
//!   bottom, the usual shield-drop motion (in the fixture's drop at 1202 the stick goes from
//!   x −0.45 to (−0.62, −0.76)), and went too far or too fast. A spot dodge flicked
//!   straight down from the centre (checked on the fixtures: the stick goes 0 → −0.6 → −1) or done
//!   with the C-stick isn't counted (likely meant). Not confident: the line isn't exact.
//! - "On a platform": standing above the main stage's surface; needs a legal stage.
//!
//! `data`: `stick` (the stick's `[x, y]` on the frame of the drop or spot dodge).

use super::input::{View, round1};
use super::{Draft, SHIELD_DROP, name};
use crate::events::edges;
use crate::stats::state::{GUARD_END, GUARD_START, SPOT_DODGE};

pub const PLATFORM_DROP: u16 = 0xf4;
/// Stick x that counts as held sideways before a rolled spot dodge.
pub const SIDEWAYS: f32 = 0.4;
/// Frames before the spot dodge looked at for the sideways stick.
pub const ROLL_FRAMES: usize = 3;
/// Stick y that counts as pointing down.
const DOWN: f32 = -0.6;

fn shielding(s: u16) -> bool {
    (GUARD_START..=GUARD_END).contains(&s)
}

pub(super) fn check(v: &View, out: &mut Vec<super::Attempt>) {
    let Some(stage) = edges(v.game.stage) else {
        return;
    };
    for i in 1..v.len() {
        let (Some(prev), Some(cur)) = (v.post(i - 1), v.post(i)) else {
            continue;
        };
        if !shielding(prev.state) || prev.y <= stage.y + 5.0 || prev.airborne == Some(true) {
            continue;
        }
        let who = name(v.game, v.port);
        let stick = v
            .pre(i)
            .map(|p| [round1(f64::from(p.joystick[0])), round1(f64::from(p.joystick[1]))]);
        if cur.state == PLATFORM_DROP {
            let mut n = Draft::new(SHIELD_DROP, v, i, format!("{who} shield-dropped"));
            n.data = serde_json::json!({ "stick": stick });
            out.push(n.into());
        } else if cur.state == SPOT_DODGE && rolled(v, i) {
            let mut n = Draft::new(
                SHIELD_DROP,
                v,
                i,
                format!(
                    "{who} spot-dodged on a platform with the stick rolled down: a shield drop that came out as a spot dodge"
                ),
            );
            n.miss = Some("spot-dodge");
            n.off_by = None;
            n.confident = false;
            n.data = serde_json::json!({ "stick": stick });
            out.push(n.into());
        }
    }
}

/// The spot dodge at `i` came from the control stick rolled from the side down to the bottom.
fn rolled(v: &View, i: usize) -> bool {
    let down = v
        .pre(i)
        .is_some_and(|p| p.joystick[1] <= DOWN && p.cstick[1] > DOWN);
    let sideways = (i.saturating_sub(ROLL_FRAMES)..i).any(|k| {
        v.pre(k)
            .is_some_and(|p| p.joystick[0].abs() >= SIDEWAYS && p.joystick[1] > DOWN)
    });
    down && sideways
}
