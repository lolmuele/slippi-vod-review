//! Action counts: wavedashes, dash dances, L-cancels, techs, grabs, attacks, …
//!
//! Ported from slippi-js v9.1.3 (`src/common/stats/actions.ts`), <https://github.com/project-slippi/slippi-js>,
//! © Project Slippi contributors, LGPL-3.0-or-later; this port is distributed under GPL-3.0-or-later.
//!
//! An action is counted on the frame it starts: when the action state changes, or the same state
//! starts over (its frame counter goes down).

use super::framedata::{Aerial, landing_lag};
use super::state::*;
use super::{ActionCounts, Game, singles_permutations};

/// Frames looked back from a special landing for the air dodge / jump that started a wavedash.
const WAVEDASH_LOOKBACK: usize = 15;

struct PlayerActions {
    counts: ActionCounts,
    /// Action state, frame counter and y position on every frame so far.
    animations: Vec<u16>,
    counters: Vec<Option<f32>>,
    positions_y: Vec<f32>,
    last_l_cancel_status: u8,
    /// Index in `animations` of the last air dodge already taken back by a wavedash/waveland.
    last_handled_air_dodge: Option<usize>,
}

pub fn compute(game: &Game) -> Vec<ActionCounts> {
    let perms = singles_permutations(game);
    let mut players: Vec<PlayerActions> = perms
        .iter()
        .map(|&(player, _)| PlayerActions {
            counts: ActionCounts {
                player_index: player,
                ..ActionCounts::default()
            },
            animations: Vec::new(),
            counters: Vec::new(),
            positions_y: Vec::new(),
            last_l_cancel_status: 0,
            last_handled_air_dodge: None,
        })
        .collect();

    for frame in &game.frames {
        for (&(player, opponent), p) in perms.iter().zip(players.iter_mut()) {
            let (Some(me), Some(opp)) = (frame.player(player), frame.player(opponent)) else {
                continue;
            };
            step(p, &me.post, &opp.post);
        }
    }
    players.into_iter().map(|p| p.counts).collect()
}

fn is_rolling(a: u16) -> bool {
    a == ROLL_BACKWARD || a == ROLL_FORWARD
}

/// Grab pull, wait, pummel and throws.
fn is_grab_action(a: u16) -> bool {
    a > GRAB && a <= THROW_DOWN && a != DASH_GRAB
}

fn is_grabbing(a: u16) -> bool {
    a == GRAB || a == DASH_GRAB
}

fn is_aerial_landing(a: u16) -> bool {
    (AERIAL_LANDING_START..=AERIAL_LANDING_END).contains(&a)
}

fn landing_aerial(a: u16) -> Option<Aerial> {
    Some(match a {
        AERIAL_NAIR_LANDING => Aerial::Nair,
        AERIAL_FAIR_LANDING => Aerial::Fair,
        AERIAL_BAIR_LANDING => Aerial::Bair,
        AERIAL_UAIR_LANDING => Aerial::Uair,
        AERIAL_DAIR_LANDING => Aerial::Dair,
        _ => return None,
    })
}

fn is_wavedash_initiation(a: u16) -> bool {
    a == AIR_DODGE || (CONTROLLED_JUMP_START..=CONTROLLED_JUMP_END).contains(&a)
}

/// Frames the previous action lasted (the last entry is the current action's first frame).
fn prev_animation_length(animations: &[u16]) -> u32 {
    let Some(start) = animations.len().checked_sub(2) else {
        return 0;
    };
    let a = animations[start];
    animations[..=start].iter().rev().take_while(|&&x| x == a).count() as u32
}

