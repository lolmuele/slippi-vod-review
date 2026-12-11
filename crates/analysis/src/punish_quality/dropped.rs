//! Dropped punishes: a conversion that didn't kill, after whose last hit the defender was in one
//! of these spots and the attacker didn't hit or grab them before they were safe again:
//!
//! - **missed tech**: they hit the ground without teching within [`TECH_WITHIN`] frames of the last
//!   hit; safe once they're up (out of the lying and get-up states) plus [`FOLLOW`] frames.
//! - **offstage**: within [`OFFSTAGE_WITHIN`] frames they were offstage and helpless (no jump left,
//!   or in the helpless fall after a recovery move); safe once back on the stage or the ledge.
//!   Not if they died.
//! - **regrab missed**: the conversion ended with a throw and the attacker went for a grab within
//!   [`REGRAB_WITHIN`] frames of the throw that didn't catch them within [`FOLLOW`] frames.
//!
//! The earliest of these is the conversion's one dropped punish. The search stops at the next
//! conversion either player starts.

use super::Dropped;
use crate::events::{Ctx, states};
use crate::stats::state::{DOWN_END, DOWN_START, is_dead, is_grabbed};
use crate::stats::{Conversion, Stats};

/// Frames after the last hit in which a missed tech counts.
pub const TECH_WITHIN: usize = 120;
/// Frames after the last hit in which being helpless offstage counts.
pub const OFFSTAGE_WITHIN: usize = 300;
/// Frames after the throw in which a grab is a regrab.
pub const REGRAB_WITHIN: usize = 45;
/// Frames after getting up (or after the regrab started) a follow-up still counts.
pub const FOLLOW: usize = 20;

const THROWS: std::ops::RangeInclusive<u8> = 53..=56;
const GRAB: u16 = 0xd4;
const DASH_GRAB: u16 = 0xd6;

pub(super) fn detect(cx: &Ctx, stats: &Stats) -> Vec<Dropped> {
    let starts: Vec<usize> = stats
        .conversions
        .iter()
        .filter_map(|c| super::index(cx, c.combo.start_frame))
        .collect();
    let mut out: Vec<Dropped> = stats
        .conversions
        .iter()
        .filter(|c| !c.combo.did_kill)
        .filter_map(|c| dropped(cx, c, &starts))
        .collect();
    out.sort_by_key(|d| (d.frame, d.attacker));
    out
}

/// `attacker` hits or grabs `defender` somewhere in `from..=to`.
fn followed(cx: &Ctx, attacker: u8, defender: u8, from: usize, to: usize) -> bool {
    (from.max(1)..=to.min(cx.len().saturating_sub(1))).any(|j| {
        cx.hit_by(j, defender).is_some_and(|(h, _)| h == attacker)
            || (cx.post(j, defender).is_some_and(|q| is_grabbed(q.state))
                && cx.post(j - 1, defender).is_some_and(|q| !is_grabbed(q.state)))
    })
}

fn dropped(cx: &Ctx, c: &Conversion, starts: &[usize]) -> Option<Dropped> {
    let combo = &c.combo;
    let (a, d) = (combo.last_hit_by, combo.player_index);
    let last = combo.moves.last()?;
    let t = super::index(cx, last.frame)?;
    let start = super::index(cx, combo.start_frame)?;
    let next = starts
        .iter()
        .copied()
        .filter(|&s| s > start)
        .min()
        .unwrap_or(cx.len());
    let limit = |n: usize| {
        (t + n)
            .min(next.saturating_sub(1))
            .min(cx.len().saturating_sub(1))
    };
    let state = |j: usize| cx.post(j, d).map_or(0, |q| q.state);
    let make = |kind: &str, at: usize, until: usize| Dropped {
        frame: combo.start_frame,
        attacker: a,
        defender: d,
        last_hit: last.frame,
        kind: kind.to_string(),
        at: cx.frame(at),
        until: cx.frame(until.min(cx.len().saturating_sub(1))),
        percent: cx.post(at, d).map_or(0.0, |q| q.percent),
    };
    let mut found: Vec<Dropped> = Vec::new();

    // A missed tech.
    if let Some(m) =
        (t + 1..=limit(TECH_WITHIN)).find(|&j| matches!(state(j), states::DOWN_UP | states::DOWN_DOWN))
    {
        let up = (m..cx.len())
            .find(|&j| !(DOWN_START..=DOWN_END).contains(&state(j)))
            .unwrap_or(cx.len());
        if up < cx.len() && !is_dead(state(up)) && !followed(cx, a, d, m, up + FOLLOW) {
            found.push(make("missed tech", m, up));
        }
    }

    // Helpless offstage, back without being touched.
    if let Some(stage) = cx.edges {
        let helpless = |j: usize| {
            cx.post(j, d).is_some_and(|q| {
                stage.offstage(q.x, q.y)
                    && !is_dead(q.state)
                    && (q.jumps_left == Some(0)
                        || (states::SPECIAL_FALL_FIRST..=states::SPECIAL_FALL_LAST).contains(&q.state))
            })
        };
        if let Some(h) = (t + 1..=limit(OFFSTAGE_WITHIN)).find(|&j| helpless(j)) {
            let back = (h..cx.len()).find(|&j| {
                cx.post(j, d).is_some_and(|q| {
                    is_dead(q.state) || states::hanging(q.state) || !stage.offstage(q.x, q.y)
                })
            });
            if let Some(b) = back
                && !is_dead(state(b))
                && !followed(cx, a, d, t + 1, b)
            {
                found.push(make("offstage", h, b));
            }
        }
    }

    // A regrab that missed.
    if THROWS.contains(&last.move_id) {
        let grab = (t + 1..=limit(REGRAB_WITHIN)).find(|&j| {
            cx.post(j, a).is_some_and(|q| matches!(q.state, GRAB | DASH_GRAB))
                && cx
                    .post(j - 1, a)
                    .is_some_and(|q| !matches!(q.state, GRAB | DASH_GRAB))
        });
        if let Some(g) = grab
            && !followed(cx, a, d, t + 1, g + FOLLOW)
        {
            found.push(make("regrab missed", g, g + FOLLOW));
        }
    }

    found.into_iter().min_by_key(|x| x.at)
}
