//! Match statistics: a port of slippi-js's `getStats()` (stocks, conversions with their opening
//! type, combos, action counts, inputs, overall ratios), plan step 5.0.
//!
//! Ported from slippi-js v9.1.3 (`src/common/stats/`), <https://github.com/project-slippi/slippi-js>,
//! © Project Slippi contributors, licensed LGPL-3.0-or-later. This port is a derivative work,
//! distributed under this repository's GPL-3.0-or-later.
//!
//! Names, thresholds and quirks are kept as in slippi-js so the numbers are comparable with
//! Slippi Launcher and other tools; the types serialize to the same JSON as slippi-js, and the
//! tests compare them with slippi-js's output for every fixture
//! (`tools/slippi-js-reference/`, `test/fixtures/expected/stats/`).
//!
//! Like slippi-js, stocks, conversions, combos and action counts are only computed for 1v1 games;
//! `overall` has an entry for every player.
//!
//! ```no_run
//! let replay = svr_replay::read_frames(std::path::Path::new("game.slp"))?;
//! let stats = svr_analysis::stats::compute(&svr_analysis::stats::Game::from_replay(&replay));
//! # Ok::<(), svr_replay::ReadError>(())
//! ```

mod actions;
pub(crate) mod framedata;
mod game;
mod inputs;
mod overall;
mod punish;
pub mod state;
mod stocks;
#[cfg(test)]
mod tests;

pub use game::{Game, GameFrame, Player, PlayerFrame, Post, Pre};
pub use inputs::PlayerInputs;

use serde::{Deserialize, Serialize};
use svr_core::Frame;
use svr_core::consts::FIRST_PLAYABLE_FRAME;

/// Everything `compute` gives (slippi-js `StatsType`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    /// The replay has a Game End event.
    pub game_complete: bool,
    pub last_frame: Frame,
    /// Frames from the first playable frame (−39) to `last_frame` (slippi-js doesn't count −39 itself).
    pub playable_frame_count: i32,
    pub stocks: Vec<Stock>,
    pub conversions: Vec<Conversion>,
    pub combos: Vec<Combo>,
    pub action_counts: Vec<ActionCounts>,
    pub overall: Vec<Overall>,
}

/// One stock of one player.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stock {
    pub player_index: u8,
    pub start_frame: Frame,
    /// The frame the stock was lost; `None` if the player still had it at the end.
    pub end_frame: Option<Frame>,
    pub start_percent: f64,
    pub current_percent: f64,
    /// Percent on the frame before the stock was lost.
    pub end_percent: Option<f64>,
    /// Stocks the player had during this stock (4 for the first stock of a 4-stock game).
    pub count: u8,
    /// Action state on the frame the stock was lost (0–10: which blast zone).
    pub death_animation: Option<u16>,
}

/// A hit (or several hits of the same move) in a combo or conversion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveLanded {
    /// Who hit.
    pub player_index: u8,
    pub frame: Frame,
    /// Melee's attack id (post-frame `last_attack_landed`).
    pub move_id: u8,
    pub hit_count: u32,
    pub damage: f64,
}

/// A string of hits on one player (`player_index`) without them escaping
/// (slippi-js `ComboType`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Combo {
    /// The player being hit.
    pub player_index: u8,
    pub start_frame: Frame,
    /// `None` if the combo was still going at the end of the replay.
    pub end_frame: Option<Frame>,
    pub start_percent: f64,
    pub current_percent: f64,
    pub end_percent: Option<f64>,
    pub moves: Vec<MoveLanded>,
    pub did_kill: bool,
    /// The player hitting.
    pub last_hit_by: u8,
}

/// How a conversion started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OpeningType {
    /// Hit first while neither player was being punished.
    NeutralWin,
    /// Hit back while being punished.
    CounterAttack,
    /// Both players started a conversion on the same frame.
    Trade,
    /// Not decided (only seen before [`compute`] finishes).
    Unknown,
}

