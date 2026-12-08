//! Stocks: when each stock started and ended, and the percent it ended at.
//!
//! Ported from slippi-js v9.1.3 (`src/common/stats/stocks.ts`), <https://github.com/project-slippi/slippi-js>,
//! © Project Slippi contributors, LGPL-3.0-or-later; this port is distributed under GPL-3.0-or-later.

use super::state::is_dead;
use super::{Game, Stock, singles_permutations};

pub fn compute(game: &Game) -> Vec<Stock> {
    let perms = singles_permutations(game);
    let mut stocks: Vec<Stock> = Vec::new();
    // Index into `stocks` of each permutation's current stock.
    let mut current: Vec<Option<usize>> = vec![None; perms.len()];

    for (i, frame) in game.frames.iter().enumerate() {
        let prev = i.checked_sub(1).and_then(|p| game.frames.get(p));
        for (k, &(player, _)) in perms.iter().enumerate() {
            let Some(now) = frame.player(player).map(|p| p.post) else {
                continue;
            };
            let before = prev.and_then(|f| f.player(player)).map(|p| p.post);
            match current[k] {
                // No stock yet: it starts once the player isn't dead (respawning) any more.
                None => {
                    if is_dead(now.state) {
                        continue;
                    }
                    current[k] = Some(stocks.len());
                    stocks.push(Stock {
                        player_index: player,
                        start_frame: frame.frame,
                        end_frame: None,
                        start_percent: 0.0,
                        current_percent: 0.0,
                        end_percent: None,
                        count: now.stocks,
                        death_animation: None,
                    });
                }
                Some(s) => {
                    let Some(stock) = stocks.get_mut(s) else { continue };
                    match before {
                        Some(before) if before.stocks > now.stocks => {
                            stock.end_frame = Some(frame.frame);
                            stock.end_percent = Some(f64::from(before.percent));
                            stock.death_animation = Some(now.state);
                            current[k] = None;
                        }
                        _ => stock.current_percent = f64::from(now.percent),
                    }
                }
            }
        }
    }
    stocks
}
