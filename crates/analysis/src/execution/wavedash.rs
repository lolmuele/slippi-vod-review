//! `wavedash` and `waveland`.
//!
//! **Wavedash.** Every jumpsquat that ends in a jump, or in a special landing straight away:
//! - **Success**: an air dodge within [`MAX_AIR`] frames of leaving the ground that lands
//!   (special landing) within [`LAND_WITHIN`] frames. `frame` is the landing. An air dodge that
//!   lands on its first frame never shows in the replay: a frame-perfect one goes from the
//!   jumpsquat straight into the special landing, a later one from the jump (with an L/R click on
//!   the landing frame). `data.airFrames` is how many frames the
//!   player was in the jump before the air dodge (0 is perfect).
//! - **Miss `air`**: the air dodge came within [`MAX_AIR`] frames but didn't reach the ground
//!   within [`LAND_WITHIN`] frames (angled too flat or upwards). `frame` is the air dodge.
//! - **Miss `jumpsquat`**: L/R was clicked during the jumpsquat (a new click, not a shield held
//!   from before, as in a jump out of shield) and no air dodge came within [`MAX_AIR`] frames: the
//!   click came too early and only a jump came out. An analog press without a click isn't
//!   counted: it can't air-dodge at all, and some players light-press for other reasons. `off_by` = frames from the press to the first
//!   airborne frame. `frame` is the first airborne frame.
//! - A jump with no L/R press in the jumpsquat and no early air dodge isn't an attempt.
//!
//! **Waveland.** An air dodge (or an L/R click on the landing frame from a jump or fall) that lands
//! in a special landing within [`LAND_WITHIN`] frames, not out of a jumpsquat (a wavedash) and not
//! within [`LEDGE_FRAMES`] frames of hanging from the ledge (a ledgedash). Successes only: an air
//! dodge that doesn't land may never have been meant as a waveland. `frame` is the landing.
//!
//! `data` for both: `angle` (degrees below horizontal, from the stick on the air dodge frame),
//! `distance` (units slid, from the last grounded frame before to the end of the special landing),
//! `airFrames`; wavelands also `platform` (landed above the main stage's surface; needs a legal stage).

use super::input::{self, View, angle_below_horizontal, round1};
use super::{Draft, WAVEDASH, WAVELAND, frames, name};
use crate::events::{edges, states};
use crate::stats::state::{is_dead, is_punished};

pub const KNEE_BEND: u16 = 0x18;
pub const JUMP_FORWARD: u16 = 0x19;
pub const JUMP_BACKWARD: u16 = 0x1a;
pub const LANDING_FALL_SPECIAL: u16 = 0x2b;
/// The latest airborne frame (0 = the first) an air dodge may start on and still be a wavedash.
pub const MAX_AIR: usize = 6;
/// Frames after the air dodge's start within which it must land.
pub const LAND_WITHIN: usize = 10;
/// Frames after hanging from the ledge in which an air dodge belongs to a ledgedash.
pub const LEDGE_FRAMES: usize = 40;

fn jump(s: u16) -> bool {
    s == JUMP_FORWARD || s == JUMP_BACKWARD
}

/// Jumping or falling (actionable in the air): an air dodge from here is a waveland.
fn jump_or_fall(s: u16) -> bool {
    (0x19..=0x22).contains(&s)
}

pub(super) fn check(v: &View, out: &mut Vec<super::Attempt>) {
    let mut wavedash_landings = Vec::new();
    for i in 1..v.len() {
        if v.state(i - 1) == Some(KNEE_BEND)
            && v.state(i) != Some(KNEE_BEND)
            && let Some((a, landing)) = wavedash(v, i)
        {
            wavedash_landings.extend(landing);
            out.push(a.into());
        }
    }
    for i in 1..v.len() {
        if !v.starts(i, LANDING_FALL_SPECIAL) || wavedash_landings.contains(&i) {
            continue;
        }
        if let Some(a) = waveland(v, i) {
            out.push(a.into());
        }
    }
}

/// The frame a special landing run starting at `land` ends on (its last frame).
fn landing_end(v: &View, land: usize) -> usize {
    v.state_end(land).saturating_sub(1).max(land)
}

