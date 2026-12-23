//! Frame data (plan step 9.3): each character's moves as the game has them, read from the user's own
//! disc when the app runs. Nothing of it is in this repository.
//!
//! A [`Move`] is what one action state does: when it hits and with what, when it can be cut short,
//! when landing from it costs landing lag, when the fighter can't be hit. [`shield`] works out from
//! it how safe a move is on a shield.
//!
//! ```no_run
//! use svr_analysis::framedata::FrameData;
//! let mut files = svr_render3d::iso::GameFiles::open_iso(std::path::Path::new("melee.iso"))?;
//! let data = FrameData::load(&mut files)?;
//! let nair = data.get(1).and_then(|fox| fox.state(65)); // Fox's neutral air
//! println!("{:?}", nair.and_then(|m| m.startup())); // the frame it first hits on
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! **Frames** are the action state's own count, the replay's `state_age`. It is 1 on a move's first
//! frame, so these are also the frames players and published tables speak of; except for the second
//! and third jab, the rapid ones, grabs and pummels, which begin at 0 and so come a frame later than their
//! count says ([`Move::starts_at`]; [`Move::startup`] takes it into account). The later parts of a
//! special mostly go on from 0 too. The numbers are those of the move at its normal speed; the count
//! stands still in hitlag.
//!
//! **Checked** against 60 to 450 real games: every hit fell on a frame that has a hitbox here, moves that weren't cut
//! short ended on their last frame, landing lag and jumpsquats took as long as they should.
//!
//! **What a script doesn't say.** Some moves are timed by the game's code, not (only) by the
//! action's script: a smash attack is held as long as its button is ([`Move::charge`]), many specials
//! are several states after each other, each a [`Move`] of its own, and what projectiles do isn't
//! here at all. Moves that go round in a loop say so ([`Move::loops`]).

mod disc;
pub mod shield;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use svr_render3d::motion::COMMON_STATES;
use svr_render3d::script::{Event, Hitbox, Script};

/// Every character's moves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameData {
    characters: BTreeMap<u8, Character>,
}

impl FrameData {
    /// The character with this *internal* id (a replay's post-frame one).
    pub fn get(&self, internal: u8) -> Option<&Character> {
        self.characters.get(&internal)
    }

    pub fn characters(&self) -> impl Iterator<Item = (u8, &Character)> {
        self.characters.iter().map(|(id, c)| (*id, c))
    }

    /// Made up: moves as (character, action state, first and last frame they hit on).
    #[cfg(test)]
    pub(crate) fn made_up(moves: &[(u8, u16, u32, u32)]) -> FrameData {
        let mut data = FrameData::default();
        for &(character, state, first, last) in moves {
            let c = data.characters.entry(character).or_default();
            c.moves.resize(400, None);
            c.moves[usize::from(state)] = Some(Move {
                state,
                starts_at: 1,
                total: 50,
                hits: vec![Hit {
                    first,
                    last,
                    boxes: Vec::new(),
                }],
                ..Move::default()
            });
        }
        data
    }
}

/// One character.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Character {
    /// Frames on the ground between the jump input and the jump.
    pub jumpsquat: u32,
    pub weight: f32,
    /// Landing lag of the five aerials (neutral, forward, back, up, down), without L-cancel.
    pub landing_lag: [u32; 5],
    /// Landing from the air without lag of its own: as long as nothing cuts it short.
    pub landing: u32,
    /// By action state; states without an animation or script have none.
    moves: Vec<Option<Move>>,
}

impl Character {
    /// What action state `state` does.
    pub fn state(&self, state: u16) -> Option<&Move> {
        self.moves.get(usize::from(state))?.as_ref()
    }

    pub fn moves(&self) -> impl Iterator<Item = &Move> {
        self.moves.iter().flatten()
    }

    /// The landing lag of the aerial of action state `state`.
    pub fn landing_lag_of(&self, state: u16, l_cancelled: bool) -> Option<u32> {
        let lag = *self.landing_lag.get(aerial(&self.state(state)?.name)?)?;
        Some(if l_cancelled { lag / 2 } else { lag })
    }

    /// The first of the fighter's own states whose animation's name starts with `name`
    /// (`SpecialHi`, `SpecialAirLw`, …).
    fn own(&self, name: &str) -> Option<&Move> {
        self.moves()
            .find(|m| m.state >= COMMON_STATES && m.name.starts_with(name))
    }
}

/// What one action state does.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Move {
    pub state: u16,
    /// The animation's name on the disc (`AttackAirN`, `SpecialHi`, …).
    pub name: String,
    /// The count on its first frame: 1, or 0 for the moves that begin a frame earlier.
    pub starts_at: u32,
    /// The last frame, when nothing cuts it short.
    pub total: u32,
    /// The first frame any other action can cut it short on (IASA), if that is before its end.
    pub iasa: Option<u32>,
    /// When it hits, in order. Hitboxes that change while one stays on (a sex kick going weak)
    /// make a new entry.
    pub hits: Vec<Hit>,
    /// Aerials: landing instead of one of these frames (first, last) costs landing lag. Landing before
    /// or after them "auto-cancels".
    pub lag_window: Option<(u32, u32)>,
    /// When the fighter can't be hit.
    pub invulnerable: Vec<Span>,
    /// A smash attack is held on this frame while its button is.
    pub charge: Option<u32>,
    /// It starts over from the middle until something ends it: `total` and `hits` are one round's.
    pub loops: bool,
}

/// Some frames, the first and the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub first: u32,
    pub last: u32,
}

/// Hitboxes that are on together.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub first: u32,
    pub last: u32,
    pub boxes: Vec<Hitbox>,
}

