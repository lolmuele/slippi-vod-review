//! A player's report across many replays (plan step 9.8): how their technique, their mistakes, neutral,
//! punishes, DI and habits (9.1 to 9.6) look over a set of games, and how the later games compare with the
//! earlier ones.
//!
//! Made in two parts, so that the slow one can run on several threads:
//!
//! 1. [`facts`] reads what is needed about the player out of one replay.
//! 2. [`build`] adds up the games' [`GameFacts`] into a [`Report`]: sections of rows that are ready to show, in
//!    the app or on a page. **Every row has the [`Moment`]s it counts.**
//!
//! Only games of two players: the analyses it is made of need an opponent.

mod build;
mod facts;
#[cfg(test)]
mod tests;

pub use build::{MIN_TREND_GAMES, build};
pub use facts::{GameFacts, GameInfo, facts};

use svr_core::Frame;

/// A player's report.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The games in it, oldest first.
    pub games: Vec<GameInfo>,
    pub sections: Vec<Section>,
    /// A line per number that is worth following from game to game.
    pub trends: Vec<Trend>,
    /// How many other games "usual" damage and kill percents are from.
    pub compared_with: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub title: &'static str,
    /// What it counts, in a sentence.
    pub about: &'static str,
    /// What the rows' cells are.
    pub columns: Vec<&'static str>,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub name: String,
    /// What it means, for a tooltip; may be empty.
    pub hint: String,
    /// A part of the row above it that has `part: false`.
    pub part: bool,
    /// One per column.
    pub cells: Vec<String>,
    /// The moments it counts, oldest first (for a success rate: the misses, if there are any).
    pub moments: Vec<Moment>,
}

/// A moment in one of the games.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moment {
    /// Index into [`Report::games`].
    pub game: usize,
    pub frame: Frame,
    /// What happened, in a sentence; empty when it is the whole game.
    pub text: String,
}

/// A number per game.
#[derive(Clone, Debug, PartialEq)]
pub struct Trend {
    pub name: &'static str,
    pub unit: &'static str,
    /// One per game; `None` when the game has nothing to say about it.
    pub points: Vec<Option<f64>>,
}