/// A wavedash attempt out of the jumpsquat that ended on frame index `e` (the first frame after
/// it), and its landing frame when it landed.
fn wavedash(v: &View, e: usize) -> Option<(Draft, Option<usize>)> {
    let who = name(v.game, v.port);
    let state = v.state(e)?;
    let start_x = v.post(e - 1)?.x;
    let s = v.state_start(e - 1);
    // The air dodge's frame and its landing.
    let (dodge, land) = if state == LANDING_FALL_SPECIAL {
        (e, Some(e))
    } else if jump(state) {
        // An air dodge that lands on its first frame shows only the special landing.
        let dodge = (e..=e + MAX_AIR).find(|&k| {
            v.state(k) == Some(states::AIR_DODGE)
                || (v.state(k) == Some(LANDING_FALL_SPECIAL) && v.pressed(k, input::shield_click))
        });
        let land = dodge.and_then(|d| {
            (d..=d + LAND_WITHIN).find(|&k| v.post(k).is_some_and(|p| p.airborne == Some(false)))
        });
        match dodge {
            Some(d) => (d, land),
            None => {
                // Clicked during the jumpsquat, only a jump came out.
                let press = v.last_press(s.max(1), e - 1, input::shield_click)?;
                let off = v.active(press, e);
                let mut n = Draft::new(WAVEDASH, v, e, String::new());
                n.miss = Some("jumpsquat");
                n.off_by = Some(off);
                n.input_frame = Some(v.frame(press));
                n.text = format!(
                    "{who} tried to wavedash: L/R clicked {} before leaving the ground, so only a jump came out",
                    frames(off)
                );
                n.data = serde_json::json!({ "jumpsquatFrames": e - s });
                return Some((n, None));
            }
        }
    } else {
        return None;
    };
    let air_frames = (dodge - e) as u32;
    let angle = v.pre(dodge).map(|p| round1(angle_below_horizontal(p)));
    match land.filter(|&l| v.state(l) == Some(LANDING_FALL_SPECIAL)) {
        Some(l) => {
            let end = landing_end(v, l);
            let distance = v.post(end).map(|p| round1(f64::from((p.x - start_x).abs())));
            let mut n = Draft::new(WAVEDASH, v, l, String::new());
            n.frame_end = Some(v.frame(end));
            n.input_frame = Some(v.frame(dodge));
            n.data = serde_json::json!({
                "airFrames": air_frames, "angle": angle, "distance": distance, "jumpsquatFrames": e - s,
            });
            n.text = if air_frames == 0 {
                format!("{who} wavedashed (frame-perfect)")
            } else {
                format!("{who} wavedashed, air dodge {} late", frames(air_frames))
            };
            Some((n, Some(l)))
        }
        // Hit before it could land: it shows nothing.
        None if (dodge..=dodge + LAND_WITHIN)
            .any(|k| v.state(k).is_some_and(|s| is_punished(s) || is_dead(s))) =>
        {
            None
        }
        None => {
            let mut n = Draft::new(WAVEDASH, v, dodge, String::new());
            n.miss = Some("air");
            n.off_by = None;
            n.input_frame = Some(v.frame(dodge));
            n.data = serde_json::json!({ "airFrames": air_frames, "angle": angle, "jumpsquatFrames": e - s });
            n.text = match angle {
                Some(a) => format!(
                    "{who} tried to wavedash: the air dodge ({a:.0}° below horizontal) didn't reach the ground"
                ),
                None => format!("{who} tried to wavedash: the air dodge didn't reach the ground"),
            };
            Some((n, None))
        }
    }
}

/// A waveland landing on frame index `l` (the special landing's first frame).
fn waveland(v: &View, l: usize) -> Option<Draft> {
    let prev = v.state(l - 1)?;
    // The air dodge's first frame.
    let dodge = if prev == states::AIR_DODGE {
        let d = v.state_start(l - 1);
        if l - d > LAND_WITHIN {
            return None;
        }
        d
    } else if jump_or_fall(prev) && v.pressed(l, input::shield_click) {
        l
    } else {
        return None;
    };
    // Out of a jumpsquat (a late wavedash beyond MAX_AIR) or near a ledge hang: not a waveland.
    let from = dodge.saturating_sub(LEDGE_FRAMES);
    if (from..dodge).any(|k| v.state(k).is_some_and(states::hanging)) {
        return None;
    }
    let takeoff = (dodge.saturating_sub(MAX_AIR + 4)..dodge)
        .rev()
        .find(|&k| v.post(k).is_some_and(|p| p.airborne == Some(false)));
    if takeoff.is_some_and(|k| v.state(k) == Some(KNEE_BEND)) {
        return None;
    }
    let who = name(v.game, v.port);
    let start = v.post(l - 1)?;
    let end = landing_end(v, l);
    let distance = v.post(end).map(|p| round1(f64::from((p.x - start.x).abs())));
    let angle = v.pre(dodge).map(|p| round1(angle_below_horizontal(p)));
    let platform = edges(v.game.stage).and_then(|e| v.post(l).map(|p| p.y > e.y + 5.0));
    let mut n = Draft::new(WAVELAND, v, l, String::new());
    n.frame_end = Some(v.frame(end));
    n.input_frame = Some(v.frame(dodge));
    n.data = serde_json::json!({
        "airFrames": (l - dodge) as u32, "angle": angle, "distance": distance, "platform": platform,
    });
    n.text = match platform {
        Some(true) => format!("{who} wavelanded on a platform"),
        _ => format!("{who} wavelanded"),
    };
    Some(n)
}
