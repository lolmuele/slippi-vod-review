//! Conversions (punishes, with their opening type) and combos.
//!
//! Ported from slippi-js v9.1.3 (`src/common/stats/conversions.ts` and `combos.ts`),
//! <https://github.com/project-slippi/slippi-js>, © Project Slippi contributors, LGPL-3.0-or-later;
//! this port is distributed under GPL-3.0-or-later.
//!
//! Both follow hits of one player on the other. They differ in when they end:
//! - a **conversion** ends when the opponent dies, or has been in control (standing, crouching,
//!   attacking on the ground, grabbing) for more than 45 frames;
//! - a **combo** ends when the opponent dies, or has been out of hitstun, grabs, techs, knockdowns
//!   and dying for more than 45 frames.

use super::state::{
    COMBO_STRING_RESET_FRAMES, PUNISH_RESET_FRAMES, is_dead, is_down, is_in_control, is_punished, is_teching,
};
use super::{Combo, Conversion, Game, GameFrame, MoveLanded, OpeningType, Post, singles_permutations};
use std::collections::HashMap;
use svr_core::Frame;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Conversion,
    Combo,
}

/// Per attacker/victim pair, while following hits.
#[derive(Default)]
struct Tracker {
    /// Index of the open combo/conversion in the output.
    open: Option<usize>,
    /// Index of the current move in the open one's `moves`.
    current_move: Option<usize>,
    reset_counter: u32,
    /// The attacker's action state when its last hit connected; a new hit in a different
    /// action (or the same action started again) is a new move.
    last_hit_animation: Option<u16>,
}

/// Follow every 1v1 pair over the game. Returns combos in the order they started.
fn track(game: &Game, kind: Kind) -> Vec<Combo> {
    let perms = singles_permutations(game);
    let mut out: Vec<Combo> = Vec::new();
    let mut trackers: Vec<Tracker> = perms.iter().map(|_| Tracker::default()).collect();

    for (i, frame) in game.frames.iter().enumerate() {
        let prev = i.checked_sub(1).and_then(|p| game.frames.get(p));
        for (&(player, opponent), t) in perms.iter().zip(trackers.iter_mut()) {
            step(kind, frame, prev, player, opponent, t, &mut out);
        }
    }
    out
}

fn post(frame: Option<&GameFrame>, index: u8) -> Option<Post> {
    frame?.player(index).map(|p| p.post)
}

