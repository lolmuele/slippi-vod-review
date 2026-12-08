//! Per-player summary: damage, kills, openings, ratios, inputs per minute.
//!
//! Ported from slippi-js v9.1.3 (`src/common/stats/overall.ts`), <https://github.com/project-slippi/slippi-js>,
//! © Project Slippi contributors, LGPL-3.0-or-later; this port is distributed under GPL-3.0-or-later.

use super::{Conversion, Game, InputCounts, OpeningType, Overall, PlayerInputs, Ratio};

/// Conversions a player started (by the first move's player; none = slippi-js's `-1` group).
fn started_by(conversions: &[Conversion], player: Option<u8>) -> impl Iterator<Item = &Conversion> {
    conversions
        .iter()
        .filter(move |c| c.combo.moves.first().map(|m| m.player_index) == player)
}

fn openings(conversions: &[Conversion], player: u8, kind: OpeningType) -> Vec<&Conversion> {
    started_by(conversions, Some(player))
        .filter(|c| c.opening_type == kind)
        .collect()
}

pub fn compute(
    game: &Game,
    inputs: &[PlayerInputs],
    conversions: &[Conversion],
    playable_frame_count: i32,
) -> Vec<Overall> {
    let game_minutes = f64::from(playable_frame_count) / 3600.0;

    game.players
        .iter()
        .map(|player| {
            let me = player.index;
            let input_counts = inputs
                .iter()
                .find(|i| i.player_index == me)
                .map(|i| InputCounts {
                    buttons: i.button_input_count,
                    triggers: i.trigger_input_count,
                    joystick: i.joystick_input_count,
                    cstick: i.cstick_input_count,
                    total: i.input_count,
                })
                .unwrap_or_default();

            let opponents: Vec<u8> = game
                .players
                .iter()
                .filter(|o| o.index != me && (!game.is_teams || o.team != player.team))
                .map(|o| o.index)
                .collect();

            let mut conversion_count = 0u32;
            let mut successful = 0u32;
            let mut total_damage = 0.0;
            let mut kill_count = 0u32;
            for c in conversions.iter().filter(|c| c.combo.player_index != me) {
                conversion_count += 1;
                if c.combo.did_kill && c.combo.last_hit_by == me {
                    kill_count += 1;
                }
                if c.combo.moves.len() > 1 && c.combo.moves.first().is_some_and(|m| m.player_index == me) {
                    successful += 1;
                }
                for m in c.combo.moves.iter().filter(|m| m.player_index == me) {
                    total_damage += m.damage;
                }
            }

            let opening_ratio = |kind: OpeningType| {
                let mine = openings(conversions, me, kind).len();
                let theirs: usize = opponents
                    .iter()
                    .map(|&o| openings(conversions, o, kind).len())
                    .sum();
                Ratio::new(mine as f64, (mine + theirs) as f64)
            };

            Overall {
                player_index: me,
                input_counts,
                conversion_count,
                total_damage,
                kill_count,
                successful_conversions: Ratio::new(f64::from(successful), f64::from(conversion_count)),
                inputs_per_minute: Ratio::new(f64::from(input_counts.total), game_minutes),
                digital_inputs_per_minute: Ratio::new(f64::from(input_counts.buttons), game_minutes),
                openings_per_kill: Ratio::new(f64::from(conversion_count), f64::from(kill_count)),
                damage_per_opening: Ratio::new(total_damage, f64::from(conversion_count)),
                neutral_win_ratio: opening_ratio(OpeningType::NeutralWin),
                counter_hit_ratio: opening_ratio(OpeningType::CounterAttack),
                beneficial_trade_ratio: beneficial_trades(conversions, me, &opponents),
            }
        })
        .collect()
}

/// Trades that went this player's way: pairs this player's i-th trade with the opponents' i-th,
/// and counts it if it killed (and theirs didn't) or did more damage.
fn beneficial_trades(conversions: &[Conversion], me: u8, opponents: &[u8]) -> Ratio {
    let mine = openings(conversions, me, OpeningType::Trade);
    let theirs: Vec<&Conversion> = opponents
        .iter()
        .flat_map(|&o| openings(conversions, o, OpeningType::Trade))
        .collect();
    let benefits = mine
        .iter()
        .zip(&theirs)
        .filter(|(m, t)| {
            let my_damage = m.combo.current_percent - m.combo.start_percent;
            let their_damage = t.combo.current_percent - t.combo.start_percent;
            (m.combo.did_kill && !t.combo.did_kill) || my_damage > their_damage
        })
        .count();
    Ratio::new(benefits as f64, mine.len() as f64)
}
