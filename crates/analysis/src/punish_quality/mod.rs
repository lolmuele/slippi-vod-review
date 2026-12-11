//! Punish quality and DI (plan step 9.6): how much each punish got compared with what the matchup
//! usually gets, punishes dropped while the opponent was still in a bad spot, missed kill confirms,
//! and the DI held on every hit.
//!
//! [`analyze`] returns a game's [`Report`]:
//! - [`ConversionQuality`]: every conversion's damage next to the [`Benchmark`]'s average for the
//!   same attacker and defender characters from a similar starting percent. The benchmark is built
//!   from the user's own replays ([`Benchmark::add`]) and never shipped; with an empty one there's
//!   no comparison.
//! - [`Dropped`]: conversions that ended while the opponent was in a bad spot the punisher didn't
//!   follow up: a missed tech, helpless offstage, a missed regrab (`dropped.rs`).
//! - [`MissedKill`]: a hit at kill percent with a move the punisher usually kills with or sets
//!   kills up with (from the benchmark), in a conversion that didn't kill.
//! - [`HitDi`]: every hit with knockback: the stick at the end of hitlag, the DI it gave (in / out
//!   / survival / none), what happened next, and whether another DI would plausibly have saved the
//!   stock or escaped the combo, with no DI (mechanical) and wrong DI (knowledge) told apart
//!   (`di.rs`).
//!
//! Frames are Slippi frame indexes, ports are port indexes (0 = P1); characters in the benchmark
//! are external character ids. Conversions only exist in 1v1 games (as in slippi-js).
//!
//! ```no_run
//! use svr_analysis::punish_quality::{Benchmark, analyze_replay};
//! let replay = svr_replay::read_frames(std::path::Path::new("game.slp"))?;
//! let report = analyze_replay(&replay, &Benchmark::default());
//! for d in &report.dropped {
//!     println!("P{} dropped a punish on P{}: {}", d.attacker + 1, d.defender + 1, d.kind);
//! }
//! # Ok::<(), svr_replay::ReadError>(())
//! ```

mod benchmark;
mod di;
mod dropped;
#[cfg(test)]
mod tests;

pub use benchmark::{Benchmark, DamageCell, KillCell, MIN_KILL_MOVE, MIN_KILLS, MIN_SAMPLES, PERCENT_BUCKET};
pub use di::{BlastZones, DEADZONE, DI_DEGREES, KNOCKBACK_DECAY, MIN_SPEED, PARALLEL, STRONG, blast_zones};
pub use dropped::{FOLLOW, OFFSTAGE_WITHIN, REGRAB_WITHIN, TECH_WITHIN};

use crate::events::Ctx;
use crate::stats::{Conversion, Game, Stats};
use serde::{Deserialize, Serialize};
use svr_core::Frame;
use svr_core::melee;
use svr_core::settings::EventThresholds;

/// A game's punish quality and DI.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub conversions: Vec<ConversionQuality>,
    pub dropped: Vec<Dropped>,
    pub missed_kills: Vec<MissedKill>,
    pub hits: Vec<HitDi>,
}

/// A conversion's damage next to what the matchup usually gets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversionQuality {
    pub frame: Frame,
    pub attacker: u8,
    pub defender: u8,
    pub start_percent: f64,
    pub damage: f64,
    pub hits: u32,
    pub kill: bool,
    /// The benchmark's average damage from a similar starting percent, when it has
    /// [`MIN_SAMPLES`] conversions there.
    pub expected: Option<f64>,
    /// How many conversions the benchmark has there.
    pub samples: u32,
}

/// A punish that ended while the opponent was still in a bad spot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dropped {
    /// The conversion's start.
    pub frame: Frame,
    pub attacker: u8,
    pub defender: u8,
    /// The conversion's last hit.
    pub last_hit: Frame,
    /// `missed tech`, `offstage` (helpless offstage and got back untouched) or `regrab missed`.
    pub kind: String,
    /// When the bad spot started (the missed tech, the first helpless frame offstage, the regrab).
    pub at: Frame,
    /// When the opponent was safe again (up from the ground, back on the stage or ledge, out of
    /// reach after the regrab).
    pub until: Frame,
    /// The opponent's percent then.
    pub percent: f32,
}

/// A hit at kill percent, with a move the punisher usually kills from, in a conversion that
/// didn't kill.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissedKill {
    /// The hit.
    pub frame: Frame,
    /// The conversion's start.
    pub conversion: Frame,
    pub attacker: u8,
    pub defender: u8,
    pub move_name: String,
    /// The defender's percent before the hit.
    pub percent: f32,
    /// The benchmark's median percent the defender's character was killed at by this attacker's.
    pub kill_percent: f32,
    /// How many kills of this attacker on this defender the benchmark has.
    pub kills: u32,
}

