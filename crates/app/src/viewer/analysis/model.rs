//! What a game's analysis is to the app (9.7): 9.2's verdicts, and per player their habits (9.4) and
//! punishes and DI (9.6), computed at once ([`compute`]); and the verdicts with the coach's reviews laid
//! over them ([`judge`]), which is what everything shows and counts.

use std::collections::BTreeSet;
use svr_analysis::attribution::{
    self, Attribution, CLASSES, DECISION, EXECUTION, OUTPLAYED, SUBCATEGORIES, TRADE, subcategory,
};
use svr_analysis::framedata::FrameData;
use svr_analysis::habits::{self, Choice};
use svr_analysis::punish_quality::{self, Benchmark, Report};
use svr_analysis::stats::Game;
use svr_core::settings::EventThresholds;
use svr_core::types::{ReviewStatus, VerdictReview};

/// A game's analysis.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameAnalysis {
    /// By frame. None outside 1v1.
    pub verdicts: Vec<Attribution>,
    /// By port.
    pub players: Vec<PlayerReport>,
    /// Why the disc's frame data wasn't used, if it should have been.
    pub no_frame_data: Option<String>,
}

/// What a player did, apart from the verdicts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerReport {
    pub port: u8,
    /// The most telling first.
    pub habits: Vec<Habit>,
    /// Punishes they got, how many of them took a stock, and their damage together.
    pub punishes: u32,
    pub kills: u32,
    pub damage: f64,
    /// Punishes they dropped while the opponent was still in a bad spot.
    pub dropped: u32,
    /// Hits another DI would plausibly have helped against: with the stick left alone, and held wrong.
    pub no_di: u32,
    pub wrong_di: u32,
}

/// An option a player nearly always takes in a situation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Habit {
    pub situation: &'static str,
    pub option: String,
    pub count: u32,
    pub total: u32,
    pub punished: u32,
}

/// Habits listed per player.
const HABITS: usize = 3;

/// Analyse a replay (slow: not on the UI thread).
pub fn compute(
    replay: &svr_replay::Replay,
    settings: &EventThresholds,
    frame_data: Option<&FrameData>,
) -> GameAnalysis {
    let game = Game::from_replay(replay);
    let stats = svr_analysis::stats::compute(&game);
    let events = svr_analysis::events::detect(&game, &stats, settings);
    let attempts = svr_analysis::execution::analyze(&game);
    let choices = habits::analyze(&game, &events);
    let neutral = svr_analysis::neutral::analyze(&game, &stats, &events);
    let quality = punish_quality::analyze(&game, &stats, &Benchmark::default());
    let verdicts = attribution::analyze(
        &attribution::Inputs {
            game: &game,
            conversions: &stats.conversions,
            events: &events,
            attempts: &attempts,
            choices: &choices,
            openings: &neutral.openings,
            quit: replay.summary.end.as_ref().and_then(|e| e.lras_initiator),
            frame_data,
        },
        settings,
    );
    GameAnalysis {
        verdicts,
        players: game
            .players
            .iter()
            .map(|p| player_report(p.index, &choices, &quality))
            .collect(),
        no_frame_data: None,
    }
}

/// The internal character ids that appear in a replay (Zelda and Sheik, both Ice Climbers).
pub fn characters(replay: &svr_replay::Replay) -> BTreeSet<u8> {
    let game = Game::from_replay(replay);
    let players = game.players.iter().map(|p| p.index);
    let players: Vec<u8> = players.collect();
    game.frames
        .iter()
        .flat_map(|f| players.iter().filter_map(|&p| f.player(p)))
        .map(|p| p.post.character)
        .collect()
}

fn player_report(port: u8, choices: &[Choice], quality: &Report) -> PlayerReport {
    let of_player = choices.iter().filter(|c| c.port == port).map(|c| (port, c));
    let mut found: Vec<Habit> = habits::tables_by(of_player)
        .into_iter()
        .filter(|t| t.total as usize >= habits::MIN_SAMPLES && t.top_share > habits::SHARE)
        .filter_map(|t| {
            let top = t.options.first()?;
            Some(Habit {
                situation: habits::situation(&t.situation)?.name,
                option: top.option.clone(),
                count: top.count,
                total: t.total,
                punished: top.punished,
            })
        })
        .collect();
    // Those the opponent made them pay for first, then the most frequent.
    found.sort_by_key(|h| std::cmp::Reverse((h.punished, h.count)));
    found.truncate(HABITS);

    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let punishes = || quality.conversions.iter().filter(|c| c.attacker == port);
    let di = |kind: &str| {
        let hits = quality.hits.iter().filter(|h| h.defender == port);
        count(hits.filter(|h| h.mistake.as_deref() == Some(kind)).count())
    };
    PlayerReport {
        port,
        habits: found,
        punishes: count(punishes().count()),
        kills: count(punishes().filter(|c| c.kill).count()),
        damage: punishes().map(|c| c.damage).sum(),
        dropped: count(quality.dropped.iter().filter(|d| d.attacker == port).count()),
        no_di: di("mechanical"),
        wrong_di: di("knowledge"),
    }
}

