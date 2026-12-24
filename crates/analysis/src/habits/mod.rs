//! Habits and predictability (plan step 9.4): what each player chooses in situations that come up
//! again and again, how predictable that is, and when the opponent punished a habit.
//!
//! [`analyze`] turns a game into [`Choice`]s: one per time a player was in a [situation](SITUATIONS)
//! and picked an option, with whether the opponent hit or grabbed them right after it. [`tables`]
//! (one game, by port) and [`tables_by`] (any key, for a set of replays: 9.8) count them into
//! [`Table`]s with the most common option's share and the entropy. The `punished-habit` event (in
//! 5.1's registry) marks a punished choice that had become a habit; 9.2 reads it as evidence of a
//! read.
//!
//! Each situation is its own module; its doc says exactly what counts as the situation, what the
//! options are and how long after the choice a hit counts as punishing it. Frames are Slippi frame
//! indexes, ports are port indexes (0 = P1). "Toward" and "away" are relative to the opponent's
//! side at the moment of the choice (the closest opponent in doubles).
//!
//! ```no_run
//! let replay = svr_replay::read_frames(std::path::Path::new("game.slp"))?;
//! let choices = svr_analysis::habits::analyze_replay(&replay);
//! for t in svr_analysis::habits::tables(&choices) {
//!     println!("P{} {}: {:?} (top {:.0}%)", t.player + 1, t.situation, t.options, t.top_share * 100.0);
//! }
//! # Ok::<(), svr_replay::ReadError>(())
//! ```

mod action;
mod landing;
mod ledge;
mod recovery;
mod shield;
mod tech;
#[cfg(test)]
mod tests;

use crate::events::{Ctx, NewEvent};
use crate::stats::Game;
use crate::stats::state::is_grabbed;
use serde::{Deserialize, Serialize};
use svr_core::Frame;
use svr_core::settings::EventThresholds;
use svr_core::types::GameEvent;

/// One choice a player made in a situation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    /// The situation's id in [`SITUATIONS`].
    pub situation: String,
    pub port: u8,
    /// The frame the option started (each module says which).
    pub frame: Frame,
    /// The option, e.g. `roll`, `tech away`, `grab`.
    pub option: String,
    /// The opponent who hit or grabbed them within the situation's window after the choice.
    pub punished_by: Option<u8>,
    /// The frame of that hit or grab.
    pub punished_at: Option<Frame>,
}

impl Choice {
    pub fn punished(&self) -> bool {
        self.punished_at.is_some()
    }
}

/// A situation: what the UI shows for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Situation {
    pub id: &'static str,
    pub name: &'static str,
    /// What counts as the situation and its options.
    pub description: &'static str,
}

pub const LEDGE: &str = "ledge";
pub const TECH: &str = "tech";
pub const GETUP: &str = "getup";
pub const OUT_OF_SHIELD: &str = "out-of-shield";
pub const SHIELD_PRESSURE: &str = "shield-pressure";
pub const LANDING: &str = "landing";
pub const RECOVERY: &str = "recovery";
pub const RECOVERY_MOVE: &str = "recovery-move";

/// Every situation, in the order the UI lists them.
pub const SITUATIONS: [Situation; 8] = [
    Situation {
        id: LEDGE,
        name: "Ledge option",
        description: "Letting go of the ledge (5.1's ledge options): get up, get-up attack, roll, jump, drop, drop jump, ledgedash.",
    },
    Situation {
        id: TECH,
        name: "Tech",
        description: "Hitting the ground in tumble: tech in place, toward or away from the opponent, or missed.",
    },
    Situation {
        id: GETUP,
        name: "Get-up after a missed tech",
        description: "Getting up after a missed tech: get up, get-up attack, roll toward or away.",
    },
    Situation {
        id: OUT_OF_SHIELD,
        name: "Out of shield",
        description: "The first action after a hit on the shield: grab, jump, wavedash, up-smash, roll, spot dodge, drop shield, attack … or holding shield.",
    },
    Situation {
        id: SHIELD_PRESSURE,
        name: "Response to shield pressure",
        description: "The first action after the last hit of a shield pressure (5.1's event, 3+ hits): the same options as out of shield.",
    },
    Situation {
        id: LANDING,
        name: "After landing",
        description: "The first action after landing from a jump or aerial near the opponent: dash toward or away, jump, shield, attack, grab, wait …",
    },
    Situation {
        id: RECOVERY,
        name: "Recovery route",
        description: "Getting back after being knocked offstage (5.1's recoveries): to the ledge, high onto the stage, or low onto the stage.",
    },
    Situation {
        id: RECOVERY_MOVE,
        name: "Recovery move",
        description: "The last move of a recovery: a special (up-B, side-B …), an air dodge, the double jump, or just drifting.",
    },
];

/// The registry entry for an id.
pub fn situation(id: &str) -> Option<&'static Situation> {
    SITUATIONS.iter().find(|s| s.id == id)
}