fn step(
    kind: Kind,
    frame: &GameFrame,
    prev: Option<&GameFrame>,
    player: u8,
    opponent: u8,
    t: &mut Tracker,
    out: &mut Vec<Combo>,
) {
    let (Some(me), Some(opp)) = (post(Some(frame), player), post(Some(frame), opponent)) else {
        return;
    };
    let me_before = post(prev, player);
    let opp_before = post(prev, opponent);

    let opp_punished = is_punished(opp.state);
    let damage_taken = opp_before.map_or(0.0, |b| f64::from(opp.percent) - f64::from(b.percent));

    // The attacker's action changed, or the same action started over (e.g. two jabs in a row):
    // the next hit is a new move. Before Slippi 0.2 there's no counter (slippi-js compares
    // `undefined < undefined`, which is false).
    let counter = me.state_age;
    let counter_before = match me_before {
        Some(b) => b.state_age,
        None => Some(0.0),
    };
    let counter_reset = matches!((counter, counter_before), (Some(c), Some(b)) if c < b);
    if t.last_hit_animation != Some(me.state) || counter_reset {
        t.last_hit_animation = None;
    }

    if opp_punished {
        if t.open.is_none() {
            t.open = Some(out.len());
            out.push(Combo {
                player_index: opponent,
                start_frame: frame.frame,
                end_frame: None,
                start_percent: opp_before.map_or(0.0, |b| f64::from(b.percent)),
                current_percent: f64::from(opp.percent),
                end_percent: None,
                moves: Vec::new(),
                did_kill: false,
                last_hit_by: player,
            });
        }
        if damage_taken != 0.0
            && let Some(c) = t.open.and_then(|o| out.get_mut(o))
        {
            if t.last_hit_animation.is_none() {
                t.current_move = Some(c.moves.len());
                c.moves.push(MoveLanded {
                    player_index: player,
                    frame: frame.frame,
                    move_id: me.last_attack_landed,
                    hit_count: 0,
                    damage: 0.0,
                });
            }
            if let Some(m) = t.current_move.and_then(|m| c.moves.get_mut(m)) {
                m.hit_count += 1;
                m.damage += damage_taken;
            }
            // The previous frame's action is the one that connected (slippi-js: "I hope").
            t.last_hit_animation = me_before.map(|b| b.state);
        }
    }

    let Some(c) = t.open.and_then(|o| out.get_mut(o)) else {
        return;
    };

    let opp_lost_stock = opp_before.is_some_and(|b| b.stocks > opp.stocks);
    if !opp_lost_stock {
        c.current_percent = f64::from(opp.percent);
    }

    match kind {
        Kind::Conversion => {
            if opp_punished {
                t.reset_counter = 0;
            }
            // Count once the opponent is in control, and keep counting from then on.
            if (t.reset_counter == 0 && is_in_control(opp.state)) || t.reset_counter > 0 {
                t.reset_counter += 1;
            }
        }
        Kind::Combo => {
            let s = opp.state;
            if opp_punished || is_teching(s) || is_down(s) || is_dead(s) {
                t.reset_counter = 0;
            } else {
                t.reset_counter += 1;
            }
        }
    }
    let limit = match kind {
        Kind::Conversion => PUNISH_RESET_FRAMES,
        Kind::Combo => COMBO_STRING_RESET_FRAMES,
    };

    if opp_lost_stock {
        c.did_kill = true;
    }
    if opp_lost_stock || t.reset_counter > limit {
        c.end_frame = Some(frame.frame);
        c.end_percent = Some(opp_before.map_or(0.0, |b| f64::from(b.percent)));
        t.open = None;
        t.current_move = None;
    }
}

pub fn combos(game: &Game) -> Vec<Combo> {
    track(game, Kind::Combo)
}

pub fn conversions(game: &Game) -> Vec<Conversion> {
    let mut conversions: Vec<Conversion> = track(game, Kind::Conversion)
        .into_iter()
        .map(|combo| Conversion {
            combo,
            opening_type: OpeningType::Unknown,
        })
        .collect();
    set_opening_types(&mut conversions);
    conversions
}

/// slippi-js `_populateConversionTypes`: conversions starting on the same frame are trades;
/// otherwise a conversion that starts before the attacker's own last punishment ended is a
/// counter-attack, and anything else a neutral win.
fn set_opening_types(conversions: &mut [Conversion]) {
    // Group by start frame, groups in start order, conversions in their order within a group.
    let mut order: Vec<usize> = (0..conversions.len()).collect();
    order.sort_by_key(|&i| conversions[i].combo.start_frame); // stable
    // End frame of the last conversion on each player (keyed by victim), as handled so far.
    let mut last_end: HashMap<u8, Option<Frame>> = HashMap::new();

    let mut g = 0;
    while g < order.len() {
        let start = conversions[order[g]].combo.start_frame;
        let len = order[g..]
            .iter()
            .take_while(|&&i| conversions[i].combo.start_frame == start)
            .count();
        let is_trade = len >= 2;
        for &i in &order[g..g + len] {
            let c = &mut conversions[i];
            last_end.insert(c.combo.player_index, c.combo.end_frame);
            if is_trade {
                c.opening_type = OpeningType::Trade;
                continue;
            }
            let attacker = c
                .combo
                .moves
                .last()
                .map_or(c.combo.player_index, |m| m.player_index);
            // slippi-js: `oppEndFrame && oppEndFrame > startFrame`, so an end frame of 0 doesn't count.
            let counter = last_end
                .get(&attacker)
                .copied()
                .flatten()
                .is_some_and(|end| end != 0 && end > c.combo.start_frame);
            c.opening_type = if counter {
                OpeningType::CounterAttack
            } else {
                OpeningType::NeutralWin
            };
        }
        g += len;
    }
}
