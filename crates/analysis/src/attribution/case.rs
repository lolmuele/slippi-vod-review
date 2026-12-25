//! One punish being looked at, and the verdict on it.

use super::{Attribution, Confidence, Evidence, Inputs, UNCLEAR};
use crate::events::{Ctx, states};
use crate::framedata::{Character, Move};
use crate::neutral::{Opening, index, state_start};
use crate::stats::state::is_punished;
use crate::stats::{Conversion, OpeningType, Post};
use svr_core::{Frame, melee};

/// Frames a move without a hitbox of its own (a projectile, the first part of a special) counts as not out yet.
const NO_HITBOX: u32 = 10;

/// A verdict without the event it is about. Frames are frame indexes into the game.
pub struct Verdict {
    class: &'static str,
    subcategory: &'static str,
    pub at: Option<usize>,
    evidence: Vec<(usize, String)>,
    confidence: Confidence,
    text: String,
}

impl Verdict {
    /// `subcategory` empty: none.
    pub fn new(
        class: &'static str,
        subcategory: &'static str,
        confidence: Confidence,
        text: String,
    ) -> Verdict {
        Verdict {
            class,
            subcategory,
            at: None,
            evidence: Vec::new(),
            confidence,
            text,
        }
    }

    pub fn unclear(text: String) -> Verdict {
        Verdict::new(UNCLEAR, "", Confidence::Low, text)
    }

    /// The mistake started at `i`.
    pub fn at(mut self, i: usize) -> Verdict {
        self.at = Some(i);
        self
    }

    /// There is something to see at `i`.
    pub fn see(&mut self, i: Option<usize>, note: &str) {
        self.evidence.extend(i.map(|i| (i, note.to_string())));
    }

    pub fn seen(mut self, i: usize, note: impl Into<String>) -> Verdict {
        self.evidence.push((i, note.into()));
        self
    }

    /// As the attribution of what happened to `port` on `frame`.
    pub fn about(self, cx: &Ctx, frame: Frame, port: u8) -> Attribution {
        let mut evidence: Vec<Evidence> = self
            .evidence
            .into_iter()
            .map(|(i, note)| Evidence {
                frame: cx.frame(i),
                note,
            })
            .collect();
        evidence.sort_by_key(|e| e.frame);
        Attribution {
            event: None,
            frame,
            port,
            by: None,
            damage: 0.0,
            stock: false,
            class: self.class.to_string(),
            subcategory: (!self.subcategory.is_empty()).then(|| self.subcategory.to_string()),
            mistake_frame: self.at.map(|i| cx.frame(i)),
            evidence,
            confidence: self.confidence,
            text: self.text,
        }
    }
}

/// A conversion by `a` on `d` whose first hit or grab is at frame index `h` (never 0).
pub struct Case<'a> {
    pub cx: &'a Ctx<'a>,
    pub x: &'a Inputs<'a>,
    pub a: u8,
    pub d: u8,
    pub h: usize,
    /// When the attacker's move that hit started.
    pub s: usize,
    /// The first frame index looked at.
    pub from: usize,
    pub opening: OpeningType,
}

/// What became of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Nothing,
    /// It hit a shield, last on this frame index.
    Shield(usize),
    /// It hit the opponent.
    Body,
}

