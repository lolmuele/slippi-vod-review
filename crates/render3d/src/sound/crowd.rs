//! The crowd, which follows who is winning: it gasps at hard hits, cheers a fighter who makes it
//! back, and chants the name of one who turns a match round (the game's `crowdsfx.c`; our own
//! code).

use super::cues::id;
use super::{NONE, SoundId};
use crate::hsd::archive::Archive;
use std::collections::HashMap;

/// Where the common fighter data has the crowd's numbers.
const NUMBERS: u32 = 0x54;

/// The crowd's numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    /// The knockback from which it takes notice: a little, more, much.
    knockback: [f32; 3],
    /// The angles (radians) between which a hit counts more, and how much.
    up: [f32; 2],
    up_counts: f32,
    /// Frames after a hit in which the next one by the same fighter belongs to it.
    combo: f32,
    /// The least damage of one who is chanted for.
    behind: f32,
    /// Frames without a chant before the next.
    rest: i32,
    /// How often it chants, and how often at least.
    chants: i32,
    least: i32,
    /// How near the sides (past the ground's ends) somebody was in danger.
    margin: f32,
    /// How far below the ground's lowest floor somebody can come from: far, further, furthest.
    below: [f32; 3],
    /// How many have to be how far below the ground at once.
    all: i32,
    depth: f32,
}

impl Numbers {
    /// From the common fighter data (`PlCo.dat`).
    pub fn parse(a: &Archive) -> Option<Numbers> {
        let at = a.public("ftLoadCommonData")?.checked_add(NUMBERS)?;
        let at = a.ptr(at).ok()??;
        let f = |o: u32| a.f32(at.checked_add(o)?).ok().filter(|v| v.is_finite());
        let i = |o: u32| a.i32(at.checked_add(o)?).ok();
        Some(Numbers {
            knockback: [f(0)?, f(4)?, f(8)?],
            up: [f(0xC)?, f(0x10)?],
            up_counts: f(0x14)?,
            combo: f(0x18)?,
            behind: i(0x1C)? as f32,
            rest: i(0x20)?,
            least: i(0x24)?,
            chants: i(0x28)?,
            margin: f(0x2C)?,
            below: [f(0x38)?, f(0x34)?, f(0x30)?],
            all: i(0x3C)?,
            depth: f(0x40)?,
        })
    }

    /// How much a hit of `knockback` at `angle` (radians, up) counts.
    pub fn counts(&self, knockback: f32, angle: f32) -> f32 {
        if angle > self.up[0] && angle < self.up[1] {
            knockback * self.up_counts
        } else {
            knockback
        }
    }

    /// How impressive that is, 0 to 3.
    fn level(&self, counts: f32) -> usize {
        self.knockback.iter().filter(|k| counts >= **k).count()
    }
}

/// The ground's ends and its lowest floor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arena {
    pub left: f32,
    pub right: f32,
    pub bottom: f32,
}

/// One of the fighters, on a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fan {
    /// What the crowd chants for it.
    pub chant: SoundId,
    pub percent: f32,
    /// A computer player: nobody chants.
    pub cpu: bool,
    /// How much the hit that has it flying counts (0: none).
    pub flying: f32,
}

/// What the crowd does: two voices, each heard until its next sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    Gasp(SoundId),
    GaspEnds,
    Chant(SoundId),
    ChantEnds,
}

/// The crowd, step by step.
#[derive(Clone, Debug)]
pub struct Crowd {
    is: Numbers,
    arena: Arena,
    /// How many frames each sound lasts (those it doesn't know: none).
    lasts: HashMap<SoundId, i32>,
    now: i32,
    /// Who hit last, how long ago, and how much it counted.
    hit_by: Option<usize>,
    since: i32,
    counted: f32,
    cheered: Option<usize>,
    chant: SoundId,
    /// How often it has chanted, frames since, whether it is to end and with a gasp.
    chanted: i32,
    rested: i32,
    ending: bool,
    gasps: bool,
    below: i32,
    /// Until when its chant is heard.
    until: i32,
    out: Vec<Heard>,
}

impl Crowd {
    pub fn new(is: Numbers, arena: Arena, lasts: HashMap<SoundId, i32>) -> Crowd {
        Crowd {
            is,
            arena,
            lasts,
            now: 0,
            hit_by: None,
            since: 0x10000,
            counted: 0.0,
            cheered: None,
            chant: NONE,
            chanted: is.chants,
            rested: is.rest,
            ending: false,
            gasps: false,
            below: 0,
            until: 0,
            out: Vec::new(),
        }
    }