impl Hit {
    /// The most damage any of its hitboxes does.
    pub fn damage(&self) -> u16 {
        self.boxes.iter().map(|h| h.damage).max().unwrap_or(0)
    }
}

impl Move {
    /// The move action state `state` makes with this script and an animation of `frames` frames.
    pub fn new(state: u16, name: &str, frames: f32, script: &Script) -> Move {
        // (the animation's last frame is the next action's first)
        let total = (frames.max(1.0) as u32).saturating_sub(1).max(1);
        let mut m = Move {
            state,
            name: name.to_owned(),
            starts_at: u32::from(!FROM_ZERO.contains(&state)),
            total,
            loops: script.repeat.is_some() || script.restarts,
            ..Move::default()
        };
        let mut on: Vec<Hitbox> = Vec::new();
        let mut since = 1;
        let mut lag_from = None;
        let mut safe_from = None;
        let mut events = script.events.iter().map(|(t, e)| (frame(*t), e)).peekable();
        while let Some((now, event)) = events.next() {
            let before = on.clone();
            // everything of one frame happens at once
            let mut next = Some(event);
            while let Some(e) = next {
                match e {
                    Event::Hitbox(h) => {
                        on.retain(|o| o.id != h.id);
                        on.push(*h);
                    }
                    Event::HitboxDamage { id, damage } => {
                        on.iter_mut()
                            .filter(|h| h.id == *id)
                            .for_each(|h| h.damage = *damage);
                    }
                    Event::HitboxSize { id, size } => {
                        on.iter_mut().filter(|h| h.id == *id).for_each(|h| h.size = *size);
                    }
                    Event::HitboxOff { id } => on.retain(|h| h.id != *id),
                    Event::HitboxesOff => on.clear(),
                    Event::Interrupt if now <= total => {
                        m.iasa.get_or_insert(now);
                    }
                    Event::Charge { .. } => {
                        m.charge.get_or_insert(now);
                    }
                    // (the specials' own code uses the value for other things)
                    Event::Var { idx: 0, value } if aerial(name).is_some() => match (value, lag_from) {
                        (0, Some(from)) => {
                            m.lag_window = Some((from, now.saturating_sub(1).max(from)));
                            lag_from = None;
                        }
                        (0, None) => {}
                        (_, from) => lag_from = from.or(Some(now)),
                    },
                    Event::BodyState { state } => match (state, safe_from) {
                        (0, Some(first)) => {
                            m.invulnerable.push(Span { first, last: now - 1 });
                            safe_from = None;
                        }
                        (0, None) => {}
                        (_, from) => safe_from = from.or(Some(now)),
                    },
                    _ => {}
                }
                next = events.next_if(|(t, _)| *t == now).map(|(_, e)| e);
            }
            on.sort_by_key(|h| h.id);
            if on != before {
                m.hit(since, now, before);
                since = now;
            }
        }
        m.hit(since, total + 1, on);
        if let Some(from) = lag_from {
            m.lag_window = Some((from, total.max(from)));
        }
        if let Some(first) = safe_from {
            m.invulnerable.push(Span {
                first,
                last: total.max(first),
            });
        }
        m.invulnerable.retain(|s| s.last >= s.first);
        m
    }

    /// `boxes` were on from frame `first` until just before frame `end`.
    fn hit(&mut self, first: u32, end: u32, boxes: Vec<Hitbox>) {
        if !boxes.is_empty() && end > first {
            self.hits.push(Hit {
                first,
                last: end - 1,
                boxes,
            });
        }
    }

    /// The frame it first hits on, counted from 1.
    pub fn startup(&self) -> Option<u32> {
        self.hits.first().map(|h| self.nth(h.first))
    }

    /// Which frame of the move its count `frame` is, from 1: what players call it.
    pub fn nth(&self, frame: u32) -> u32 {
        (frame + 1).saturating_sub(self.starts_at)
    }

    /// The frames it hits on, as few spans as they make.
    pub fn active(&self) -> Vec<Span> {
        let mut out: Vec<Span> = Vec::new();
        for h in &self.hits {
            match out.last_mut() {
                Some(s) if s.last + 1 == h.first => s.last = h.last,
                _ => out.push(Span {
                    first: h.first,
                    last: h.last,
                }),
            }
        }
        out
    }

    /// The hitboxes that are on at `frame`.
    pub fn hit_at(&self, frame: u32) -> Option<&Hit> {
        self.hits.iter().find(|h| (h.first..=h.last).contains(&frame))
    }

    /// The first frame something else can be done on when the move is left alone.
    pub fn free(&self) -> u32 {
        self.iasa.unwrap_or(self.total + 1)
    }

    /// Whether landing costs an aerial's landing lag when `frame` would have been its next one.
    pub fn lands_with_lag(&self, frame: u32) -> bool {
        self.lag_window.is_some_and(|(a, b)| (a..=b).contains(&frame))
    }
}

/// The frame script time `t` is (what runs as the action starts is on its first).
fn frame(t: f32) -> u32 {
    (t.max(1.0)) as u32
}

/// Which of the five aerials the animation `name` is, for [`Character::landing_lag`]. By name, since
/// Peach's from a float and Mr. Game & Watch's are states of their own.
fn aerial(name: &str) -> Option<usize> {
    ["N", "F", "B", "Hi", "Lw"]
        .iter()
        .position(|a| name.strip_prefix("AttackAir") == Some(a))
}

/// The common states whose count begins at 0, of those that attack: the second and third jab, the
/// rapid jabs after the first, the grabs and the pummel.
const FROM_ZERO: [u16; 7] = [45, 46, 48, 49, 212, 214, 217];
