//! Neutral and stage control (plan step 9.5): how each neutral exchange was won, the win rate by
//! situation, and who holds the centre of the stage.
//!
//! [`analyze`] returns a game's [`Neutral`]:
//! - [`Opening`]s: every conversion that started in neutral (5.0's `neutral-win` and `trade`
//!   openings; counter-hits aren't neutral), classified by how it was won ([`CLASSES`]; see
//!   `opening.rs` for the rules), with each player's position, whether they were in the air,
//!   and what the neutral came after (`reset`: game start, respawn, ledge, recovery, tech, punish
//!   ended).
//! - [`Control`]: per player, the neutral frames, how many of them they held the centre (closer to
//!   it than the opponent) and how many they were cornered; and the [`Corner`]s: each time a
//!   player was pushed towards a ledge and how they got out (`control.rs`).
//!
//! [`win_rates`] (one game, by port) and [`win_rates_by`] (any key, for a set of replays: 9.8)
//! count the openings into [`WinRate`]s by situation. Frames are Slippi frame indexes, ports are
//! port indexes (0 = P1). Only 1v1 games on a legal stage have positions and stage control
//! (conversions only exist in 1v1, as in slippi-js).
//!
//! ```no_run
//! let replay = svr_replay::read_frames(std::path::Path::new("game.slp"))?;
//! let neutral = svr_analysis::neutral::analyze_replay(&replay);
//! for o in &neutral.openings {
//!     println!("{} P{} {}", o.frame, o.attacker + 1, o.class);
//! }
//! # Ok::<(), svr_replay::ReadError>(())
//! ```

mod control;
pub(crate) mod opening;
mod situation;
#[cfg(test)]
mod tests;

pub use control::{CORNER_MIN, TIE};
pub use opening::{APPROACH_MIN, LOOK_BACK, OOS_WITHIN, PROJECTILE_RANGE};
pub use situation::{CENTRE, LEDGE_ZONE, PLATFORM_ABOVE};

use crate::events::Ctx;
use crate::stats::{Game, Stats};
use serde::{Deserialize, Serialize};
use svr_core::Frame;
use svr_core::settings::EventThresholds;
use svr_core::types::GameEvent;

/// A game's neutral: the openings, stage control per player and the corners.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Neutral {
    pub openings: Vec<Opening>,
    pub control: Vec<Control>,
    pub corners: Vec<Corner>,
}

/// One neutral exchange: a conversion that started in neutral.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Opening {
    /// The first hit or grab (the conversion's start).
    pub frame: Frame,
    /// Who won it (for a trade: the lower port).
    pub attacker: u8,
    /// Who was hit.
    pub defender: u8,
    /// Both players hit each other on the same frame: nobody won.
    pub trade: bool,
    /// How it was won: an id in [`CLASSES`].
    pub class: String,
    /// More on the class: `dash-in` / `aerial` for an approach, `grab` / `attack` out of shield,
    /// what was whiffed (`attack`, `aerial landing`, `special`, `roll`, `spot dodge`, `air dodge`,
    /// `grab`, `special landing` (after an air dodge or up-B), `aerial`) for a whiff punish.
    pub detail: Option<String>,
    /// The first move's name (5.0's move ids).
    pub first_move: String,
    /// Hits and damage of the conversion it started, and whether it killed.
    pub hits: u32,
    pub damage: f64,
    pub kill: bool,
    /// The attacker's and the defender's situation on the frame before the hit.
    pub attacker_side: Side,
    pub defender_side: Side,
    /// What the neutral came after (see [`RESETS`]).
    pub reset: String,
}

impl Opening {
    /// The winner, `None` for a trade.
    pub fn winner(&self) -> Option<u8> {
        (!self.trade).then_some(self.attacker)
    }

    /// `port`'s side, if they took part.
    pub fn side(&self, port: u8) -> Option<&Side> {
        if port == self.attacker {
            Some(&self.attacker_side)
        } else if port == self.defender {
            Some(&self.defender_side)
        } else {
            None
        }
    }
}

/// A player's situation at an opening.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    /// One of [`POSITIONS`].
    pub position: String,
    pub airborne: bool,
}

