//! `ledge-option`: what a player does when they let go of the ledge.
//!
//! On the first frame after hanging (ledge catch or ledge hang) the state says it: get up,
//! get-up attack, roll or jump (each with a slow version above 100%). Anything else in the air
//! is a drop, told apart over the next frames: a **ledgedash** (double jump, air dodge, land on the
//! stage), a **drop jump** (double jump), or a **drop**. Being hit off the ledge isn't an option.

use super::{Ctx, NewEvent, states};
use crate::stats::state::{is_dead, is_punished};
use svr_core::types::GameEvent;

/// Frames after letting go in which a ledgedash's jump, air dodge and landing must happen.
const LEDGEDASH_FRAMES: usize = 20;

pub(super) fn detect(cx: &Ctx, out: &mut Vec<GameEvent>) {
    for p in cx.ports() {
        for i in 1..cx.len() {
            let (Some(prev), Some(cur)) = (cx.post(i - 1, p), cx.post(i, p)) else {
                continue;
            };
            if !states::hanging(prev.state) || states::hanging(cur.state) {
                continue;
            }
            use states::*;
            let (option, slow) = match cur.state {
                LEDGE_GETUP_SLOW => ("get up", true),
                LEDGE_GETUP => ("get up", false),
                LEDGE_ATTACK_SLOW => ("get-up attack", true),
                LEDGE_ATTACK => ("get-up attack", false),
                LEDGE_ROLL_SLOW => ("roll", true),
                LEDGE_ROLL => ("roll", false),
                LEDGE_JUMP_SLOW_1 | LEDGE_JUMP_SLOW_2 => ("jump", true),
                LEDGE_JUMP_1 | LEDGE_JUMP_2 => ("jump", false),
                s if is_dead(s) || is_punished(s) => continue,
                _ => (drop_kind(cx, p, i), false),
            };
            let slow_text = if slow { " (slow)" } else { "" };
            out.push(
                NewEvent {
                    kind: "ledge-option",
                    start: cx.frame(i),
                    end: None,
                    actor: Some(p),
                    target: None,
                    label: format!("{} from the ledge: {option}{slow_text}", cx.name(p)),
                    data: serde_json::json!({ "option": option, "slow": slow, "percent": super::round1(cur.percent) }),
                }
                .into(),
            );
        }
    }
}

fn drop_kind(cx: &Ctx, p: u8, i: usize) -> &'static str {
    let (mut jumped, mut dodged) = (false, false);
    for j in i..(i + LEDGEDASH_FRAMES).min(cx.len()) {
        let Some(q) = cx.post(j, p) else {
            break;
        };
        if states::hanging(q.state) || is_punished(q.state) || is_dead(q.state) {
            break;
        }
        jumped |= states::double_jumping(q.state);
        dodged |= jumped && q.state == states::AIR_DODGE;
        if q.airborne == Some(false) {
            if jumped && dodged {
                return "ledgedash";
            }
            break;
        }
    }
    if jumped { "drop jump" } else { "drop" }
}