/// A verdict as it stands: the coach's word where there is one, else the detector's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Judged<'a> {
    pub found: &'a Attribution,
    pub class: &'a str,
    pub subcategory: Option<&'a str>,
    /// What the coach did with it, if they looked at it.
    pub review: Option<ReviewStatus>,
}

impl Judged<'_> {
    pub fn dismissed(&self) -> bool {
        self.review == Some(ReviewStatus::Dismissed)
    }

    /// An execution or a decision mistake that stands.
    pub fn is_mistake(&self) -> bool {
        !self.dismissed() && matches!(self.class, attribution::EXECUTION | attribution::DECISION)
    }

    /// `Missed L-cancel`, or the class's name when that is all there is.
    pub fn name(&self) -> &str {
        kind_name(self.class, self.subcategory)
    }

    /// The frame to look at: where the mistake began, or the hit when that isn't known.
    pub fn at(&self) -> svr_core::Frame {
        self.found.mistake_frame.unwrap_or(self.found.frame)
    }

    pub fn key(&self) -> Key {
        key(self.found)
    }
}

/// What a review is about: the verdict's frame and the punished player's port. These stay the same
/// when a later version of the rules thinks otherwise about the punish.
pub type Key = (svr_core::Frame, u8);

pub fn key(a: &Attribution) -> Key {
    (a.frame, a.port)
}

/// The name of a subcategory, or of the class. Ids from a newer version show as they are.
pub fn kind_name<'a>(class: &'a str, sub: Option<&'a str>) -> &'a str {
    match sub {
        Some(s) => subcategory(s).map_or(s, |s| s.name),
        None => class_name(class),
    }
}

pub fn class_name(class: &str) -> &str {
    CLASSES.iter().find(|(id, _)| *id == class).map_or(class, |c| c.1)
}

/// What a class means, for somebody who sees the word for the first time (11.2).
pub fn class_explained(class: &str) -> &'static str {
    match class {
        EXECUTION => {
            "They tried the right thing and the input didn't work: a missed L-cancel or tech, for example"
        }
        DECISION => {
            "The action came out, but it was the wrong one: a move that hit nothing, a roll the opponent waited for"
        }
        OUTPLAYED => "No mistake stands out: the opponent was better there",
        TRADE => "Both were hit at the same time",
        _ => "What the replay shows isn't enough to say why",
    }
}

/// Every verdict with its review, by frame. Reviews of punishes that weren't found (any more) are
/// left out here; the tab still keeps and saves them.
pub fn judge<'a>(verdicts: &'a [Attribution], reviews: &'a [VerdictReview]) -> Vec<Judged<'a>> {
    verdicts
        .iter()
        .map(|found| {
            let review = reviews.iter().find(|r| (r.frame, r.port) == key(found));
            Judged {
                found,
                class: review.map_or(&found.class, |r| &r.class),
                subcategory: match review {
                    Some(r) => r.subcategory.as_deref(),
                    None => found.subcategory.as_deref(),
                },
                review: review.map(|r| r.status),
            }
        })
        .collect()
}

/// How many verdicts a player has of one class, and of each subcategory in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassCount {
    pub class: &'static str,
    pub name: &'static str,
    /// By player, in the order asked for.
    pub total: Vec<u32>,
    /// Those that came up, in the registry's order.
    pub kinds: Vec<(&'static str, Vec<u32>)>,
}

/// The summary's counts: per class, how often each player of `ports` was punished for it. Dismissed
/// verdicts don't count.
pub fn counts(judged: &[Judged], ports: &[u8]) -> Vec<ClassCount> {
    let count = |of: &dyn Fn(&Judged) -> bool| -> Vec<u32> {
        ports
            .iter()
            .map(|&p| {
                let theirs = judged.iter().filter(|j| j.found.port == p && !j.dismissed());
                u32::try_from(theirs.filter(|j| of(j)).count()).unwrap_or(u32::MAX)
            })
            .collect()
    };
    CLASSES
        .iter()
        .map(|&(class, name)| ClassCount {
            class,
            name,
            total: count(&|j| j.class == class),
            kinds: SUBCATEGORIES
                .iter()
                .filter(|s| s.class == class)
                .map(|s| {
                    (
                        s.name,
                        count(&|j| j.class == class && j.subcategory == Some(s.id)),
                    )
                })
                .filter(|(_, n)| n.iter().any(|&n| n > 0))
                .collect(),
        })
        .collect()
}
