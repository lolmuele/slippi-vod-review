//! Game event detection (plan step 5.1): stocks taken, punishes, edgeguards, openings, tech chases,
//! ledge options, shield pressure, recoveries and self-destructs, as [`GameEvent`]s for the
//! timeline (5.2) and markers (5.3). Step 9.4 adds punished habits ([`crate::habits`]).
//!
//! Every detector reads the same [`Game`] the stats use (plus the stats' conversions), so events
//! and the details panel agree. Frames are Slippi frame indexes; ports are port indexes (0 = P1).
//! [`EVENT_TYPES`] lists the types with their names, colours and whether they are shown by default.
//!
//! ```no_run
//! let replay = svr_replay::read_frames(std::path::Path::new("game.slp"))?;
//! let thresholds = svr_core::settings::EventThresholds::default();
//! let events = svr_analysis::events::detect_replay(&replay, &thresholds);
//! # Ok::<(), svr_replay::ReadError>(())
//! ```
//!
//! [`Worker`] runs detection on a background thread and caches the results by the file's SHA-256.
//!
//! What each detector counts, and the hand-checked fixture frames its tests use, are in
//! `test/fixtures/README.md`. Most need a 1v1 game or Slippi ≥ 2.0 data (airborne, jumps); in
//! other games they find what they can and never fail.

mod edge;
mod geometry;
mod ledge;
mod punish;
mod shield;
mod stocks;
mod tech;
#[cfg(test)]
mod tests;
mod worker;

pub use geometry::{Edges, edges};
pub use worker::{Done, Worker};

use crate::stats::state::{is_dead, is_down, is_punished, is_teching};
use crate::stats::{self, Game, Post, Stats};
use svr_core::settings::EventThresholds;
use svr_core::types::{GameEvent, Rgba};
use svr_core::{Frame, melee};

/// An event type: what the timeline and the settings show for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventType {
    /// The id in [`GameEvent::kind`] and in a tab's `enabled_event_types`.
    pub id: &'static str,
    pub name: &'static str,
    /// What it means, for tooltips and the settings.
    pub description: &'static str,
    pub color: Rgba,
    /// Shown in a new tab unless the user changes it.
    pub enabled_by_default: bool,
}

const fn ty(
    id: &'static str,
    name: &'static str,
    description: &'static str,
    rgb: [u8; 3],
    on: bool,
) -> EventType {
    EventType {
        id,
        name,
        description,
        color: Rgba([rgb[0], rgb[1], rgb[2], 255]),
        enabled_by_default: on,
    }
}

/// Every event type, in the order the UI lists them.
pub const EVENT_TYPES: [EventType; 15] = [
    ty(
        "stock-taken",
        "Stock taken",
        "A player loses a stock: who took it, with which move and at what percent.",
        [235, 64, 52],
        true,
    ),
    ty(
        "long-punish",
        "Long punish",
        "A punish of at least 4 hits or 40 %, unless the settings file says otherwise.",
        [245, 158, 11],
        true,
    ),
    ty(
        "punish",
        "Punish",
        "A shorter punish: two or more hits, or a kill, that isn't long.",
        [250, 204, 21],
        false,
    ),
    ty(
        "edgeguard",
        "Edgeguard",
        "A player offstage who has used their jump or is in a recovery move gets hit there (or the opponent holds the ledge as they fall); a success if they die before getting back.",
        [168, 85, 247],
        true,
    ),
    ty(
        "neutral-win",
        "Neutral win",
        "The first hit of a punish while neither player was being punished.",
        [34, 197, 94],
        false,
    ),
    ty(
        "counter-hit",
        "Counter hit",
        "The first hit of a punish by a player who was being punished.",
        [20, 184, 166],
        false,
    ),
    ty(
        "trade",
        "Trade",
        "Both players start a punish on the same frame.",
        [148, 163, 184],
        false,
    ),
    ty(
        "tech-chase",
        "Tech chase",
        "A player techs or misses a tech, and the opponent hits or grabs them within a second.",
        [59, 130, 246],
        true,
    ),
    ty(
        "missed-tech",
        "Missed tech",
        "A player hits the ground without teching, and what they did next (get up, roll, get-up attack, …).",
        [96, 165, 250],
        false,
    ),
    ty(
        "ledge-option",
        "Ledge option",
        "What a player does from the ledge: get up, get-up attack, roll, jump, drop, ledgedash.",
        [236, 72, 153],
        false,
    ),
    ty(
        "shield-pressure",
        "Shield pressure",
        "A player hits the opponent's shield three or more times in a row.",
        [6, 182, 212],
        false,
    ),
    ty(
        "shield-break",
        "Shield break",
        "A player's shield breaks, and whether the opponent punished it.",
        [217, 70, 239],
        true,
    ),
    ty(
        "recovery",
        "Recovery",
        "A player gets back to the stage or the ledge after being knocked offstage.",
        [132, 204, 22],
        false,
    ),
    ty(
        "self-destruct",
        "Self-destruct",
        "A player dies without being hit since they last stood on the stage or held the ledge.",
        [120, 113, 108],
        true,
    ),
    ty(
        "punished-habit",
        "Punished habit",
        "A player picks the same option again (3 times in a row, or most of the time) in a repeated situation, and the opponent punishes it (9.4).",
        [244, 114, 182],
        false,
    ),
];

