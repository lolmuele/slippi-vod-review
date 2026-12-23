//! What a report needs to know about one game.

use crate::attribution::{self, Attribution};
use crate::execution::{self, Attempt};
use crate::framedata::FrameData;
use crate::habits::{self, Choice};
use crate::neutral::{self, Opening};
use crate::punish_quality::{self, Benchmark, ConversionQuality, Dropped, HitDi, MissedKill};
use crate::stats::Game;
use std::path::PathBuf;
use svr_core::Frame;
use svr_core::settings::EventThresholds;
use svr_core::types::{ReviewStatus, VerdictReview};

/// Which game, and which side of it the report is about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameInfo {
    pub path: PathBuf,
    /// When it was played (ms since the Unix epoch): the games are put in this order.
    pub played_at_ms: i64,
    /// How to call it: the date, the opponent, the stage.
    pub label: String,
    /// The player's port index.
    pub port: u8,
    /// Whether they won it; `None` when nobody did.
    pub won: Option<bool>,
}

/// What a game says about the player: only their own attempts, choices, mistakes and punishes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameFacts {
    pub info: GameInfo,
    pub attempts: Vec<Attempt>,
    /// Why they were punished, with the coach's reviews in place of the detector's verdicts, and without
    /// the dismissed ones.
    pub verdicts: Vec<Attribution>,
    /// Every neutral exchange.
    pub openings: Vec<Opening>,
    pub conversions: Vec<ConversionQuality>,
    pub dropped: Vec<Dropped>,
    pub missed_kills: Vec<MissedKill>,
    /// The hits they took that another DI could have helped against.
    pub di: Vec<HitDi>,
    pub choices: Vec<Choice>,
}

/// Read a game's facts out of its replay. `bench` is what punishes usually get, `reviews` what the coach
/// said about this game's verdicts (9.7). An error for games that aren't between two players.
pub fn facts(
    info: GameInfo,
    replay: &svr_replay::Replay,
    settings: &EventThresholds,
    frame_data: Option<&FrameData>,
    bench: &Benchmark,
    reviews: &[VerdictReview],
) -> Result<GameFacts, String> {
    let game = Game::from_replay(replay);
    let port = info.port;
    if game.players.len() != 2 || !game.players.iter().any(|p| p.index == port) {
        return Err("not a game of two players".into());
    }
    let stats = crate::stats::compute(&game);
    let events = crate::events::detect(&game, &stats, settings);
    let mut attempts = execution::analyze(&game);
    let mut choices = habits::analyze(&game, &events);
    let openings = neutral::analyze(&game, &stats, &events).openings;
    let quality = punish_quality::analyze(&game, &stats, bench);
    let inputs = attribution::Inputs {
        game: &game,
        conversions: &stats.conversions,
        events: &events,
        attempts: &attempts,
        choices: &choices,
        openings: &openings,
        quit: replay.summary.end.as_ref().and_then(|e| e.lras_initiator),
        frame_data,
    };
    let verdicts = attribution::analyze(&inputs, settings);
    attempts.retain(|a| a.port == port);
    choices.retain(|c| c.port == port);
    Ok(GameFacts {
        attempts,
        verdicts: verdicts
            .into_iter()
            .filter(|v| v.port == port)
            .filter_map(|v| reviewed(v, reviews))
            .collect(),
        openings,
        conversions: only(quality.conversions, |c| c.attacker == port),
        dropped: only(quality.dropped, |d| d.attacker == port),
        missed_kills: only(quality.missed_kills, |m| m.attacker == port),
        di: only(quality.hits, |h| h.defender == port && h.mistake.is_some()),
        choices,
        info,
    })
}

fn only<T>(mut all: Vec<T>, keep: impl Fn(&T) -> bool) -> Vec<T> {
    all.retain(|x| keep(x));
    all
}

/// A verdict as the coach left it; `None` when they dismissed it.
pub(super) fn reviewed(mut v: Attribution, reviews: &[VerdictReview]) -> Option<Attribution> {
    let Some(r) = reviews.iter().find(|r| (r.frame, r.port) == (v.frame, v.port)) else {
        return Some(v);
    };
    match r.status {
        ReviewStatus::Dismissed => return None,
        ReviewStatus::Confirmed | ReviewStatus::Changed => {}
    }
    if v.class != r.class || v.subcategory != r.subcategory {
        // (the sentence argued for the other verdict)
        v.text = "As the coach judged it".into();
        v.class = r.class.clone();
        v.subcategory = r.subcategory.clone();
    }
    Some(v)
}

impl GameFacts {
    /// The frame a verdict's example starts at.
    pub(super) fn at(v: &Attribution) -> Frame {
        v.mistake_frame.unwrap_or(v.frame)
    }
}
