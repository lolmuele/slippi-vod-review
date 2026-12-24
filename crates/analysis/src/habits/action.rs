//! Naming the action a player starts on a frame, for the situations whose options are "whatever
//! they did next" (out of shield, after landing).

use super::{state_end, toward_or_away};
use crate::events::{Ctx, states};

pub const WAIT: u16 = 0x0e;
pub const TURN: u16 = 0x12;
pub const KNEE_BEND: u16 = 0x18;
pub const GUARD_ON: u16 = 0xb2;
pub const GUARD: u16 = 0xb3;
pub const GUARD_OFF: u16 = 0xb4;
pub const GRAB: u16 = 0xd4;
pub const DASH_GRAB: u16 = 0xd6;
pub const ROLL_FORWARD: u16 = 0xe9;
pub const ROLL_BACKWARD: u16 = 0xea;
pub const SPOT_DODGE: u16 = 0xeb;
pub const PLATFORM_DROP: u16 = 0xf4;
pub const LANDING_FALL_SPECIAL: u16 = 0x2b;
pub const USMASH: u16 = 0x3f;

/// What `p` starts on frame index `i`:
/// `grab`, `jump`, `wavedash`, `up-smash` (also out of a jumpsquat), `shield`, `drop shield`,
/// `roll toward` / `roll away`, `spot dodge`, `drop through`, `dash toward` / `dash away`,
/// `walk toward` / `walk away`, `crouch`, `jab`, `dash attack`, `tilt`, `smash`, `aerial`,
/// `air dodge`, `special`, `wait`, `other`. A turn is named by what follows it.
pub fn name(cx: &Ctx, p: u8, i: usize) -> &'static str {
    let Some(post) = cx.post(i, p) else {
        return "other";
    };
    let end = state_end(cx, p, i);
    let facing = |at: usize| cx.post(at, p).map_or(0.0, |q| q.direction);
    match post.state {
        KNEE_BEND => match cx.post(end, p).map(|q| q.state) {
            Some(GRAB | DASH_GRAB) => "grab",
            Some(LANDING_FALL_SPECIAL) => "wavedash",
            Some(USMASH) => "up-smash",
            _ => "jump",
        },
        GRAB | DASH_GRAB => "grab",
        GUARD_ON | GUARD => "shield",
        GUARD_OFF => "drop shield",
        ROLL_FORWARD | ROLL_BACKWARD => {
            let dx = cx.post(end.saturating_sub(1), p).map_or(0.0, |q| q.x - post.x);
            if toward_or_away(cx, p, i, dx) == "toward" {
                "roll toward"
            } else {
                "roll away"
            }
        }
        SPOT_DODGE => "spot dodge",
        PLATFORM_DROP => "drop through",
        TURN => {
            if end < cx.len() && end > i && cx.post(end, p).is_some_and(|q| q.state != TURN) {
                name(cx, p, end)
            } else {
                "other"
            }
        }
        0x14 | 0x15 => {
            if toward_or_away(cx, p, i, facing(i)) == "toward" {
                "dash toward"
            } else {
                "dash away"
            }
        }
        0x0f..=0x11 => {
            if toward_or_away(cx, p, i, facing(i)) == "toward" {
                "walk toward"
            } else {
                "walk away"
            }
        }
        0x27..=0x29 => "crouch",
        0x2c..=0x31 => "jab",
        0x32 => "dash attack",
        0x33..=0x39 => "tilt",
        USMASH => "up-smash",
        0x3a..=0x40 => "smash",
        0x41..=0x45 => "aerial",
        states::AIR_DODGE => "air dodge",
        WAIT => "wait",
        s if states::multi_jump(post.character, s) || states::floating(post.character, s) => "jump",
        s if s >= states::FIRST_CHARACTER_STATE => "special",
        _ => "other",
    }
}
