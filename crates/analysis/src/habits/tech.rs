//! `tech` and `getup`.
//!
//! **tech**
//! - **Situation**: hitting the ground right after a damage or tumble state: the first frame of a
//!   ground tech or of the missed-tech bounce (wall and ceiling techs aren't counted).
//! - **Options**: `tech in place`, `tech toward`, `tech away` (the tech roll's direction against the
//!   opponent's side), `missed`.
//! - **Punished**: hit or grabbed within [`WINDOW`] frames (a tech chase).
//!
//! **getup** (after a missed tech)
//! - **Situation**: lying down after a missed tech, until the player picks a get-up.
//! - **Options**: `get up`, `get-up attack`, `roll toward`, `roll away`. Being hit or jab-reset
//!   while lying isn't a choice and isn't counted. `frame` is the get-up's first frame.
//! - **Punished**: hit or grabbed within [`WINDOW`] frames of the get-up's start.

use super::{Choice, GETUP, TECH, choice, starts, state_end, toward_or_away};
use crate::events::{Ctx, states};
use crate::stats::state::is_damaged;

/// Frames after the choice in which a hit or grab punishes it.
pub const WINDOW: usize = 45;

pub(super) fn choices(cx: &Ctx, out: &mut Vec<Choice>) {
    for p in cx.ports() {
        for i in 1..cx.len() {
            if !starts(cx, p, i) {
                continue;
            }
            let (Some(prev), Some(cur)) = (cx.post(i - 1, p), cx.post(i, p)) else {
                continue;
            };
            if !is_damaged(prev.state) {
                continue;
            }
            let end = state_end(cx, p, i);
            let dx = cx.post(end.saturating_sub(1), p).map_or(0.0, |q| q.x - cur.x);
            let option = match cur.state {
                states::TECH_IN_PLACE => "tech in place",
                states::TECH_FORWARD | states::TECH_BACKWARD => {
                    if toward_or_away(cx, p, i, dx) == "toward" {
                        "tech toward"
                    } else {
                        "tech away"
                    }
                }
                states::DOWN_UP | states::DOWN_DOWN => {
                    out.extend(getup(cx, p, i));
                    "missed"
                }
                _ => continue,
            };
            out.push(choice(cx, TECH, p, i, option, WINDOW));
        }
    }
}

/// The get-up after the missed tech at `i`.
fn getup(cx: &Ctx, p: u8, i: usize) -> Option<Choice> {
    let mut k = i;
    loop {
        let s = cx.post(k, p)?.state;
        if !(states::DOWN_UP..=states::DOWN_LAST).contains(&s) {
            return None;
        }
        let option = match (s - states::DOWN_UP) % 8 {
            3 => Some("get up"),
            4 => Some("get-up attack"),
            5 | 6 => {
                let start = cx.post(k, p)?.x;
                let end = state_end(cx, p, k);
                let dx = cx.post(end.saturating_sub(1), p).map_or(0.0, |q| q.x - start);
                Some(if toward_or_away(cx, p, k, dx) == "toward" {
                    "roll toward"
                } else {
                    "roll away"
                })
            }
            2 | 7 => return None, // hit while lying (jab reset)
            _ => None,
        };
        if let Some(option) = option {
            return Some(choice(cx, GETUP, p, k, option, WINDOW));
        }
        k += 1;
    }
}
