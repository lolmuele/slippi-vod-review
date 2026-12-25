//! Classifying how a neutral exchange was won.
//!
//! The openings are 5.0's conversions with a `neutral-win` opening (one per conversion) or a
//! `trade` (one per pair, the lower port as attacker). `h` is the conversion's first frame (the
//! defender's first frame hit or grabbed); "before" is frame `h − 1`. The first class that fits:
//!
//! 1. **trade**: 5.0 says both started a conversion on the same frame.
//! 2. **projectile**: the first move is a special (neutral, side, up or down B) and either the
//!    players were more than [`PROJECTILE_RANGE`] apart or the attacker wasn't in a special move
//!    any more (the projectile was out on its own).
//! 3. **out-of-shield**: the attacker was shielding (or in shieldstun) in the [`OOS_WITHIN`]
//!    frames before; detail `grab` if the first move is a pummel or throw, else `attack`.
//! 4. **whiff-punish**: the defender was in an attack, an aerial's landing lag, a special landing,
//!    a special move (not Puff's or Kirby's mid-air jumps), a roll, spot dodge, air dodge or a
//!    grab on the frame before the attacker's hitting move started (the state the attacker hit
//!    from, walked back to its first frame), or before the hit in one that started no later than
//!    that move: the attacker went for a commitment that missed, even if the hit lands just after
//!    it ended. Detail: what it was.
//! 5. **approach**: over the [`LOOK_BACK`] frames before the hit, the attacker moved at least
//!    [`APPROACH_MIN`] units towards the defender, and at least as far as the defender moved
//!    towards them; detail `aerial` if the attacker was in the air before the hit, else `dash-in`.
//! 6. **ran-into**: the defender moved at least [`APPROACH_MIN`] towards the attacker instead.
//! 7. **other**: neither moved in that much.

use super::situation::{airborne, at, position, reset};
use super::{Opening, Side, state_start};
use crate::events::{Ctx, states};
use crate::stats::state::{GUARD_END, GUARD_START};
use crate::stats::{OpeningType, Stats};
use svr_core::melee;
use svr_core::types::GameEvent;

/// Units between the players beyond which a special move's hit is a projectile.
pub const PROJECTILE_RANGE: f32 = 30.0;
/// Frames before the hit in which shielding makes it an out-of-shield option.
pub const OOS_WITHIN: usize = 15;
/// Frames before the hit looked at for who moved in.
pub const LOOK_BACK: usize = 20;
/// Units moved towards the other player that make an approach (or running into a move).
pub const APPROACH_MIN: f32 = 8.0;

const SPECIAL_MOVES: std::ops::RangeInclusive<u8> = 18..=21;
const GRAB_MOVES: std::ops::RangeInclusive<u8> = 52..=56;

pub(super) fn analyze(cx: &Ctx, stats: &Stats, events: &[GameEvent]) -> Vec<Opening> {
    let mut out = Vec::new();
    for c in &stats.conversions {
        let combo = &c.combo;
        let (a, d) = (combo.last_hit_by, combo.player_index);
        let trade = match c.opening_type {
            OpeningType::NeutralWin => false,
            OpeningType::Trade if a < d => true,
            _ => continue,
        };
        let Some(first) = combo.moves.first() else {
            continue;
        };
        let h = at(cx, combo.start_frame);
        let before = h.saturating_sub(1);
        let (class, detail) = if trade {
            ("trade", None)
        } else {
            classify(cx, a, d, h, first.move_id)
        };
        let side = |p: u8| Side {
            position: position(cx, p, before).to_string(),
            airborne: airborne(cx, p, before),
        };
        out.push(Opening {
            frame: combo.start_frame,
            attacker: a,
            defender: d,
            trade,
            class: class.to_string(),
            detail: detail.map(str::to_string),
            first_move: melee::move_name(first.move_id).to_string(),
            hits: u32::try_from(combo.moves.len()).unwrap_or(u32::MAX),
            damage: crate::events::round1((combo.current_percent - combo.start_percent).max(0.0) as f32),
            kill: combo.did_kill,
            attacker_side: side(a),
            defender_side: side(d),
            reset: reset(stats, events, combo.start_frame).to_string(),
        });
    }
    out.sort_by_key(|o| (o.frame, o.attacker));
    out
}

/// The class and detail of an opening by `a` on `d` whose first hit is at frame index `h`.
pub(super) fn classify(
    cx: &Ctx,
    a: u8,
    d: u8,
    h: usize,
    move_id: u8,
) -> (&'static str, Option<&'static str>) {
    let before = h.saturating_sub(1);
    let (Some(pa), Some(pd)) = (cx.post(before, a), cx.post(before, d)) else {
        return ("other", None);
    };

    if SPECIAL_MOVES.contains(&move_id) {
        let far = (pa.x - pd.x).hypot(pa.y - pd.y) > PROJECTILE_RANGE;
        let in_special = cx
            .post(h, a)
            .is_some_and(|q| q.state >= states::FIRST_CHARACTER_STATE);
        if far || !in_special {
            return ("projectile", None);
        }
    }

    let shielded = (h.saturating_sub(OOS_WITHIN)..h).any(|k| {
        cx.post(k, a)
            .is_some_and(|q| (GUARD_START..=GUARD_END).contains(&q.state))
    });
    if shielded {
        let grab = GRAB_MOVES.contains(&move_id);
        return ("out-of-shield", Some(if grab { "grab" } else { "attack" }));
    }

    // The defender was stuck in a commitment when the attacker's move started: on the frame
    // before it, or (a commitment that started no later) on the frame before the hit.
    let move_start = state_start(cx, a, before);
    let stuck_at = |k: usize| {
        let s = cx.post(k, d)?;
        committed(s.character, s.state).filter(|_| state_start(cx, d, k) <= move_start)
    };
    if let Some(what) = stuck_at(move_start.saturating_sub(1)).or_else(|| stuck_at(before)) {
        return ("whiff-punish", Some(what));
    }

    let from = h.saturating_sub(LOOK_BACK);
    let towards = |me: u8, them: u8| -> f32 {
        let (Some(start), Some(end), Some(other)) =
            (cx.post(from, me), cx.post(before, me), cx.post(from, them))
        else {
            return 0.0;
        };
        (end.x - start.x) * (other.x - start.x).signum()
    };
    let (da, dd) = (towards(a, d), towards(d, a));
    if da >= APPROACH_MIN && da >= dd {
        let how = if airborne(cx, a, before) {
            "aerial"
        } else {
            "dash-in"
        };
        return ("approach", Some(how));
    }
    if dd >= APPROACH_MIN {
        return ("ran-into", None);
    }
    ("other", None)
}

/// What a state commits the player to, if it's one a whiff punish punishes.
fn committed(character: u8, s: u16) -> Option<&'static str> {
    if states::multi_jump(character, s) || states::floating(character, s) {
        return None;
    }
    Some(match s {
        0x2c..=0x40 => "attack",
        0x41..=0x45 => "aerial",
        0x46..=0x4a => "aerial landing",
        0x2b => "special landing",
        0xe9 | 0xea => "roll",
        0xeb => "spot dodge",
        states::AIR_DODGE => "air dodge",
        0xd4..=0xd6 => "grab",
        s if s >= states::FIRST_CHARACTER_STATE => "special",
        _ => return None,
    })
}