/// A punish: hits on one player until they have been actionable for 45 frames, or die
/// (slippi-js `ConversionType`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversion {
    #[serde(flatten)]
    pub combo: Combo,
    pub opening_type: OpeningType,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuccessFail {
    pub success: u32,
    pub fail: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeCancels {
    pub success: u32,
    /// Edge-cancelled, but an L-cancel would have been as fast.
    pub slow: u32,
}

/// Attacks started (counts can go below what was thrown out: a boost grab takes back its dash attack).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttackCounts {
    pub jab1: i32,
    pub jab2: i32,
    pub jab3: i32,
    pub jabm: i32,
    pub dash: i32,
    pub ftilt: i32,
    pub utilt: i32,
    pub dtilt: i32,
    pub fsmash: i32,
    pub usmash: i32,
    pub dsmash: i32,
    pub nair: i32,
    pub fair: i32,
    pub bair: i32,
    pub uair: i32,
    pub dair: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThrowCounts {
    pub up: u32,
    pub forward: u32,
    pub back: u32,
    pub down: u32,
}

/// Ground techs; "away" and "in" are relative to the opponent, not the stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroundTechCounts {
    pub away: u32,
    #[serde(rename = "in")]
    pub toward: u32,
    pub neutral: u32,
    pub fail: u32,
}

/// How often a player did each technique (slippi-js `ActionCountsType`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionCounts {
    pub player_index: u8,
    pub wavedash_count: u32,
    pub waveland_count: u32,
    /// Air dodges that weren't used to wavedash or waveland (may dip below 0 in odd cases, as in slippi-js).
    pub air_dodge_count: i32,
    pub dash_dance_count: u32,
    pub spot_dodge_count: u32,
    pub ledgegrab_count: u32,
    pub roll_count: u32,
    pub taunt_count: u32,
    pub edge_cancel_count: EdgeCancels,
    /// L-cancels; edge-cancelled landings aren't counted as failures.
    pub l_cancel_count: SignedSuccessFail,
    pub attack_count: AttackCounts,
    pub grab_count: SuccessFail,
    pub throw_count: ThrowCounts,
    pub ground_tech_count: GroundTechCounts,
    pub wall_tech_count: SuccessFail,
}

/// Like [`SuccessFail`], but `fail` can be taken back (an edge cancel isn't a missed L-cancel).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedSuccessFail {
    pub success: i32,
    pub fail: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputCounts {
    pub buttons: u32,
    pub triggers: u32,
    pub joystick: u32,
    pub cstick: u32,
    pub total: u32,
}

/// `count / total`; `ratio` is `None` when `total` is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ratio {
    pub count: f64,
    pub total: f64,
    pub ratio: Option<f64>,
}

impl Ratio {
    pub fn new(count: f64, total: f64) -> Self {
        Self {
            count,
            total,
            ratio: (total != 0.0).then(|| count / total),
        }
    }
}

/// Per-player summary (slippi-js `OverallType`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Overall {
    pub player_index: u8,
    pub input_counts: InputCounts,
    /// Conversions on the other players (slippi-js counts every one, not only this player's).
    pub conversion_count: u32,
    pub total_damage: f64,
    pub kill_count: u32,
    /// Conversions this player started with more than one move.
    pub successful_conversions: Ratio,
    pub inputs_per_minute: Ratio,
    pub digital_inputs_per_minute: Ratio,
    pub openings_per_kill: Ratio,
    pub damage_per_opening: Ratio,
    pub neutral_win_ratio: Ratio,
    pub counter_hit_ratio: Ratio,
    pub beneficial_trade_ratio: Ratio,
}

/// The two players of a 1v1 game, both ways round (slippi-js `getSinglesPlayerPermutationsFromSettings`);
/// empty for any other number of players.
pub(crate) fn singles_permutations(game: &Game) -> Vec<(u8, u8)> {
    match game.players.as_slice() {
        [a, b] => vec![(a.index, b.index), (b.index, a.index)],
        _ => Vec::new(),
    }
}

/// Frames from the first playable frame to `last` (slippi-js `getPlayableFrameCount`).
pub fn playable_frame_count(last: Frame) -> i32 {
    if last < FIRST_PLAYABLE_FRAME {
        0
    } else {
        last - FIRST_PLAYABLE_FRAME
    }
}

/// Compute every stat for a game (slippi-js `SlippiGame.getStats()`).
pub fn compute(game: &Game) -> Stats {
    let inputs = inputs::compute(game);
    let conversions = punish::conversions(game);
    let playable_frame_count = playable_frame_count(game.latest_frame);
    let overall = overall::compute(game, &inputs, &conversions, playable_frame_count);
    Stats {
        game_complete: game.complete,
        last_frame: game.latest_frame,
        playable_frame_count,
        stocks: stocks::compute(game),
        conversions,
        combos: punish::combos(game),
        action_counts: actions::compute(game),
        overall,
    }
}