fn step(p: &mut PlayerActions, me: &super::Post, opp: &super::Post) {
    let cur = me.state;
    p.animations.push(cur);
    p.counters.push(me.state_age);
    p.positions_y.push(me.y);

    let n = p.animations.len();
    let prev = n.checked_sub(2).map(|i| p.animations[i]);
    let prev_counter = n.checked_sub(2).and_then(|i| p.counters[i]);
    let restarted = matches!((prev_counter, me.state_age), (Some(b), Some(c)) if b > c);
    // Not a new action unless the state changed or started over.
    if prev == Some(cur) && !restarted {
        return;
    }
    let prev_is = |f: fn(u16) -> bool| prev.is_some_and(f);
    let c = &mut p.counts;

    let last3 = &p.animations[n.saturating_sub(3)..];
    if last3 == [DASH, TURN, DASH] {
        c.dash_dance_count += 1;
    }
    if is_rolling(cur) {
        c.roll_count += 1;
    }
    if cur == SPOT_DODGE {
        c.spot_dodge_count += 1;
    }
    if cur == AIR_DODGE {
        c.air_dodge_count += 1;
    }
    if cur == CLIFF_CATCH {
        c.ledgegrab_count += 1;
    }
    if cur == TAUNT_LEFT || cur == TAUNT_RIGHT {
        c.taunt_count += 1;
    }

    // Grabs: a grab that goes on to pull, pummel or throw succeeded.
    if prev_is(is_grabbing) {
        if is_grab_action(cur) {
            c.grab_count.success += 1;
        } else {
            c.grab_count.fail += 1;
        }
    }
    if cur == DASH_GRAB && prev == Some(ATTACK_DASH) {
        c.attack_count.dash -= 1; // a boost grab isn't a dash attack
    }

    let a = &mut c.attack_count;
    match cur {
        ATTACK_JAB1 => a.jab1 += 1,
        ATTACK_JAB2 => a.jab2 += 1,
        ATTACK_JAB3 => a.jab3 += 1,
        ATTACK_JABM => a.jabm += 1,
        ATTACK_DASH => a.dash += 1,
        ATTACK_FTILT_START..=ATTACK_FTILT_END => a.ftilt += 1,
        ATTACK_UTILT => a.utilt += 1,
        ATTACK_DTILT => a.dtilt += 1,
        ATTACK_FSMASH_START..=ATTACK_FSMASH_END => a.fsmash += 1,
        ATTACK_USMASH => a.usmash += 1,
        ATTACK_DSMASH => a.dsmash += 1,
        AERIAL_NAIR => a.nair += 1,
        AERIAL_FAIR => a.fair += 1,
        AERIAL_BAIR => a.bair += 1,
        AERIAL_UAIR => a.uair += 1,
        AERIAL_DAIR => a.dair += 1,
        _ => {}
    }
    if me.character == INTERNAL_GAME_AND_WATCH {
        match cur {
            GNW_JAB1 => a.jab1 += 1,
            GNW_JABM => a.jabm += 1,
            GNW_DTILT => a.dtilt += 1,
            GNW_FSMASH => a.fsmash += 1,
            GNW_NAIR => a.nair += 1,
            GNW_BAIR => a.bair += 1,
            GNW_UAIR => a.uair += 1,
            _ => {}
        }
    }
    if me.character == INTERNAL_PEACH && (PEACH_FSMASH1..=PEACH_FSMASH3).contains(&cur) {
        a.fsmash += 1;
    }

    match cur {
        THROW_UP => c.throw_count.up += 1,
        THROW_FORWARD => c.throw_count.forward += 1,
        THROW_DOWN => c.throw_count.down += 1,
        THROW_BACK => c.throw_count.back += 1,
        _ => {}
    }

    // Techs, "in" and "away" relative to the opponent.
    let opponent_dir = if me.x > opp.x { -1.0 } else { 1.0 };
    let facing_opponent = me.direction == opponent_dir;
    let t = &mut c.ground_tech_count;
    match cur {
        TECH_MISS_DOWN | TECH_MISS_UP => t.fail += 1,
        FORWARD_TECH if facing_opponent => t.toward += 1,
        FORWARD_TECH => t.away += 1,
        BACKWARD_TECH if facing_opponent => t.away += 1,
        BACKWARD_TECH => t.toward += 1,
        NEUTRAL_TECH => t.neutral += 1,
        WALL_TECH => c.wall_tech_count.success += 1,
        MISSED_WALL_TECH => c.wall_tech_count.fail += 1,
        _ => {}
    }

    if is_aerial_landing(cur) {
        match me.l_cancel {
            Some(1) => c.l_cancel_count.success += 1,
            Some(2) => c.l_cancel_count.fail += 1,
            _ => {}
        }
    }

    // Edge cancels: an aerial landing that ends by falling off (or teetering on) the edge.
    if let Some(prev) = prev
        && (cur == FALL || cur == TEETER)
        && let Some(aerial) = landing_aerial(prev)
        && let Some((lag, l_cancelled_lag)) = landing_lag(me.character, aerial)
    {
        let landing_frames = prev_animation_length(&p.animations);
        // Only a success if an L-cancel wouldn't have been faster.
        if landing_frames < l_cancelled_lag {
            c.edge_cancel_count.success += 1;
        } else if landing_frames < lag {
            c.edge_cancel_count.slow += 1;
        }
        // An edge cancel isn't a missed L-cancel.
        if landing_frames <= l_cancelled_lag && p.last_l_cancel_status == 2 {
            c.l_cancel_count.fail -= 1;
        }
    }

    wavedash(p);

    if let Some(s) = me.l_cancel
        && s > 0
    {
        p.last_l_cancel_status = s;
    }
}