    /// The numbers it goes by.
    pub fn numbers(&self) -> &Numbers {
        &self.is
    }

    /// Whether `x` is so far to a side that being there is dangerous.
    pub fn in_danger(&self, x: f32) -> bool {
        x < self.arena.left + self.is.margin || x > self.arena.right - self.is.margin
    }

    /// What it did since the last time this was asked.
    pub fn heard(&mut self) -> Vec<Heard> {
        std::mem::take(&mut self.out)
    }

    /// The next frame; `heights`: who is in the game and how high.
    pub fn step(&mut self, heights: &[(usize, f32)]) {
        self.now += 1;
        self.since = self.since.saturating_add(1);
        self.chants();
        let low = self.is.depth + self.arena.bottom;
        let last = self.below;
        let down = heights.iter().filter(|(_, y)| *y < low).count();
        self.below = i32::try_from(down).unwrap_or(i32::MAX);
        if last < self.is.all && self.below >= self.is.all {
            match self.cheered {
                Some(k) if heights.iter().any(|(j, y)| *j == k && *y >= low) => self.cheer(Some(k), 3),
                _ => self.cheer(None, 3),
            }
        }
    }

    fn chants(&mut self) {
        if self.chanted >= self.is.chants {
            self.rested = (self.rested + 1).min(self.is.rest);
            return;
        }
        if self.now < self.until {
            return;
        }
        self.chanted += 1;
        if self.chanted >= self.is.chants {
            self.rested = 0;
            self.chant_ends();
            self.gasp(id::OOH[2]);
        } else if self.ending {
            self.ending = false;
            self.rested = 0;
            self.chanted = self.is.chants;
            self.chant_ends();
            if std::mem::take(&mut self.gasps) {
                self.gasp(id::GASP[2]);
            }
        } else {
            self.chants_now(self.chant);
        }
    }

    fn chants_now(&mut self, id: SoundId) {
        self.until = self.now + self.lasts.get(&id).copied().unwrap_or(0).max(1);
        self.out.push(Heard::Chant(id));
    }

    fn chant_ends(&mut self) {
        self.until = 0;
        self.out.push(Heard::ChantEnds);
    }

    fn gasp(&mut self, id: SoundId) {
        self.out.push(Heard::Gasp(id));
    }

    /// The chant for `k` ends with the next round.
    fn over_for(&mut self, k: usize) {
        let running = self.chanted < self.is.chants && self.chanted >= self.is.least;
        if self.cheered == Some(k) && running {
            self.ending = true;
        }
    }

    /// `victim` was hit by `by`.
    pub fn hit(&mut self, by: Option<usize>, victim: usize, fans: &[Fan]) {
        let Some(counts) = fans.get(victim).map(|f| f.flying) else {
            return;
        };
        let level = self.is.level(counts);
        if level == 0 {
            return;
        }
        let striker = by.and_then(|k| fans.get(k));
        if striker.is_some_and(|s| s.flying >= 3.0) {
            self.wow(by, counts, fans);
        } else if self.hit_by == by && (self.since as f32) < self.is.combo {
            self.wow(by, counts.max(self.counted), fans);
        } else {
            self.gasp(id::GASP[level - 1]);
            if level == 3 || level == 2 && self.cheered == Some(victim) {
                self.over_for(self.cheered.unwrap_or(victim));
            }
        }
        self.since = 0;
        self.hit_by = by;
        self.counted = counts;
    }

    /// A combo, or a hit back: it is taken by `by`, and may start to chant.
    fn wow(&mut self, by: Option<usize>, counts: f32, fans: &[Fan]) {
        let level = self.is.level(counts);
        if level >= 2 && self.starts(by, level, fans) {
            self.out.push(Heard::GaspEnds);
            return;
        }
        if level > 0 {
            self.gasp(id::OOH[level - 1]);
        }
        if let Some(k) = by {
            self.over_for(k);
        }
    }

    fn starts(&mut self, by: Option<usize>, level: usize, fans: &[Fan]) -> bool {
        let Some((k, fan)) = by.and_then(|k| Some((k, fans.get(k)?))) else {
            return false;
        };
        let ready = self.rested >= self.is.rest && self.cheered != Some(k);
        if fan.cpu || fan.percent < self.is.behind || !ready || fan.chant == NONE {
            return false;
        }
        self.chant = fan.chant;
        self.chants_now(id::OOH[level - 1]);
        self.cheered = Some(k);
        self.chanted = 0;
        true
    }

    fn cheer(&mut self, who: Option<usize>, level: usize) {
        let Some(id) = level.checked_sub(1).and_then(|l| id::CHEER.get(l)) else {
            return;
        };
        self.gasp(*id);
        if let Some(k) = who {
            self.over_for(k);
        }
    }