/// Every choice in a game, sorted by frame (then port and situation order). `events` are the
/// game's 5.1 events ([`crate::events::detect`]); the ledge, recovery and shield-pressure
/// situations come from them.
pub fn analyze(game: &Game, events: &[GameEvent]) -> Vec<Choice> {
    let t = EventThresholds::default();
    choices(&Ctx::new(game, &t), events)
}

/// [`analyze`] on a replay (computes the stats and events it needs).
pub fn analyze_replay(replay: &svr_replay::Replay) -> Vec<Choice> {
    let game = Game::from_replay(replay);
    let events = crate::events::detect(&game, &crate::stats::compute(&game), &EventThresholds::default());
    analyze(&game, &events)
}

pub(crate) fn choices(cx: &Ctx, events: &[GameEvent]) -> Vec<Choice> {
    let mut out = Vec::new();
    ledge::choices(cx, events, &mut out);
    tech::choices(cx, &mut out);
    shield::choices(cx, events, &mut out);
    landing::choices(cx, &mut out);
    recovery::choices(cx, events, &mut out);
    let rank = |s: &str| SITUATIONS.iter().position(|k| k.id == s).unwrap_or(usize::MAX);
    out.sort_by_key(|c| (c.frame, c.port, rank(&c.situation)));
    out
}

// ---- Tables ----

/// How often one option was chosen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptionCount {
    pub option: String,
    pub count: u32,
    /// How many of those were punished.
    pub punished: u32,
}

/// One player's options in one situation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Table<K> {
    pub player: K,
    pub situation: String,
    pub total: u32,
    /// Most common first (ties by name).
    pub options: Vec<OptionCount>,
    /// The most common option's share of `total` (1.0 = always the same): the predictability.
    pub top_share: f64,
    /// Shannon entropy of the options in bits (0 = always the same; 1 = two options half and half).
    pub entropy: f64,
}

/// Tables for one game, by port (ports, then [`SITUATIONS`] order).
pub fn tables(choices: &[Choice]) -> Vec<Table<u8>> {
    tables_by(choices.iter().map(|c| (c.port, c)))
}

/// Tables for any player key, e.g. a connect code across a set of replays (9.8): pass each
/// choice with the key of the player who made it. Sorted by key, then [`SITUATIONS`] order.
pub fn tables_by<'a, K: Ord + Clone>(items: impl IntoIterator<Item = (K, &'a Choice)>) -> Vec<Table<K>> {
    let mut groups: Vec<(K, String, Vec<OptionCount>)> = Vec::new();
    for (key, c) in items {
        let i = match groups.iter().position(|(k, s, _)| *k == key && *s == c.situation) {
            Some(i) => i,
            None => {
                groups.push((key, c.situation.clone(), Vec::new()));
                groups.len() - 1
            }
        };
        let Some((_, _, options)) = groups.get_mut(i) else {
            continue;
        };
        let j = match options.iter().position(|o| o.option == c.option) {
            Some(j) => j,
            None => {
                options.push(OptionCount {
                    option: c.option.clone(),
                    count: 0,
                    punished: 0,
                });
                options.len() - 1
            }
        };
        if let Some(o) = options.get_mut(j) {
            o.count += 1;
            o.punished += u32::from(c.punished());
        }
    }
    let rank = |s: &str| SITUATIONS.iter().position(|k| k.id == s).unwrap_or(usize::MAX);
    let mut out: Vec<Table<K>> = groups
        .into_iter()
        .map(|(player, situation, mut options)| {
            options.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.option.cmp(&b.option)));
            let total: u32 = options.iter().map(|o| o.count).sum();
            let top = options.first().map_or(0, |o| o.count);
            let share = |n: u32| {
                if total == 0 {
                    0.0
                } else {
                    f64::from(n) / f64::from(total)
                }
            };
            let entropy = options
                .iter()
                .map(|o| share(o.count))
                .filter(|&p| p > 0.0)
                .map(|p| -p * p.log2())
                .sum::<f64>()
                .max(0.0);
            Table {
                player,
                situation,
                total,
                options,
                top_share: share(top),
                entropy,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        a.player
            .cmp(&b.player)
            .then_with(|| rank(&a.situation).cmp(&rank(&b.situation)))
    });
    out
}

// ---- Punished habits ----

/// The same option this many times in a row is a habit.
pub const STREAK: usize = 3;
/// …or chosen more often than this share of the time so far,
pub const SHARE: f64 = 0.6;
/// …once the situation came up at least this often.
pub const MIN_SAMPLES: usize = 5;

/// `punished-habit` events: a punished choice that was the same option as the [`STREAK`] − 1
/// before it (in that player's situation), or whose option had been chosen more than [`SHARE`]
/// of the time so far once the situation had come up [`MIN_SAMPLES`] times (this choice
/// included). Only earlier choices count: the opponent could have seen them.
pub(crate) fn punished_habit_events(cx: &Ctx, events: &[GameEvent]) -> Vec<GameEvent> {
    habit_events(cx, &choices(cx, events))
}

