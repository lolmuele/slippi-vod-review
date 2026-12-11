//! Stage control and corners.
//!
//! - **Neutral frames**: both players are on the stage (not offstage, not on the ledge), alive,
//!   off the respawn platform, and neither is being hit, grabbed, lying down or teching.
//! - **Centre**: on a neutral frame, the player whose x is closer to the middle by more than
//!   [`TIE`] units holds the centre.
//! - **Cornered**: in the ledge zone (see `situation.rs`) with the opponent on the same side and
//!   closer to the middle: the opponent is between them and the centre. A stretch of at least
//!   [`CORNER_MIN`] cornered frames is a [`Corner`].
//! - **Exit**: the frame the stretch ends. On a neutral frame they `escaped`: `jumped over` /
//!   `rolled` / `ran past` the opponent (now on the centre side of them; by their state then),
//!   `walked out` of the ledge zone with the opponent still on their side, or `opponent backed
//!   off`. Otherwise: `hit` (they were hit or grabbed), `won` (they hit the opponent), `offstage`
//!   (they went off the stage or to the ledge; the opponent doing so is `opponent backed off`),
//!   `died`, or `game end`.

use super::situation::LEDGE_ZONE;
use super::{Control, Corner, duel};
use crate::events::{Ctx, states};
use crate::stats::state::{is_dead, is_down, is_punished, is_teching};

/// Units closer to the middle that hold the centre (level players hold neither).
pub const TIE: f32 = 2.0;
/// Cornered frames in a row that make a corner.
pub const CORNER_MIN: usize = 15;

const RESPAWN: [u16; 2] = [states::RESPAWN_PLATFORM, states::RESPAWN_PLATFORM_WAIT];
const LEDGE_STATES: std::ops::RangeInclusive<u16> = states::LEDGE_CATCH..=states::LEDGE_JUMP_2;

/// Why a player isn't in neutral at a frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Out {
    Dead,
    Punished,
    Offstage,
}

fn out(cx: &Ctx, p: u8, i: usize) -> Option<Out> {
    let (Some(q), Some(stage)) = (cx.post(i, p), cx.edges) else {
        return Some(Out::Dead);
    };
    if is_dead(q.state) || RESPAWN.contains(&q.state) {
        Some(Out::Dead)
    } else if is_punished(q.state) || is_down(q.state) || is_teching(q.state) {
        Some(Out::Punished)
    } else if stage.offstage(q.x, q.y) || LEDGE_STATES.contains(&q.state) {
        Some(Out::Offstage)
    } else {
        None
    }
}

pub(super) fn analyze(cx: &Ctx) -> (Vec<Control>, Vec<Corner>) {
    let (Some((a, b)), Some(stage)) = (duel(cx), cx.edges) else {
        return (Vec::new(), Vec::new());
    };
    let mut control = [a, b].map(|port| Control {
        port,
        ..Control::default()
    });
    let mut corners = Vec::new();
    let edge = stage.half * (1.0 - LEDGE_ZONE);
    let x = |p: u8, i: usize| cx.post(i, p).map_or(0.0, |q| q.x);
    let neutral = |i: usize| out(cx, a, i).is_none() && out(cx, b, i).is_none();
    let cornered = |p: u8, o: u8, i: usize| {
        let (xp, xo) = (x(p, i), x(o, i));
        neutral(i) && xp.abs() >= edge && xp * xo > 0.0 && xo.abs() < xp.abs()
    };
    for (n, (p, o)) in [(a, b), (b, a)].into_iter().enumerate() {
        let Some(c) = control.get_mut(n) else { continue };
        let mut since: Option<usize> = None;
        for i in 0..=cx.len() {
            if i < cx.len() && neutral(i) {
                c.neutral_frames += 1;
                if x(p, i).abs() + TIE < x(o, i).abs() {
                    c.centre_frames += 1;
                }
            }
            let now = i < cx.len() && cornered(p, o, i);
            c.cornered_frames += u32::from(now);
            match (since, now) {
                (None, true) => since = Some(i),
                (Some(start), false) => {
                    since = None;
                    if i - start < CORNER_MIN {
                        continue;
                    }
                    let (exit, how) = exit(cx, p, o, start, i, edge);
                    c.corners += 1;
                    c.escapes += u32::from(exit == "escaped" || exit == "won");
                    corners.push(Corner {
                        port: p,
                        frame: cx.frame(start),
                        frame_end: cx.frame(i.min(cx.len().saturating_sub(1))),
                        exit: exit.to_string(),
                        how: how.map(str::to_string),
                    });
                }
                _ => {}
            }
        }
    }
    corners.sort_by_key(|k| (k.frame, k.port));
    (control.to_vec(), corners)
}

/// How `p`'s corner from `start` ended at frame index `e`.
fn exit(cx: &Ctx, p: u8, o: u8, start: usize, e: usize, edge: f32) -> (&'static str, Option<&'static str>) {
    if e >= cx.len() {
        return ("game end", None);
    }
    match (out(cx, p, e), out(cx, o, e)) {
        (Some(Out::Dead), _) => return ("died", None),
        (Some(Out::Punished), _) => return ("hit", None),
        (Some(Out::Offstage), _) => return ("offstage", None),
        (None, Some(Out::Dead | Out::Punished)) => return ("won", None),
        (None, Some(Out::Offstage)) => return ("escaped", Some("opponent backed off")),
        (None, None) => {}
    }
    let (Some(at_start), Some(q), Some(other)) = (cx.post(start, p), cx.post(e, p), cx.post(e, o)) else {
        return ("escaped", None);
    };
    // Positions along the ledge's direction: larger is closer to the ledge.
    let dir = at_start.x.signum();
    let how = if q.x * dir <= other.x * dir {
        let rolled =
            (e.saturating_sub(3)..=e).any(|k| cx.post(k, p).is_some_and(|r| matches!(r.state, 0xe9 | 0xea)));
        if q.airborne == Some(true) {
            "jumped over"
        } else if rolled {
            "rolled"
        } else {
            "ran past"
        }
    } else if q.x.abs() < edge {
        "walked out"
    } else {
        "opponent backed off"
    };
    ("escaped", Some(how))
}