    /// `k` is back on the ground or at the ledge at `x`, after a hit that counted `flying`.
    /// Whether anybody cheered.
    pub fn back(&mut self, k: usize, x: f32, flying: f32) -> bool {
        let level = self.is.level(flying);
        let cheers = level > 0 && self.in_danger(x);
        if cheers {
            self.cheer(Some(k), level);
        }
        cheers
    }

    /// `k`'s last jump back is over at height `y`.
    pub fn falls(&mut self, k: usize, y: f32) {
        let [least, more, most] = self.is.below.map(|b| b + self.arena.bottom);
        if y >= self.arena.bottom || y < least {
            return;
        }
        let level = 1 + usize::from(y > more) + usize::from(y > most);
        self.cheer(Some(k), level);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers() -> Numbers {
        Numbers {
            knockback: [50.0, 100.0, 150.0],
            up: [1.4, 1.7],
            up_counts: 0.5,
            combo: 60.0,
            behind: 80.0,
            rest: 100,
            chants: 5,
            least: 2,
            margin: 10.0,
            below: [-60.0, -40.0, -20.0],
            all: 2,
            depth: -30.0,
        }
    }

    fn crowd() -> Crowd {
        let arena = Arena {
            left: -80.0,
            right: 80.0,
            bottom: 0.0,
        };
        let lasts = HashMap::from([(id::OOH[2], 10), (777, 20)]);
        Crowd::new(numbers(), arena, lasts)
    }

    fn fan(flying: f32) -> Fan {
        Fan {
            chant: 777,
            percent: 90.0,
            cpu: false,
            flying,
        }
    }

    #[test]
    fn hard_hits_and_combos() {
        let mut c = crowd();
        c.hit(Some(0), 1, &[fan(0.0), fan(40.0)]);
        assert!(c.heard().is_empty());
        c.hit(Some(0), 1, &[fan(0.0), fan(60.0)]);
        assert_eq!(c.heard(), [Heard::Gasp(id::GASP[0])]);
        // again soon after
        c.step(&[]);
        c.hit(Some(0), 1, &[fan(0.0), fan(70.0)]);
        assert_eq!(c.heard(), [Heard::Gasp(id::OOH[0])]);
        assert_eq!(numbers().counts(100.0, 1.5), 50.0);
        assert_eq!(numbers().counts(100.0, 0.5), 100.0);
    }

    #[test]
    fn it_chants_for_who_hits_back() {
        let mut c = crowd();
        c.hit(Some(0), 1, &[fan(60.0), fan(160.0)]);
        assert_eq!(c.heard(), [Heard::Chant(id::OOH[2]), Heard::GaspEnds]);
        let mut all = Vec::new();
        for n in 1..200 {
            c.step(&[]);
            all.extend(c.heard().into_iter().map(|h| (n, h)));
        }
        let chants: Vec<i32> = all
            .iter()
            .filter(|(_, h)| *h == Heard::Chant(777))
            .map(|(n, _)| *n)
            .collect();
        assert_eq!(chants, [10, 30, 50, 70]);
        assert_eq!(all.last(), Some(&(90, Heard::Gasp(id::OOH[2]))));
        // the same one isn't chanted for twice in a row, nor a computer
        c.hit(Some(0), 1, &[fan(60.0), fan(160.0)]);
        assert_eq!(c.heard(), [Heard::Gasp(id::OOH[2])]);
        let cpu = Fan {
            cpu: true,
            ..fan(60.0)
        };
        c.hit(Some(1), 0, &[fan(160.0), cpu]);
        assert_eq!(c.heard(), [Heard::Gasp(id::OOH[2])]);
    }

    #[test]
    fn it_cheers_those_who_come_back() {
        let mut c = crowd();
        assert!(!c.back(0, 0.0, 160.0));
        assert!(c.back(0, 75.0, 110.0));
        c.falls(0, 5.0);
        c.falls(0, -100.0);
        c.falls(0, -10.0);
        c.falls(0, -50.0);
        let cheer = |n: usize| Heard::Gasp(id::CHEER[n]);
        assert_eq!(c.heard(), [cheer(1), cheer(2), cheer(0)]);
        c.step(&[(0, -40.0), (1, 10.0)]);
        assert!(c.heard().is_empty());
        c.step(&[(0, -40.0), (1, -50.0)]);
        c.step(&[(0, -40.0), (1, -50.0)]);
        assert_eq!(c.heard(), [cheer(2)]);
    }
}