/// [`punished_habit_events`] from the game's choices (sorted by frame).
fn habit_events(cx: &Ctx, all: &[Choice]) -> Vec<GameEvent> {
    let mut out = Vec::new();
    for p in cx.ports() {
        for s in &SITUATIONS {
            let seq: Vec<&Choice> = all
                .iter()
                .filter(|c| c.port == p && c.situation == s.id)
                .collect();
            for (n, c) in seq.iter().enumerate() {
                let (Some(by), Some(at)) = (c.punished_by, c.punished_at) else {
                    continue;
                };
                let so_far = &seq[..=n];
                let streak = so_far.iter().rev().take_while(|d| d.option == c.option).count();
                let times = so_far.iter().filter(|d| d.option == c.option).count();
                let share = times as f64 / so_far.len() as f64;
                let habit = streak >= STREAK || (so_far.len() >= MIN_SAMPLES && share > SHARE);
                if !habit {
                    continue;
                }
                let why = if streak >= STREAK {
                    format!("{streak} times in a row")
                } else {
                    format!("{times} of {}", so_far.len())
                };
                out.push(
                    NewEvent {
                        kind: "punished-habit",
                        // (a hit during the landing comes before what they did after it)
                        start: c.frame.min(at),
                        end: Some(c.frame.max(at)),
                        actor: Some(by),
                        target: Some(p),
                        label: format!(
                            "{} punishes {}'s habit: {} — {} ({why})",
                            cx.name(by),
                            cx.name(p),
                            s.name.to_lowercase(),
                            c.option
                        ),
                        data: serde_json::json!({
                            "situation": s.id, "option": c.option, "streak": streak, "times": times,
                            "samples": so_far.len(), "share": crate::events::round1(share as f32 * 100.0) / 100.0,
                        }),
                    }
                    .into(),
                );
            }
        }
    }
    out
}

// ---- What the situations share ----

/// The frame index of frame number `f`.
pub(crate) fn index(cx: &Ctx, f: Frame) -> Option<usize> {
    let first = cx.game.frames.first()?.frame;
    usize::try_from(i64::from(f) - i64::from(first)).ok()
}

/// The first frame index in `from..=to` where an opponent hits or grabs `p`, and who.
pub(crate) fn punished(cx: &Ctx, p: u8, from: usize, to: usize) -> Option<(usize, u8)> {
    for j in from.max(1)..=to.min(cx.len().saturating_sub(1)) {
        if let Some((hitter, _)) = cx.hit_by(j, p) {
            return Some((j, hitter));
        }
        let (Some(prev), Some(cur)) = (cx.post(j - 1, p), cx.post(j, p)) else {
            continue;
        };
        if is_grabbed(cur.state)
            && !is_grabbed(prev.state)
            && let Some(o) = cx.opponent_of(j, p)
        {
            return Some((j, o));
        }
    }
    None
}

/// A choice at frame index `i`, punished if an opponent hits or grabs them in `i..=i + window`.
pub(crate) fn choice(cx: &Ctx, situation: &str, p: u8, i: usize, option: &str, window: usize) -> Choice {
    let hit = punished(cx, p, i, i + window);
    Choice {
        situation: situation.to_string(),
        port: p,
        frame: cx.frame(i),
        option: option.to_string(),
        punished_by: hit.map(|(_, by)| by),
        punished_at: hit.map(|(j, _)| cx.frame(j)),
    }
}

/// +1 when the opponent closest to `p` at frame index `i` is to the right, −1 to the left, 0 if
/// there's none or they're level.
pub(crate) fn opponent_side(cx: &Ctx, p: u8, i: usize) -> f32 {
    let (Some(o), Some(me)) = (cx.opponent_of(i, p), cx.post(i, p)) else {
        return 0.0;
    };
    cx.post(i, o).map_or(0.0, |q| (q.x - me.x).signum())
}

/// `toward` if moving by `dx` takes `p` towards the opponent's side at `i`, else `away`.
pub(crate) fn toward_or_away(cx: &Ctx, p: u8, i: usize, dx: f32) -> &'static str {
    if dx * opponent_side(cx, p, i) > 0.0 {
        "toward"
    } else {
        "away"
    }
}

/// The first frame index after `i` whose state differs from `i`'s (or the end).
pub(crate) fn state_end(cx: &Ctx, p: u8, i: usize) -> usize {
    let s = cx.post(i, p).map(|q| q.state);
    let mut j = i + 1;
    while j < cx.len() && cx.post(j, p).map(|q| q.state) == s {
        j += 1;
    }
    j
}

/// `i` is the first frame of its state.
pub(crate) fn starts(cx: &Ctx, p: u8, i: usize) -> bool {
    let Some(cur) = cx.post(i, p) else { return false };
    i == 0 || cx.post(i - 1, p).is_none_or(|q| q.state != cur.state)
}