/// The DI on one hit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HitDi {
    /// The hit (the defender's percent went up).
    pub frame: Frame,
    pub attacker: u8,
    pub defender: u8,
    pub move_name: String,
    /// The defender's percent after the hit.
    pub percent: f32,
    /// The frame the stick was read: the last frame of hitlag.
    pub di_frame: Frame,
    /// The control stick there (x right, y up).
    pub stick: [f32; 2],
    /// The launch velocity after hitlag, units per frame.
    pub knockback: [f32; 2],
    pub speed: f32,
    /// The launch angle (degrees, 0 = right, 90 = up), and the angle without the DI (estimated).
    pub angle: f32,
    pub base_angle: f32,
    /// `none`, `in` (towards the stage's middle), `out`, or `survival` (a strong upward launch
    /// turned towards the diagonal).
    pub di: String,
    /// The DI turned the launch away from the attacker.
    pub away: bool,
    /// A launch of at least [`STRONG`] units per frame.
    pub strong: bool,
    /// `died` (lost the stock before being hit again or safe), `combo` (hit again by the same
    /// attacker in the same conversion) or `escaped`.
    pub outcome: String,
    /// `stock` (the best DI would have kept them inside the blast zones in the knockback model) or
    /// `combo` (they were comboed after DI that didn't turn them away from the attacker).
    pub could_have_helped: Option<String>,
    /// For those: `mechanical` (no DI: stick neutral) or `knowledge` (DI held, the wrong way).
    pub mistake: Option<String>,
}

/// Punish quality and DI of a game, `stats` being 5.0's ([`crate::stats::compute`]).
pub fn analyze(game: &Game, stats: &Stats, bench: &Benchmark) -> Report {
    let t = EventThresholds::default();
    let cx = Ctx::new(game, &t);
    Report {
        conversions: stats
            .conversions
            .iter()
            .filter_map(|c| quality(&cx, c, bench))
            .collect(),
        dropped: dropped::detect(&cx, stats),
        missed_kills: missed_kills(&cx, stats, bench),
        hits: di::hits(&cx, stats),
    }
}

/// [`analyze`] on a replay.
pub fn analyze_replay(replay: &svr_replay::Replay, bench: &Benchmark) -> Report {
    let game = Game::from_replay(replay);
    let stats = crate::stats::compute(&game);
    analyze(&game, &stats, bench)
}

/// The external character id of `port` at frame number `f`.
pub(crate) fn character(cx: &Ctx, port: u8, f: Frame) -> Option<u8> {
    let frame = cx.game.frame(f).or(cx.game.frames.first())?;
    melee::external_character(frame.player(port)?.post.character)
}

fn quality(cx: &Ctx, c: &Conversion, bench: &Benchmark) -> Option<ConversionQuality> {
    let combo = &c.combo;
    if combo.moves.is_empty() {
        return None;
    }
    let (a, d) = (combo.last_hit_by, combo.player_index);
    let cell = match (
        character(cx, a, combo.start_frame),
        character(cx, d, combo.start_frame),
    ) {
        (Some(ca), Some(cd)) => bench.damage(ca, cd, combo.start_percent),
        _ => None,
    };
    let samples = cell.map_or(0, |c| c.count);
    Some(ConversionQuality {
        frame: combo.start_frame,
        attacker: a,
        defender: d,
        start_percent: combo.start_percent,
        damage: crate::events::round1((combo.current_percent - combo.start_percent).max(0.0) as f32),
        hits: u32::try_from(combo.moves.len()).unwrap_or(u32::MAX),
        kill: combo.did_kill,
        expected: cell
            .filter(|c| c.count >= MIN_SAMPLES)
            .map(|c| crate::events::round1((c.total / f64::from(c.count)) as f32)),
        samples,
    })
}

/// The defender's percent on the frame before `f`.
pub(crate) fn percent_before(cx: &Ctx, port: u8, f: Frame) -> f32 {
    cx.game
        .frame(f - 1)
        .and_then(|fr| fr.player(port))
        .map_or(0.0, |p| p.post.percent)
}

fn missed_kills(cx: &Ctx, stats: &Stats, bench: &Benchmark) -> Vec<MissedKill> {
    let mut out = Vec::new();
    for c in stats.conversions.iter().filter(|c| !c.combo.did_kill) {
        let combo = &c.combo;
        let (a, d) = (combo.last_hit_by, combo.player_index);
        let (Some(ca), Some(cd)) = (
            character(cx, a, combo.start_frame),
            character(cx, d, combo.start_frame),
        ) else {
            continue;
        };
        let Some(cell) = bench.kills(ca, cd).filter(|k| k.count() >= MIN_KILLS) else {
            continue;
        };
        let Some(kill_percent) = cell.median_percent() else {
            continue;
        };
        let hit = combo.moves.iter().find(|m| {
            percent_before(cx, d, m.frame) >= kill_percent && cell.move_count(m.move_id) >= MIN_KILL_MOVE
        });
        if let Some(m) = hit {
            out.push(MissedKill {
                frame: m.frame,
                conversion: combo.start_frame,
                attacker: a,
                defender: d,
                move_name: melee::move_name(m.move_id).to_string(),
                percent: percent_before(cx, d, m.frame),
                kill_percent,
                kills: cell.count(),
            });
        }
    }
    out
}

/// The frame index of frame number `f`.
pub(crate) fn index(cx: &Ctx, f: Frame) -> Option<usize> {
    let first = cx.game.frames.first()?.frame;
    usize::try_from(i64::from(f) - i64::from(first)).ok()
}
