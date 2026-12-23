//! How safe a move is on a shield, and what the one shielding could do about it.
//!
//! After a blocked hit both stand still equally long (hitlag), then the shield holds its owner in
//! stun ([`stun`]) while the attacker finishes the move or lands. [`advantage`] is who can act first,
//! and by how much. If the attacker is `n` frames late, whatever the other hits with within `n` frames
//! can't be shielded any more ([`punish`]).
//!
//! **What isn't in it:** reach and the push of the blow (a safe distance can make an unsafe move
//! safe), light shields (longer stun), shield drops, powershields, and moves that go stale (less stun).
//!
//! **Checked** on 150 real games: of 497 blocked hits by moves with one set of hitboxes, 480 let the
//! defender act on exactly the frame computed here.

use super::{Character, Move};
use serde::{Deserialize, Serialize};

/// The catch of a standing grab, and the smashes and aerials looked at from the shield.
const CATCH: u16 = 212;
const UP_SMASH: u16 = 63;
const AERIALS: std::ops::RangeInclusive<u16> = 65..=69;

/// Frames a fully pressed shield is stunned by a hit of `damage` percent (the community's formula,
/// `(0.45 · damage + 2) · 200/201`, rounded down).
pub fn stun(damage: u16) -> u32 {
    ((9 * u32::from(damage) + 40) * 10) / 201
}

/// How the attacker gets out of the move.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ending {
    /// It runs on until it can be cut short or ends.
    Out,
    /// An aerial lands instead of its frame `on` (right after the hit when that is earlier).
    Lands { on: u32, l_cancelled: bool },
}

/// How many frames the attacker can act before the defender once the hit at the move's frame `hit` was
/// blocked; negative: after. `None` when the move doesn't hit then, or grabs.
pub fn advantage(attacker: &Character, m: &Move, hit: u32, ending: Ending) -> Option<i32> {
    let damage = m.hit_at(hit)?.damage();
    if damage == 0 {
        return None;
    }
    let stun = stun(damage) as i32;
    // frames from the hit until the attacker acts, and until the defender does: the stun and one more
    let busy = match ending {
        Ending::Out => m.free().saturating_sub(hit).max(1),
        Ending::Lands { on, l_cancelled } => {
            let on = on.max(hit + 1);
            let lag = if m.lands_with_lag(on) {
                attacker.landing_lag_of(m.state, l_cancelled)?
            } else {
                attacker.landing
            };
            on - hit + lag
        }
    };
    Some(stun + 1 - busy as i32)
}

/// The best the move can do on a shield: with the last frame of each hit, and for an aerial landing right
/// after it, L-cancelled.
pub fn best(attacker: &Character, m: &Move) -> Option<i32> {
    let lands = super::aerial(&m.name).is_some();
    let of = |hit: u32| {
        let ending = if lands {
            Ending::Lands {
                on: hit + 1,
                l_cancelled: true,
            }
        } else {
            Ending::Out
        };
        advantage(attacker, m, hit, ending)
    };
    m.hits.iter().filter_map(|h| of(h.last)).max()
}

/// Something to do straight out of a shield.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FromShield {
    pub how: How,
    /// The action state that hits.
    pub state: u16,
    /// The frame it hits on, from the first one the defender can act on.
    pub frames: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum How {
    Grab,
    /// Up smash, cutting the jumpsquat short.
    UpSmash,
    /// Up special, cutting the jumpsquat short.
    UpSpecial,
    /// A jump and an aerial at once.
    Aerial,
    /// A jump and the down special at once (a shine).
    DownSpecial,
}

/// Everything `c` can hit with straight out of a shield, the fastest first.
pub fn from_shield(c: &Character) -> Vec<FromShield> {
    let mut out = Vec::new();
    let mut add = |how, m: Option<&Move>, before: u32| {
        // (only what hits by itself; a special that starts with a part that doesn't is slower)
        if let Some((m, startup)) = m.and_then(|m| Some((m, m.startup()?))) {
            out.push(FromShield {
                how,
                state: m.state,
                frames: before + startup,
            });
        }
    };
    add(How::Grab, c.state(CATCH), 0);
    // (a jumpsquat is cut short from its second frame on)
    add(How::UpSmash, c.state(UP_SMASH), 1);
    add(How::UpSpecial, c.own("SpecialHi"), 1);
    for state in AERIALS {
        add(How::Aerial, c.state(state), c.jumpsquat);
    }
    add(How::DownSpecial, c.own("SpecialAirLw"), c.jumpsquat);
    out.sort_by_key(|o| o.frames);
    out
}

/// The fastest thing `defender` could have hit the attacker with who can act `advantage` frames before
/// them; `None` when nothing is fast enough. Doesn't know whether it would have reached.
pub fn punish(defender: &Character, advantage: i32) -> Option<FromShield> {
    let late = u32::try_from(-advantage).ok()?;
    from_shield(defender).into_iter().find(|o| o.frames <= late)
}
