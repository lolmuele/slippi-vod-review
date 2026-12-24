//! `ledgedash`: letting go of the ledge, double-jumping and air-dodging onto the stage.
//!
//! Looked at from the first frame after hanging from the ledge (`frame`):
//! - **Success**: the player drops (any airborne state that isn't a ledge action), and within
//!   [`WINDOW`] frames air-dodges and lands on the stage (a special landing; with no air dodge state
//!   in the replay when the air dodge came on the landing frame). Usually there is a double jump
//!   in between.
//! - **Miss `regrab`**: dropped and air-dodged, then caught the ledge again.
//! - **Miss `fell`**: dropped and air-dodged, but didn't land within [`WINDOW`] frames.
//! - **Miss `got-up`**: a ledge get-up with an L/R click in its first [`GOT_UP_FRAMES`] frames:
//!   the air dodge was pressed, but the stick went towards the stage and the player got up.
//!   Not confident: the click may have had another reason.
//! - A drop with no air dodge (a drop or a drop jump) and a drop cut short by a hit aren't attempts.
//!
//! `data`: `dropToJump` (frames from letting go to the double jump), `jumpToAirDodge`, and
//! `galint`: frames the player stays invincible or intangible once actionable after the landing
//! (the special landing's end). Negative when they become vulnerable before they can act; `null`
//! before Slippi 2.1 (no hurtbox state) or when the landing never ends in the replay.

use super::input::{self, View};
use super::{Draft, LEDGEDASH, frames, name};
use crate::events::states;
use crate::stats::state::{is_dead, is_punished};

/// Frames after letting go in which the ledgedash must land.
pub const WINDOW: usize = 40;
/// Frames of a ledge get-up in which an L/R click counts as a ledgedash attempt.
pub const GOT_UP_FRAMES: usize = 10;
const LANDING_FALL_SPECIAL: u16 = 0x2b;
/// Frames after becoming actionable looked at for the end of the intangibility.
const GALINT_MAX: usize = 60;

pub(super) fn check(v: &View, out: &mut Vec<super::Attempt>) {
    for i in 1..v.len() {
        let (Some(prev), Some(cur)) = (v.post(i - 1), v.post(i)) else {
            continue;
        };
        if !states::hanging(prev.state) || states::hanging(cur.state) {
            continue;
        }
        if cur.state == states::LEDGE_GETUP || cur.state == states::LEDGE_GETUP_SLOW {
            out.extend(got_up(v, i).map(Into::into));
        } else if !states::on_ledge(cur.state) && !is_dead(cur.state) && !is_punished(cur.state) {
            out.extend(drop(v, i).map(Into::into));
        }
    }
}

fn got_up(v: &View, i: usize) -> Option<Draft> {
    let end = v.state_end(i).min(i + GOT_UP_FRAMES);
    let press = (i..end).find(|&k| v.pressed(k, input::shield_click))?;
    let who = name(v.game, v.port);
    let mut n = Draft::new(LEDGEDASH, v, i, String::new());
    n.miss = Some("got-up");
    n.off_by = None;
    n.confident = false;
    n.input_frame = Some(v.frame(press));
    n.text = format!(
        "{who} got up from the ledge with the air dodge pressed: a ledgedash attempt that went towards the stage too early"
    );
    n.data = serde_json::json!({});
    Some(n)
}

fn drop(v: &View, i: usize) -> Option<Draft> {
    let (mut jump, mut dodge) = (None, None);
    let mut end = None;
    for k in i..(i + WINDOW).min(v.len()) {
        let post = v.post(k)?;
        if is_dead(post.state) || is_punished(post.state) {
            return None;
        }
        if states::hanging(post.state) {
            end = Some(("regrab", k));
            break;
        }
        if jump.is_none()
            && (states::double_jumping(post.state) || states::multi_jump(post.character, post.state))
        {
            jump = Some(k);
        }
        if dodge.is_none() && post.state == states::AIR_DODGE {
            dodge = Some(k);
        }
        if post.airborne == Some(false) {
            if dodge.is_none() && post.state == LANDING_FALL_SPECIAL && v.pressed(k, input::shield_click) {
                dodge = Some(k);
            }
            end = Some(("landed", k));
            break;
        }
    }
    let dodge = dodge?;
    let who = name(v.game, v.port);
    let drop_to_jump = jump.map(|j| (j - i) as u32);
    let jump_to_dodge = jump.map(|j| dodge.saturating_sub(j) as u32);
    let mut n = Draft::new(LEDGEDASH, v, i, String::new());
    n.input_frame = Some(v.frame(dodge));
    match end {
        Some(("landed", l)) => {
            let galint = galint(v, l);
            n.frame_end = Some(v.frame(l));
            n.data = serde_json::json!({
                "dropToJump": drop_to_jump, "jumpToAirDodge": jump_to_dodge, "galint": galint,
            });
            let timing = match (drop_to_jump, jump_to_dodge) {
                (Some(a), Some(b)) => format!(
                    " (jump {} after letting go, air dodge {} later)",
                    frames(a),
                    frames(b)
                ),
                _ => String::new(),
            };
            n.text = match galint {
                Some(g) if g >= 0 => format!("{who} ledgedashed{timing}, {g} invincible frames left"),
                Some(g) => format!(
                    "{who} ledgedashed{timing}, but was vulnerable {} before acting",
                    frames(u32::try_from(g.unsigned_abs()).unwrap_or(u32::MAX))
                ),
                None => format!("{who} ledgedashed{timing}"),
            };
        }
        Some((_, k)) => {
            n.miss = Some("regrab");
            n.off_by = None;
            n.frame_end = Some(v.frame(k));
            n.data = serde_json::json!({ "dropToJump": drop_to_jump, "jumpToAirDodge": jump_to_dodge });
            n.text = format!("{who} tried to ledgedash but caught the ledge again");
        }
        None => {
            n.miss = Some("fell");
            n.off_by = None;
            n.data = serde_json::json!({ "dropToJump": drop_to_jump, "jumpToAirDodge": jump_to_dodge });
            n.text = format!("{who} tried to ledgedash but the air dodge didn't reach the stage");
        }
    }
    Some(n)
}

/// Frames of invincibility left once actionable after landing on frame index `l`.
fn galint(v: &View, l: usize) -> Option<i64> {
    let actionable = v.state_end(l);
    if actionable >= v.len() {
        return None;
    }
    let vulnerable = (l..=(actionable + GALINT_MAX).min(v.len() - 1))
        .find(|&k| v.post(k).is_some_and(|p| p.hurtbox == Some(0)))?;
    v.post(l)?.hurtbox?;
    Some(vulnerable as i64 - actionable as i64)
}
