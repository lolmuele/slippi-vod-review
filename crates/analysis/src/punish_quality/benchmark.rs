//! The benchmark: what punishes usually get, built from the user's replays.
//!
//! - **Damage**: per attacker character, defender character and starting percent (in buckets of
//!   [`PERCENT_BUCKET`]), the total damage and number of conversions.
//! - **Kills**: per attacker and defender character, the defender's percent before each killing hit
//!   (the last move of a conversion that killed) and how often each move was the killing hit or
//!   the hit before it (the setup).
//!
//! Serialisable, so 9.8 can keep one per library and update it as replays are added.

use super::{character, percent_before};
use crate::events::Ctx;
use crate::stats::{Game, Stats};
use serde::{Deserialize, Serialize};
use svr_core::settings::EventThresholds;

/// Starting-percent bucket width.
pub const PERCENT_BUCKET: f64 = 20.0;
/// Conversions a bucket needs before its average is used.
pub const MIN_SAMPLES: u32 = 5;
/// Kills a matchup needs before its kill percent is used.
pub const MIN_KILLS: u32 = 3;
/// Times a move must have killed or set up a kill to count as one the punisher kills from.
pub const MIN_KILL_MOVE: u32 = 2;

/// What punishes usually get (see the module doc).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Benchmark {
    pub damage: Vec<DamageCell>,
    pub kills: Vec<KillCell>,
    /// Games added.
    pub games: u32,
}

/// Damage of the conversions by one character on another from one starting-percent bucket.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DamageCell {
    pub attacker: u8,
    pub defender: u8,
    /// The bucket's lowest starting percent.
    pub from_percent: u32,
    pub total: f64,
    pub count: u32,
}

/// Kills by one character on another.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KillCell {
    pub attacker: u8,
    pub defender: u8,
    /// The defender's percent before each killing hit.
    pub percents: Vec<f32>,
    /// (move id, times it was the killing hit or the one before it).
    pub moves: Vec<(u8, u32)>,
}

impl KillCell {
    pub fn count(&self) -> u32 {
        u32::try_from(self.percents.len()).unwrap_or(u32::MAX)
    }

    pub fn median_percent(&self) -> Option<f32> {
        let mut p = self.percents.clone();
        p.sort_by(f32::total_cmp);
        p.get(p.len() / 2).copied()
    }

    pub fn move_count(&self, move_id: u8) -> u32 {
        self.moves
            .iter()
            .find(|(m, _)| *m == move_id)
            .map_or(0, |(_, n)| *n)
    }
}

fn bucket(percent: f64) -> u32 {
    ((percent.max(0.0) / PERCENT_BUCKET).floor() * PERCENT_BUCKET) as u32
}

impl Benchmark {
    /// Adds a game's conversions.
    pub fn add(&mut self, game: &Game, stats: &Stats) {
        let t = EventThresholds::default();
        let cx = Ctx::new(game, &t);
        self.games += 1;
        for c in &stats.conversions {
            let combo = &c.combo;
            let (a, d) = (combo.last_hit_by, combo.player_index);
            let (Some(ca), Some(cd)) = (
                character(&cx, a, combo.start_frame),
                character(&cx, d, combo.start_frame),
            ) else {
                continue;
            };
            let Some(last) = combo.moves.last() else { continue };
            let from_percent = bucket(combo.start_percent);
            let damage = (combo.current_percent - combo.start_percent).max(0.0);
            match self
                .damage
                .iter_mut()
                .find(|x| (x.attacker, x.defender, x.from_percent) == (ca, cd, from_percent))
            {
                Some(cell) => {
                    cell.total += damage;
                    cell.count += 1;
                }
                None => self.damage.push(DamageCell {
                    attacker: ca,
                    defender: cd,
                    from_percent,
                    total: damage,
                    count: 1,
                }),
            }
            if !combo.did_kill {
                continue;
            }
            let i = match self
                .kills
                .iter()
                .position(|k| (k.attacker, k.defender) == (ca, cd))
            {
                Some(i) => i,
                None => {
                    self.kills.push(KillCell {
                        attacker: ca,
                        defender: cd,
                        ..KillCell::default()
                    });
                    self.kills.len() - 1
                }
            };
            let Some(cell) = self.kills.get_mut(i) else {
                continue;
            };
            cell.percents.push(percent_before(&cx, d, last.frame));
            let n = combo.moves.len();
            let mut setup: Vec<u8> = combo.moves[n.saturating_sub(2)..]
                .iter()
                .map(|m| m.move_id)
                .collect();
            setup.dedup();
            for m in setup {
                match cell.moves.iter_mut().find(|(id, _)| *id == m) {
                    Some((_, count)) => *count += 1,
                    None => cell.moves.push((m, 1)),
                }
            }
        }
    }

    /// Adds another benchmark's games (made on another thread).
    pub fn merge(&mut self, other: Benchmark) {
        self.games += other.games;
        for x in other.damage {
            let key = (x.attacker, x.defender, x.from_percent);
            let known = |c: &&mut DamageCell| (c.attacker, c.defender, c.from_percent) == key;
            match self.damage.iter_mut().find(known) {
                Some(c) => {
                    c.total += x.total;
                    c.count += x.count;
                }
                None => self.damage.push(x),
            }
        }
        for x in other.kills {
            let key = (x.attacker, x.defender);
            match self.kills.iter_mut().find(|k| (k.attacker, k.defender) == key) {
                Some(k) => {
                    k.percents.extend(x.percents);
                    for (id, n) in x.moves {
                        match k.moves.iter_mut().find(|(m, _)| *m == id) {
                            Some((_, count)) => *count += n,
                            None => k.moves.push((id, n)),
                        }
                    }
                }
                None => self.kills.push(x),
            }
        }
    }

    /// The damage cell for conversions by `attacker` on `defender` (external character ids) from
    /// `start_percent`.
    pub fn damage(&self, attacker: u8, defender: u8, start_percent: f64) -> Option<&DamageCell> {
        let b = bucket(start_percent);
        self.damage
            .iter()
            .find(|x| (x.attacker, x.defender, x.from_percent) == (attacker, defender, b))
    }

    /// The kills by `attacker` on `defender`.
    pub fn kills(&self, attacker: u8, defender: u8) -> Option<&KillCell> {
        self.kills
            .iter()
            .find(|k| (k.attacker, k.defender) == (attacker, defender))
    }
}
