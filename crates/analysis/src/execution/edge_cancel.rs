//! `edge-cancel`: sliding off the stage's edge during an aerial's landing lag.
//!
//! Looked at on the first frame of an aerial landing (`frame`) on the main stage within
//! [`RANGE`] units of a ledge, moving towards it:
//! - **Success**: the landing ends in the air (falling or teetering, as slippi-js counts it)
//!   before its landing lag is over (the lag the character's aerial has, L-cancelled or not, as
//!   the game judged it).
//! - **Miss `stayed`**: the landing lag ran out on the stage.
//! - Not judged when a hit or grab ends the landing.
//! - Platforms' edges aren't judged; needs a legal stage.
//!
//! `data`: `aerial`, `toLedge` (units from the ledge on landing), `landingFrames` (how long the
//! landing lasted), `lag` (the landing lag that applied).

use super::input::{View, round1};
use super::{Draft, EDGE_CANCEL, frames, name};
use crate::events::edges;
use crate::stats::framedata::{Aerial, landing_lag};
use crate::stats::state::{FALL, TEETER, is_dead, is_punished};

/// Units from the ledge within which a landing can be edge-cancelled.
pub const RANGE: f32 = 10.0;

pub(crate) fn aerial(state: u16) -> Option<(Aerial, &'static str)> {
    Some(match state {
        0x46 => (Aerial::Nair, "nair"),
        0x47 => (Aerial::Fair, "fair"),
        0x48 => (Aerial::Bair, "bair"),
        0x49 => (Aerial::Uair, "uair"),
        0x4a => (Aerial::Dair, "dair"),
        _ => return None,
    })
}

pub(super) fn check(v: &View, out: &mut Vec<super::Attempt>) {
    let Some(stage) = edges(v.game.stage) else {
        return;
    };
    for i in 1..v.len() {
        let (Some(prev), Some(cur)) = (v.post(i - 1), v.post(i)) else {
            continue;
        };
        let Some((which, what)) = aerial(cur.state) else {
            continue;
        };
        if prev.state == cur.state || (cur.y - stage.y).abs() > 1.0 {
            continue;
        }
        let to_ledge = stage.half - cur.x.abs();
        let outward = (cur.x - prev.x) * cur.x.signum() > 0.0;
        if !(0.0..=RANGE).contains(&to_ledge) || !outward {
            continue;
        }
        let Some((lag, l_cancelled)) = landing_lag(cur.character, which) else {
            continue;
        };
        let lag = if cur.l_cancel == Some(1) { l_cancelled } else { lag };
        let end = v.state_end(i);
        if end >= v.len() {
            continue;
        }
        // Hit or grabbed out of the landing: it shows nothing.
        if v.post(end)
            .is_some_and(|p| is_punished(p.state) || is_dead(p.state))
        {
            continue;
        }
        let landing = (end - i) as u32;
        let slid = v
            .post(end)
            .is_some_and(|p| p.state == FALL || p.state == TEETER || p.airborne == Some(true));
        let who = name(v.game, v.port);
        let mut n = Draft::new(EDGE_CANCEL, v, i, String::new());
        n.frame_end = Some(v.frame(end));
        n.data = serde_json::json!({
            "aerial": what, "toLedge": round1(f64::from(to_ledge)), "landingFrames": landing, "lag": lag,
        });
        if slid && landing < lag {
            n.text = format!(
                "{who} edge-cancelled {what}: off the edge after {} of {lag}",
                frames(landing)
            );
        } else if !slid {
            n.miss = Some("stayed");
            n.off_by = None;
            n.text = format!(
                "{who} landed {what} {:.0} units from the ledge, moving towards it, and stayed on the stage",
                to_ledge
            );
        } else {
            continue;
        }
        out.push(n.into());
    }
}