/// The registry entry for an id.
pub fn event_type(id: &str) -> Option<&'static EventType> {
    EVENT_TYPES.iter().find(|t| t.id == id)
}

/// Ids of the types shown by default (for a new tab's `enabled_event_types`).
pub fn default_enabled() -> Vec<String> {
    EVENT_TYPES
        .iter()
        .filter(|t| t.enabled_by_default)
        .map(|t| t.id.to_string())
        .collect()
}

/// Every event in a game, sorted by start frame (then by registry order).
pub fn detect(game: &Game, stats: &Stats, thresholds: &EventThresholds) -> Vec<GameEvent> {
    let cx = Ctx::new(game, thresholds);
    let mut out = Vec::new();
    stocks::detect(&cx, &mut out);
    punish::detect(&cx, stats, &mut out);
    edge::detect(&cx, &mut out);
    tech::detect(&cx, &mut out);
    ledge::detect(&cx, &mut out);
    shield::detect(&cx, &mut out);
    let habits = crate::habits::punished_habit_events(&cx, &out);
    out.extend(habits);
    let rank = |k: &str| EVENT_TYPES.iter().position(|t| t.id == k).unwrap_or(usize::MAX);
    out.sort_by(|a, b| {
        (a.frame_start, rank(&a.kind), a.actor_port, a.target_port).cmp(&(
            b.frame_start,
            rank(&b.kind),
            b.actor_port,
            b.target_port,
        ))
    });
    out
}

/// [`detect`] on a replay (computes the stats it needs).
pub fn detect_replay(replay: &svr_replay::Replay, thresholds: &EventThresholds) -> Vec<GameEvent> {
    let game = Game::from_replay(replay);
    let stats = stats::compute(&game);
    detect(&game, &stats, thresholds)
}

// ---- What the detectors share ----

/// Action states the detectors look for (Melee's ids, as in `svr_core::melee::ACTION_STATES`).
pub(crate) mod states {
    pub const RESPAWN_PLATFORM: u16 = 0x0c;
    pub const RESPAWN_PLATFORM_WAIT: u16 = 0x0d;
    pub const DOUBLE_JUMP_FORWARD: u16 = 0x1b;
    pub const DOUBLE_JUMP_BACKWARD: u16 = 0x1c;
    pub const SPECIAL_FALL_FIRST: u16 = 0x23;
    pub const SPECIAL_FALL_LAST: u16 = 0x25;
    pub const SHIELDSTUN: u16 = 0xb5;
    /// Missed tech (face up); the face-up "down" states follow it (lying, hit while lying, get up, …).
    pub const DOWN_UP: u16 = 0xb7;
    /// Missed tech (face down), followed by the face-down states.
    pub const DOWN_DOWN: u16 = 0xbf;
    pub const DOWN_LAST: u16 = 0xc6;
    pub const TECH_IN_PLACE: u16 = 0xc7;
    pub const TECH_FORWARD: u16 = 0xc8;
    pub const TECH_BACKWARD: u16 = 0xc9;
    pub const SHIELD_BREAK_FLY: u16 = 0xcd;
    /// Shield break dizzy, the last shield-break state.
    pub const SHIELD_BREAK_LAST: u16 = 0xd3;
    pub const AIR_DODGE: u16 = 0xec;
    pub const LEDGE_CATCH: u16 = 0xfc;
    pub const LEDGE_HANG: u16 = 0xfd;
    pub const LEDGE_GETUP_SLOW: u16 = 0xfe;
    pub const LEDGE_GETUP: u16 = 0xff;
    pub const LEDGE_ATTACK_SLOW: u16 = 0x100;
    pub const LEDGE_ATTACK: u16 = 0x101;
    pub const LEDGE_ROLL_SLOW: u16 = 0x102;
    pub const LEDGE_ROLL: u16 = 0x103;
    pub const LEDGE_JUMP_SLOW_1: u16 = 0x104;
    pub const LEDGE_JUMP_SLOW_2: u16 = 0x105;
    pub const LEDGE_JUMP_1: u16 = 0x106;
    pub const LEDGE_JUMP_2: u16 = 0x107;
    /// The first character-specific state (specials, mostly).
    pub const FIRST_CHARACTER_STATE: u16 = 0x155;