/// An opening class: what the UI shows for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Class {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

/// Every opening class, in the order they're tried (the first that fits is used).
pub const CLASSES: [Class; 7] = [
    Class {
        id: "trade",
        name: "Trade",
        description: "Both players hit each other on the same frame.",
    },
    Class {
        id: "projectile",
        name: "Projectile",
        description: "A special move that hit from far away or while the attacker was already doing something else.",
    },
    Class {
        id: "out-of-shield",
        name: "Shield grab / out of shield",
        description: "The attacker was shielding just before: a shield grab or an attack out of shield.",
    },
    Class {
        id: "whiff-punish",
        name: "Whiff punish",
        description: "The defender was stuck in an attack, landing lag or dodge they had started before the attacker's move: the attacker punished a commitment that missed.",
    },
    Class {
        id: "approach",
        name: "Approach",
        description: "The attacker moved in and hit: a dash-in (on the ground) or an aerial approach.",
    },
    Class {
        id: "ran-into",
        name: "Ran into a move",
        description: "The defender moved into the attacker's move.",
    },
    Class {
        id: "other",
        name: "Other",
        description: "Neither moved in much: a poke at close range, a hit out of a scramble.",
    },
];

/// The registry entry for an id.
pub fn class(id: &str) -> Option<&'static Class> {
    CLASSES.iter().find(|c| c.id == id)
}

/// Positions on the stage (see `situation.rs`): `centre`, `middle`, `ledge` (x zones of the main
/// stage), `platform` (standing on one), `offstage`, `unknown` (not a legal stage).
pub const POSITIONS: [&str; 6] = ["centre", "middle", "ledge", "platform", "offstage", "unknown"];

/// What a neutral came after: the first frame of the game, a respawn after a stock was taken,
/// someone leaving the ledge, someone getting back from offstage, a tech or missed tech, or a
/// punish that ended on the stage.
pub const RESETS: [&str; 6] = [
    "game start",
    "respawn",
    "ledge",
    "recovery",
    "tech",
    "punish ended",
];

/// A player's stage control over a game's neutral frames.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Control {
    pub port: u8,
    /// Frames where neither player was being punished, dead, offstage or on the ledge.
    pub neutral_frames: u32,
    /// Of those, frames the player was closer to the centre than the opponent.
    pub centre_frames: u32,
    /// Frames they were cornered: near a ledge with the opponent between them and the centre.
    pub cornered_frames: u32,
    /// How many times they were cornered for at least [`CORNER_MIN`] frames.
    pub corners: u32,
    /// How many of those they got out of without being hit.
    pub escapes: u32,
}

/// A time a player was cornered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Corner {
    pub port: u8,
    pub frame: Frame,
    /// The first frame they weren't cornered any more.
    pub frame_end: Frame,
    /// `escaped`, `hit` (the opponent won the exchange), `won` (they hit the opponent),
    /// `offstage` (went off the stage or to the ledge), `died`, or `game end`.
    pub exit: String,
    /// For `escaped`: `jumped over`, `rolled`, `ran past`, `walked out`, `opponent backed off`.
    pub how: Option<String>,
}

/// The neutral of a game. `stats` are 5.0's ([`crate::stats::compute`]), `events` 5.1's
/// ([`crate::events::detect`]); the openings come from the conversions, the resets from the
/// events.
pub fn analyze(game: &Game, stats: &Stats, events: &[GameEvent]) -> Neutral {
    let t = EventThresholds::default();
    let cx = Ctx::new(game, &t);
    let (control, corners) = control::analyze(&cx);
    Neutral {
        openings: opening::analyze(&cx, stats, events),
        control,
        corners,
    }
}

/// [`analyze`] on a replay (computes the stats and events it needs).
pub fn analyze_replay(replay: &svr_replay::Replay) -> Neutral {
    let game = Game::from_replay(replay);
    let stats = crate::stats::compute(&game);
    let events = crate::events::detect(&game, &stats, &EventThresholds::default());
    analyze(&game, &stats, &events)
}

// ---- Win rates ----