/// A special landing right after an air dodge or jump: a wavedash (from a jump that stayed
/// low) or a waveland. Air dodges used for them are taken back off the air dodge count.
fn wavedash(p: &mut PlayerActions) {
    let n = p.animations.len();
    let cur = p.animations[n - 1];
    let prev = n.checked_sub(2).map(|i| p.animations[i]);
    if cur != LANDING_FALL_SPECIAL || !prev.is_some_and(is_wavedash_initiation) {
        return;
    }

    let from = n.saturating_sub(WAVEDASH_LOOKBACK);
    let recent = &p.animations[from..];
    let has = |a: u16| recent.contains(&a);
    let mut distinct: Vec<u16> = recent.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    // The most recent air dodge in the window; each one is taken back at most once.
    let air_dodge = (from..n).rev().find(|&i| p.animations[i] == AIR_DODGE);
    let unhandled = |i: usize| p.last_handled_air_dodge.is_none_or(|h| i > h);

    if distinct.len() == 2 && has(AIR_DODGE) {
        // Only air dodge, then the landing: a very late landing that really was an air dodge.
        if air_dodge.is_some() {
            p.last_handled_air_dodge = air_dodge;
        }
        return;
    }

    let c = &mut p.counts;
    if has(AIR_DODGE)
        && let Some(i) = air_dodge
        && unhandled(i)
    {
        c.air_dodge_count -= 1;
        p.last_handled_air_dodge = Some(i);
    }

    if has(ACTION_KNEE_BEND) {
        // A jump started recently: a wavedash, unless the player spent 5+ frames airborne and
        // their height changed (jumping to a platform and wavelanding there).
        let jump_frames = recent
            .iter()
            .filter(|&&a| a > CONTROLLED_JUMP_START && a <= CONTROLLED_JUMP_END)
            .count();
        let ys = &p.positions_y[from..];
        let knee_bend = recent.iter().rposition(|&a| a == ACTION_KNEE_BEND);
        let changed_y = match (ys.last(), knee_bend.and_then(|k| ys.get(k))) {
            (Some(&land), Some(&start)) => (f64::from(land) - f64::from(start)).abs() > 0.1,
            _ => false,
        };
        if jump_frames >= 5 && changed_y {
            c.waveland_count += 1;
        } else {
            c.wavedash_count += 1;
        }
    } else {
        c.waveland_count += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previous_action_length_counts_back_to_the_change() {
        assert_eq!(prev_animation_length(&[1, 2, 2, 2, 3]), 3);
        assert_eq!(prev_animation_length(&[2, 3]), 1);
        assert_eq!(prev_animation_length(&[3]), 0);
    }
}