    /// Holding the ledge or doing a ledge action.
    pub fn on_ledge(s: u16) -> bool {
        (LEDGE_CATCH..=LEDGE_JUMP_2).contains(&s)
    }

    /// Hanging from the ledge (catching it or waiting).
    pub fn hanging(s: u16) -> bool {
        s == LEDGE_CATCH || s == LEDGE_HANG
    }

    pub fn respawning(s: u16) -> bool {
        s == RESPAWN_PLATFORM || s == RESPAWN_PLATFORM_WAIT
    }

    pub fn double_jumping(s: u16) -> bool {
        s == DOUBLE_JUMP_FORWARD || s == DOUBLE_JUMP_BACKWARD
    }

    /// Kirby's and Jigglypuff's mid-air jumps (first to fifth): their character states
    /// 0x155–0x159 (internal character ids 0x04 and 0x0f), not special moves.
    pub fn multi_jump(character: u8, s: u16) -> bool {
        matches!(character, 0x04 | 0x0f) && (0x155..=0x159).contains(&s)
    }

    /// Peach floating (internal character id 0x09): her first character state, and she can act out of it.
    pub fn floating(character: u8, s: u16) -> bool {
        character == 0x09 && s == 0x155
    }

    /// In special fall (helpless) or a character-specific move (an up-B, a side-B …).
    pub fn recovery_move(s: u16) -> bool {
        (SPECIAL_FALL_FIRST..=SPECIAL_FALL_LAST).contains(&s) || s >= FIRST_CHARACTER_STATE
    }

    pub fn shield_broken(s: u16) -> bool {
        (SHIELD_BREAK_FLY..=SHIELD_BREAK_LAST).contains(&s)
    }
}

/// A game being searched: the frames, the thresholds and the players' display names.
pub(crate) struct Ctx<'a> {
    pub game: &'a Game,
    pub t: &'a EventThresholds,
    pub edges: Option<Edges>,
    names: [String; 4],
}

impl<'a> Ctx<'a> {
    pub fn new(game: &'a Game, t: &'a EventThresholds) -> Self {
        let character = |port: u8| {
            game.frames
                .first()
                .and_then(|f| f.player(port))
                .and_then(|p| melee::external_character(p.post.character))
                .map_or("?", melee::character_short_name)
        };
        let mut names: [String; 4] = Default::default();
        for p in &game.players {
            let c = character(p.index);
            let shared = game
                .players
                .iter()
                .any(|q| q.index != p.index && character(q.index) == c);
            if let Some(n) = names.get_mut(usize::from(p.index)) {
                *n = if shared {
                    format!("{c} (P{})", p.index + 1)
                } else {
                    c.to_string()
                };
            }
        }
        Self {
            game,
            t,
            edges: edges(game.stage),
            names,
        }
    }

    pub fn name(&self, port: u8) -> &str {
        self.names.get(usize::from(port)).map_or("?", String::as_str)
    }