/// Neutral wins and losses for one player in one situation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WinRate<K> {
    pub player: K,
    /// `all`, `class` (how the exchange was won or lost), `position` (the player's own),
    /// `opponent position`, `air` (`both grounded`, `in the air`, `opponent in the air`,
    /// `both in the air`) or `reset`.
    pub dimension: String,
    pub value: String,
    pub wins: u32,
    pub losses: u32,
    pub trades: u32,
    /// Wins over wins and losses (trades left out); 0 when there are none.
    pub rate: f64,
}

/// The dimensions of [`WinRate`], in the order they're listed.
pub const DIMENSIONS: [&str; 6] = ["all", "class", "position", "opponent position", "air", "reset"];

/// Win rates for one game, by port.
pub fn win_rates(openings: &[Opening]) -> Vec<WinRate<u8>> {
    win_rates_by(openings.iter().map(|o| (o, o.attacker, o.defender)))
}

/// Win rates for any player key, e.g. a connect code across a set of replays (9.8): pass each
/// opening with its attacker's and defender's keys. Sorted by key, then [`DIMENSIONS`] order, then
/// value.
pub fn win_rates_by<'a, K: Ord + Clone>(
    items: impl IntoIterator<Item = (&'a Opening, K, K)>,
) -> Vec<WinRate<K>> {
    let mut rows: Vec<WinRate<K>> = Vec::new();
    for (o, a, d) in items {
        for (key, me, them, won) in [
            (a, &o.attacker_side, &o.defender_side, true),
            (d, &o.defender_side, &o.attacker_side, false),
        ] {
            let air = match (me.airborne, them.airborne) {
                (false, false) => "both grounded",
                (true, false) => "in the air",
                (false, true) => "opponent in the air",
                (true, true) => "both in the air",
            };
            for (dimension, value) in [
                ("all", "all"),
                ("class", o.class.as_str()),
                ("position", me.position.as_str()),
                ("opponent position", them.position.as_str()),
                ("air", air),
                ("reset", o.reset.as_str()),
            ] {
                let i = match rows
                    .iter()
                    .position(|r| r.player == key && r.dimension == dimension && r.value == value)
                {
                    Some(i) => i,
                    None => {
                        rows.push(WinRate {
                            player: key.clone(),
                            dimension: dimension.to_string(),
                            value: value.to_string(),
                            wins: 0,
                            losses: 0,
                            trades: 0,
                            rate: 0.0,
                        });
                        rows.len() - 1
                    }
                };
                let Some(r) = rows.get_mut(i) else { continue };
                if o.trade {
                    r.trades += 1;
                } else if won {
                    r.wins += 1;
                } else {
                    r.losses += 1;
                }
            }
        }
    }
    for r in &mut rows {
        let n = r.wins + r.losses;
        r.rate = if n == 0 {
            0.0
        } else {
            f64::from(r.wins) / f64::from(n)
        };
    }
    let rank = |d: &str| DIMENSIONS.iter().position(|k| *k == d).unwrap_or(usize::MAX);
    rows.sort_by(|a, b| {
        a.player
            .cmp(&b.player)
            .then_with(|| rank(&a.dimension).cmp(&rank(&b.dimension)))
            .then_with(|| a.value.cmp(&b.value))
    });
    rows
}

// ---- Shared ----

/// The frame index of frame number `f`.
pub(crate) fn index(cx: &Ctx, f: Frame) -> Option<usize> {
    let first = cx.game.frames.first()?.frame;
    usize::try_from(i64::from(f) - i64::from(first)).ok()
}

/// The first frame index of the state `p` is in at `i` (walking back while it's the same).
pub(crate) fn state_start(cx: &Ctx, p: u8, i: usize) -> usize {
    let s = cx.post(i, p).map(|q| q.state);
    let mut k = i;
    while k > 0 && cx.post(k - 1, p).map(|q| q.state) == s {
        k -= 1;
    }
    k
}

/// The two players of a 1v1, lower port first.
pub(crate) fn duel(cx: &Ctx) -> Option<(u8, u8)> {
    let ports: Vec<u8> = cx.ports().collect();
    match ports.as_slice() {
        [a, b] if cx.opponents(*a, *b) => Some((*a, *b)),
        _ => None,
    }
}
