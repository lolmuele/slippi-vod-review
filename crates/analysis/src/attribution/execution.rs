//! Mistakes in the execution: a technique 9.1 says was missed, if the hit came of it.

use super::case::{Case, Verdict};
use super::{Confidence, EXECUTION};
use crate::events::states;
use crate::execution::{self as checks, Attempt, frames};
use crate::neutral::index;
use crate::stats::state::{ROLL_BACKWARD, ROLL_FORWARD, SPOT_DODGE, TURN, is_damaged, is_down};

/// Frames after leaving the ground from which a full hop is somewhere a short hop wouldn't be.
const SHORT_HOP: usize = 12;

/// The latest miss that explains the hit.
pub fn judge(c: &Case) -> Option<Verdict> {
    c.x.attempts
        .iter()
        .rev()
        .filter(|t| t.port == c.d && !t.success)
        .find_map(|t| cause(c, t, index(c.cx, t.frame)?))
}

fn cause(c: &Case, t: &Attempt, i: usize) -> Option<Verdict> {
    // lying on the ground takes longer than the window
    let from = if t.check == checks::TECH {
        c.h.saturating_sub(usize::try_from(c.cx.t.tech_chase_frames).unwrap_or(0))
            .min(c.from)
    } else {
        c.from
    };
    if !(from..c.h).contains(&i) {
        return None;
    }
    let jump = |s: u16| (0x18..=0x1a).contains(&s);
    let miss = t.miss.as_deref().unwrap_or("");
    let sure = if t.confident {
        Confidence::Medium
    } else {
        Confidence::Low
    };
    let (sub, confidence, hit) = match t.check.as_str() {
        checks::L_CANCEL => return l_cancel(c, t, i),
        checks::TECH => {
            if !c.stuck(i, |s| is_down(s) || is_damaged(s)) {
                return None;
            }
            let sub = match miss {
                "early" | "lockout" => "tech-lockout",
                _ => "missed-tech",
            };
            (sub, Confidence::High, "on the ground")
        }
        checks::WAVEDASH => {
            let stuck = |s: u16| {
                jump(s)
                    || matches!(s, states::AIR_DODGE | 0x2b)
                    || (states::SPECIAL_FALL_FIRST..=states::SPECIAL_FALL_LAST).contains(&s)
            };
            if !c.stuck(i, stuck) {
                return None;
            }
            let confidence = if miss == "air" { Confidence::High } else { sure };
            ("failed-wavedash", confidence, "in the jump it left them in")
        }
        // (no replay at hand has one to check this with)
        checks::LEDGEDASH => ("failed-ledgedash", Confidence::Low, "right after it"),
        checks::ACCIDENTAL => {
            if !c.stuck(i, |s| matches!(s, ROLL_FORWARD | ROLL_BACKWARD | SPOT_DODGE)) {
                return None;
            }
            ("accidental-roll", Confidence::Low, "at its end")
        }
        other => {
            // still in what came out instead
            let stuck = match other {
                checks::JC_GRAB => c.stuck(i, |s| s == 0x3f || jump(s)),
                checks::SHIELD_DROP => c.stuck(i, |s| s == SPOT_DODGE),
                checks::DASH_BACK => c.stuck(i, |s| s == TURN),
                // (a short hop would have been in the air as well at first)
                checks::HOP => c.h - i >= SHORT_HOP && c.stuck(i, jump),
                checks::EDGE_CANCEL => c.stuck(i, |s| (0x46..=0x4a).contains(&s)),
                _ => false,
            };
            if !stuck {
                return None;
            }
            ("failed-technique", sure, "in it")
        }
    };
    let after = frames((c.h - i) as u32);
    let text = format!("{}; hit {hit} {after} later", t.text);
    Some(shown(c, t, i, Verdict::new(EXECUTION, sub, confidence, text)))
}

/// Hit in the lag an L-cancel would have saved: from when it would have ended until the full lag does. A hit that came
/// a little after it counts if the opponent's move started in there: they went for the lag.
fn l_cancel(c: &Case, t: &Attempt, i: usize) -> Option<Verdict> {
    let q = c.post(i, c.d)?;
    let (full, cancelled) = match c.character(c.d, i) {
        Some(k) => {
            let of = |l| k.landing_lag_of(q.state.checked_sub(5)?, l);
            (of(false)?, of(true)?)
        }
        None => {
            let (aerial, _) = checks::landing_aerial(q.state)?;
            crate::stats::framedata::landing_lag(q.character, aerial)?
        }
    };
    let lag = i + cancelled as usize..i + full as usize;
    let end = c.h.min(lag.end);
    if !(i..end).all(|k| c.state(k) == Some(q.state)) {
        return None;
    }
    let confidence = if lag.contains(&c.h) {
        Confidence::High
    } else if lag.contains(&c.s) {
        Confidence::Medium
    } else {
        return None;
    };
    let could = frames((c.h - lag.start) as u32);
    let text = if c.h == lag.start {
        format!("{}; hit on the frame an L-cancel would have let them act", t.text)
    } else {
        format!("{}; with it they could have acted {could} before the hit", t.text)
    };
    let v = Verdict::new(EXECUTION, "missed-l-cancel", confidence, text)
        .seen(lag.start, "an L-cancelled landing would have ended here");
    Some(shown(c, t, i, v))
}

/// With the technique's own frames.
fn shown(c: &Case, t: &Attempt, i: usize, v: Verdict) -> Verdict {
    let mut v = v.at(i);
    v.see(Some(i), &t.text);
    if let Some(k) = t.input_frame.and_then(|f| index(c.cx, f))
        && k != i
    {
        v.see(Some(k), "the input");
    }
    v
}