    pub fn ports(&self) -> impl Iterator<Item = u8> + '_ {
        self.game.players.iter().map(|p| p.index)
    }

    pub fn len(&self) -> usize {
        self.game.frames.len()
    }

    /// The frame number of frame index `i`.
    pub fn frame(&self, i: usize) -> Frame {
        self.game.frames.get(i).map_or(Frame::MIN, |f| f.frame)
    }

    pub fn post(&self, i: usize, port: u8) -> Option<&Post> {
        Some(&self.game.frames.get(i)?.player(port)?.post)
    }

    /// `a` and `b` are on different sides (different players, and different teams in teams games).
    pub fn opponents(&self, a: u8, b: u8) -> bool {
        if a == b {
            return false;
        }
        if !self.game.is_teams {
            return true;
        }
        let team = |p: u8| {
            self.game
                .players
                .iter()
                .find(|q| q.index == p)
                .and_then(|q| q.team)
        };
        team(a) != team(b) || team(a).is_none()
    }

    /// If `port` took damage from an opponent on frame index `i`: who hit them and how much.
    pub fn hit_by(&self, i: usize, port: u8) -> Option<(u8, f32)> {
        let prev = self.post(i.checked_sub(1)?, port)?;
        let cur = self.post(i, port)?;
        let damage = cur.percent - prev.percent;
        if damage <= 0.001 || is_dead(cur.state) {
            return None;
        }
        let hitter = cur.last_hit_by.filter(|&h| self.opponents(h, port))?;
        Some((hitter, damage))
    }

    /// The opponent most likely to be acting on `port` at frame index `i`: the only one in 1v1,
    /// else the closest.
    pub fn opponent_of(&self, i: usize, port: u8) -> Option<u8> {
        let me = self.post(i, port)?;
        self.ports()
            .filter(|&q| self.opponents(q, port))
            .filter_map(|q| {
                let o = self.post(i, q)?;
                Some((q, (o.x - me.x).hypot(o.y - me.y)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(q, _)| q)
    }

    /// An opponent of `port` hanging from the ledge in the `window` frames up to frame index `i`
    /// (a ledgehog: the ledge was taken when `port` needed it), on the side `port` is on.
    pub fn ledge_holder(&self, i: usize, port: u8, window: usize) -> Option<u8> {
        let from = i.saturating_sub(window);
        // Where they were before `i`: at a death the position may be gone.
        let x = self.post(i.saturating_sub(1), port)?.x;
        self.ports().filter(|&q| self.opponents(q, port)).find(|&q| {
            (from..=i).any(|j| {
                self.post(j, q)
                    .is_some_and(|o| states::hanging(o.state) && o.x * x > 0.0)
            })
        })
    }

    /// Standing on the stage or a platform, holding the ledge or on the respawn platform, and not
    /// being hit, teching or lying after a missed tech: a moment where a death can't be blamed on
    /// what came before.
    pub fn safe(&self, post: &Post) -> bool {
        if is_dead(post.state) || is_punished(post.state) || is_down(post.state) || is_teching(post.state) {
            return false;
        }
        states::on_ledge(post.state) || states::respawning(post.state) || post.airborne == Some(false)
    }
}

/// Damage rounded for labels: `38%`.
pub(crate) fn percent(p: f32) -> String {
    format!("{:.0}%", p.max(0.0))
}

/// `n` with the noun, singular or plural: `1 hit`, `3 hits`.
pub(crate) fn count(n: usize, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

/// Damage for `data`, rounded to a tenth.
pub(crate) fn round1(v: f32) -> f64 {
    (f64::from(v) * 10.0).round() / 10.0
}

pub(crate) fn object(v: serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    match v {
        serde_json::Value::Object(m) => m,
        _ => serde_json::Map::new(),
    }
}

pub(crate) struct NewEvent {
    pub kind: &'static str,
    pub start: Frame,
    pub end: Option<Frame>,
    pub actor: Option<u8>,
    pub target: Option<u8>,
    pub label: String,
    pub data: serde_json::Value,
}

impl From<NewEvent> for GameEvent {
    fn from(e: NewEvent) -> Self {
        GameEvent {
            kind: e.kind.to_string(),
            frame_start: e.start,
            frame_end: e.end,
            actor_port: e.actor,
            target_port: e.target,
            label: e.label,
            data: object(e.data),
        }
    }
}