impl<'a> Case<'a> {
    pub fn new(cx: &'a Ctx<'a>, x: &'a Inputs<'a>, c: &Conversion) -> Option<Case<'a>> {
        let (a, d) = (c.combo.last_hit_by, c.combo.player_index);
        let h = index(cx, c.combo.start_frame)?;
        let before = h.checked_sub(1)?;
        cx.post(h, a)?;
        cx.post(h, d)?;
        let window = usize::try_from(cx.t.attribution_frames).unwrap_or(0).max(1);
        // (a grab that connects is another state than the reach for it)
        let same = cx.post(h, a).map(|p| p.state) == cx.post(before, a).map(|p| p.state);
        let hitting = cx.post(h, a).is_some_and(|p| commitment(p).is_some());
        let s = if same || !hitting || grabbing(cx, a, h) {
            state_start(cx, a, before)
        } else {
            h
        };
        Some(Case {
            cx,
            x,
            a,
            d,
            h,
            s,
            from: h.saturating_sub(window),
            opening: c.opening_type,
        })
    }

    pub fn post(&self, i: usize, p: u8) -> Option<&'a Post> {
        self.cx.post(i, p)
    }

    /// The punished player's state at `i`.
    pub fn state(&self, i: usize) -> Option<u16> {
        Some(self.post(i, self.d)?.state)
    }

    /// Whether the punished player is in one of these states on every frame from `i` up to the hit.
    pub fn stuck(&self, i: usize, states: impl Fn(u16) -> bool) -> bool {
        i < self.h && (i..self.h).all(|k| self.state(k).is_some_and(&states))
    }

    /// [`Self::stuck`], or it was until the opponent's move started: they went for it.
    pub fn stuck_or_caught(&self, i: usize, states: impl Fn(u16) -> bool) -> bool {
        self.stuck(i, &states) || (i < self.s && (i..self.s).all(|k| self.state(k).is_some_and(&states)))
    }

    /// How the opponent won neutral, as 9.5 has it.
    pub fn opening_class(&self) -> Option<&'a str> {
        let frame = self.cx.frame(self.h);
        let opening = |o: &&Opening| o.frame == frame && o.defender == self.d;
        Some(self.x.openings.iter().find(opening)?.class.as_str())
    }

    /// From which frame index the punished player's move that started at `start` could hit; `None` without
    /// frame data.
    pub fn out_at(&self, start: usize) -> Option<usize> {
        let (m, age) = self.move_at(self.d, start)?;
        let wait = m.hits.first().map_or(NO_HITBOX, |h| h.first.saturating_sub(age));
        Some(start + wait as usize)
    }

    pub fn name(&self) -> &str {
        self.cx.name(self.d)
    }

    pub fn opponent(&self) -> &str {
        self.cx.name(self.a)
    }

    /// `p`'s frame data, if there is any.
    pub fn character(&self, p: u8, i: usize) -> Option<&'a Character> {
        self.x.frame_data?.get(self.post(i, p)?.character)
    }

    /// `p`'s move at `i` as the disc has it, and the frame of it they are on.
    pub fn move_at(&self, p: u8, i: usize) -> Option<(&'a Move, u32)> {
        let q = self.post(i, p)?;
        let age = q.state_age.filter(|a| (0.0..10_000.0).contains(a))?;
        Some((self.character(p, i)?.state(q.state)?, age as u32))
    }

    /// Whether the punished player was already being hit or held.
    pub fn already_punished(&self) -> bool {
        self.state(self.h - 1).is_some_and(is_punished)
    }

    /// Whether they were grabbed.
    pub fn grabbed(&self) -> bool {
        self.state(self.h).is_some_and(crate::stats::state::is_grabbed)
    }

    /// When the commitment they are in at `i` started: an aerial's landing lag belongs to the aerial, the parts
    /// of a special and the fall after it to the special, an air dodge's landing to the air dodge.
    pub fn commitment_start(&self, i: usize) -> usize {
        let mut start = state_start(self.cx, self.d, i);
        while let Some(before) = start.checked_sub(1)
            && let (Some(q), Some(p)) = (self.post(start, self.d), self.post(before, self.d))
            && belongs(q, p)
        {
            start = state_start(self.cx, self.d, before);
        }
        start
    }

    /// What the punished player's move, from frame index `start` until just before the hit, touched.
    pub fn touched(&self, start: usize) -> Touch {
        let mut out = Touch::Nothing;
        for i in start.max(1)..self.h {
            let (Some(d), Some(a), Some(b)) = (
                self.post(i, self.d),
                self.post(i, self.a),
                self.post(i - 1, self.a),
            ) else {
                continue;
            };
            // (a hit stops the one who hits too; projectiles don't, and older replays don't say)
            if d.hitlag.is_some_and(|l| l <= 0.0) {
                continue;
            }
            if a.state == states::SHIELDSTUN && (a.shield < b.shield || b.state != states::SHIELDSTUN) {
                out = Touch::Shield(i);
            } else if a.percent > b.percent || (is_punished(a.state) && !is_punished(b.state)) {
                return Touch::Body;
            }
        }
        out
    }
}

fn grabbing(cx: &Ctx, p: u8, i: usize) -> bool {
    // the pull, the hold, the pummel and the throws come from a grab
    cx.post(i, p).is_some_and(|q| (0xd5..=0xde).contains(&q.state))
}

/// Something a player can't simply stop doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Commitment {
    Attack,
    Aerial,
    Grab,
    Special,
    /// A roll, a spot dodge, an air dodge.
    Dodge,
    /// The fall or the landing after a special or an air dodge.
    After,
}

pub fn commitment(q: &Post) -> Option<Commitment> {
    use Commitment::*;
    if states::multi_jump(q.character, q.state) || states::floating(q.character, q.state) {
        return None;
    }
    Some(match q.state {
        0x2c..=0x40 => Attack,
        0x41..=0x4a => Aerial,
        0x2b | states::SPECIAL_FALL_FIRST..=states::SPECIAL_FALL_LAST => After,
        0xd4 | 0xd6 => Grab,
        0xe9..=0xeb | states::AIR_DODGE => Dodge,
        s if s >= states::FIRST_CHARACTER_STATE => Special,
        _ => return None,
    })
}

/// Whether the state of `q` is a later part of what the player was doing in `before`.
fn belongs(q: &Post, before: &Post) -> bool {
    use Commitment::*;
    match (commitment(before), commitment(q)) {
        (Some(Aerial), Some(Aerial)) => q.state == before.state + 5,
        (Some(Special), Some(Special | After)) | (Some(After), Some(After)) => true,
        (Some(Dodge), Some(After)) => before.state == states::AIR_DODGE,
        _ => false,
    }
}

/// What `q` is in the middle of, in words.
pub fn doing(q: &Post) -> &'static str {
    match q.state {
        0x2c..=0x31 => "jab",
        0x32 => "dash attack",
        0x33..=0x37 => "forward tilt",
        0x38 => "up tilt",
        0x39 => "down tilt",
        0x3a..=0x3e => "forward smash",
        0x3f => "up smash",
        0x40 => "down smash",
        0x41 | 0x46 => "nair",
        0x42 | 0x47 => "fair",
        0x43 | 0x48 => "bair",
        0x44 | 0x49 => "uair",
        0x45 | 0x4a => "dair",
        0xd4 => "grab",
        0xd6 => "dash grab",
        0xe9 | 0xea => "roll",
        0xeb => "spot dodge",
        states::AIR_DODGE => "air dodge",
        s if s >= states::FIRST_CHARACTER_STATE => "special move",
        s => melee::action_state_name(s).unwrap_or("move"),
    }
}
