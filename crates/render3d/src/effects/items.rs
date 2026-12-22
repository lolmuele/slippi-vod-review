//! Effects the items' own code starts (plan step 6.7): a missile's smoke, the glow of Samus's
//! charge, bombs going off, the pieces of Yoshi's egg, a fireball's bounce, the flash of a laser
//! fired, ...
//!
//! From the game's code as the Melee decompilation has it (`it/kinds/`): the code calls
//! `efSync_Spawn` or `efAsync_Spawn` with an effect id when an item enters one of its states,
//! bounces or is made, mostly on a joint of the item. What those ids make is `efsync.c`'s,
//! `efasync.c`'s and `efalt.c`'s. An item that goes away takes the generators on its joints with
//! it, and some states' code ends the item's effects (`efLib_DestroyAll`).

use super::dispatch::Thing;
use crate::particles::Rng;
use glam::{Mat3, Vec3};
use std::f32::consts::TAU;

/// What an item is doing on a frame, as the replay has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    pub state: u8,
    /// Frames it has been in the state (0: the frame it entered it).
    pub age: u32,
    pub vel: [f32; 2],
    pub owner: Option<u8>,
    /// What its owner is doing: the action, and for how many frames.
    pub owner_in: Option<(u16, u32)>,
}

/// When an item's effect starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// The item is made.
    Made,
    /// It is gone (it shows where it last was).
    Gone,
    /// It enters one of these states.
    Enter(&'static [u8]),
    /// It leaves this state for another.
    Left(u8),
    /// It enters this state; leaving it ends the effect.
    While(u8),
    /// Every so many frames of a state, from its first.
    Every { state: u8, frames: u32 },
    /// It bounces off the ground or a wall.
    Bounce,
    /// It is set going from rest.
    Launched,
    /// It has been in its state for so many frames (its script sets the value its code waits
    /// for).
    Age(u32),
    /// Someone caught it as it flew or lay there, in the middle of another action: into one of
    /// these states. (Picking it up is an action whose script has the effect.)
    Caught(&'static [u8]),
    /// Its owner has been in this action for one of these numbers of frames.
    Owner(u16, &'static [u32]),
}

/// Picking an item up from the ground (`LightGet`, `HeavyGet`).
const PICKING_UP: std::ops::RangeInclusive<u16> = 92..=93;

/// The "joint" of a chain's far end ([`ItemEffect::joint`]).
pub const END: usize = usize::MAX;

/// Whether an effect that starts `when` starts on a frame: the item was `before` a frame ago and
/// is `now` (`None`: it isn't there).
pub fn starts(when: When, before: Option<&Now>, now: Option<&Now>) -> bool {
    let Some(n) = now else {
        return when == When::Gone && before.is_some();
    };
    let entered = before.is_none_or(|b| b.state != n.state || n.age < b.age);
    match when {
        When::Made => before.is_none(),
        When::Gone => false,
        When::Enter(states) => entered && states.contains(&n.state),
        When::Caught(states) => {
            let picked_up = n.owner_in.is_some_and(|(a, _)| PICKING_UP.contains(&a));
            entered
                && before.is_some_and(|b| !states.contains(&b.state))
                && states.contains(&n.state)
                && !picked_up
        }
        When::Left(state) => entered && before.is_some_and(|b| b.state == state),
        When::While(state) => entered && state == n.state,
        When::Every { state, frames } => state == n.state && n.age.is_multiple_of(frames.max(1)),
        When::Bounce => before.is_some_and(|b| {
            // (a reflected one changes hands, and turns without touching anything)
            b.owner == n.owner && ((b.vel[1] < 0.0 && n.vel[1] > 0.0) || b.vel[0] * n.vel[0] < 0.0)
        }),
        When::Launched => before.is_some_and(|b| b.vel == [0.0; 2] && n.vel != [0.0; 2]),
        When::Owner(action, ages) => n.owner_in.is_some_and(|(a, age)| {
            a == action && ages.contains(&age) && before.is_none_or(|b| b.owner_in != n.owner_in)
        }),
        When::Age(t) => n.age == t && (t == 0 || before.is_some_and(|b| b.age < t)),
    }
}

/// How an effect sits on its item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// On the joint (`hsd_8039EFAC` with a joint, `efLib_Create_AttachChild`).
    Joint,
    /// In a space of its own that follows the joint (`efLib_CreateGenerator_Attach_AddAppSRT`).
    Space,
    /// As [`Hold::Space`], turned a quarter about the vertical the way the item faces.
    SpaceFacing,
    /// As [`Hold::Space`], sized as the joint.
    SpaceSized,
    /// Where it started (`efLib_CreateGenerator`).
    Fixed,
    /// Where it started, turned a quarter about the vertical the way the item faces.
    FixedFacing,
    /// As [`Hold::FixedFacing`], the other way.
    FixedAway,
    /// Where the item was before it moved on the frame it was made, as far on as its owner moved
    /// then, turned to point the way it flies.
    FixedAlong,
}

/// What starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Thing(Thing),
    /// One of the four flames of Bowser's breath from this generator's id on ([`flame`]).
    Flame(u32),
    /// The pieces of an egg's shell ([`shell`]).
    Shell,
}

/// An effect of the items `kinds`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemEffect {
    pub kinds: &'static [u16],
    pub when: When,
    pub what: What,
    pub hold: Hold,
    /// The item's joint it is on, in the model's order (a joint's first child comes right after
    /// it: 1 is the root's, 2 that one's).
    pub joint: usize,
    /// How far from there it is (world).
    pub offset: [f32; 3],
    /// Of several items made at once, only the first starts it.
    pub first: bool,
    /// How far from there it is at most, to each side, by chance.
    pub spread: f32,
}

const fn it(kinds: &'static [u16], when: When, what: What, hold: Hold) -> ItemEffect {
    ItemEffect {
        kinds,
        when,
        what,
        hold,
        joint: 0,
        offset: [0.0; 3],
        first: false,
        spread: 0.0,
    }
}

impl ItemEffect {
    const fn first(mut self) -> ItemEffect {
        self.first = true;
        self
    }
    const fn spread(mut self, spread: f32) -> ItemEffect {
        self.spread = spread;
        self
    }
    const fn joint(mut self, joint: usize) -> ItemEffect {
        self.joint = joint;
        self
    }
    const fn off(mut self, offset: [f32; 3]) -> ItemEffect {
        self.offset = offset;
        self
    }
}

const fn g(id: u32) -> What {
    What::Thing(Thing::Generator(id))
}
const fn m(id: u32) -> What {
    What::Thing(Thing::Model {
        file: (id / 1000) as usize,
        index: (id % 1000) as usize,
    })
}

/// The items' effects, by the replay's item ids (Kirby's copies have their own ids and files).
pub const ITEMS: &[ItemEffect] = &[
    // Mario's and Luigi's fireballs bouncing
    it(&[0x30], When::Bounce, g(0x3EB), Hold::Fixed),
    it(&[0x82], When::Bounce, g(0x7D02), Hold::Fixed),
    it(&[0x69], When::Bounce, g(0x4652), Hold::Fixed),
    it(&[0x84], When::Bounce, g(0x908A), Hold::Fixed),
    // the capes' swing: the script sets the values their code waits for at these frames
    it(&[0x53, 0x54], When::Age(8), g(0x3F1), Hold::Joint).joint(6),
    it(&[0x53, 0x54], When::Age(12), g(0x3F0), Hold::Joint).joint(16),
    // Samus's charge: the glow while it is held, sparks every third frame of a full one's flight
    it(&[0x5E], When::While(0), g(0x7D4), Hold::Joint).joint(2),
    it(
        &[0x5E],
        When::Every { state: 8, frames: 3 },
        g(0x7D2),
        Hold::Joint,
    ),
    it(
        &[0x5E],
        When::Every { state: 8, frames: 3 },
        g(0x7D3),
        Hold::Joint,
    ),
    it(&[0x97], When::While(0), g(0x84D4), Hold::Joint).joint(2),
    it(
        &[0x97],
        When::Every { state: 8, frames: 3 },
        g(0x84D2),
        Hold::Joint,
    ),
    it(
        &[0x97],
        When::Every { state: 8, frames: 3 },
        g(0x84D3),
        Hold::Joint,
    ),
    // the flash as the charge leaves her cannon
    it(&[0x5E], When::Left(0), m(0x7D1), Hold::FixedFacing),
    it(&[0x97], When::Left(0), m(0x84D0), Hold::FixedFacing),
    // her missiles' launch, smoke (homing, super) and how they go off (against something, by themselves)
    it(&[0x5F], When::Made, g(0x7D7), Hold::Fixed),
    it(&[0x5F], When::While(0), g(0x7DE), Hold::Joint).joint(2),
    it(&[0x5F], When::While(1), g(0x7DB), Hold::Joint).joint(2),
    it(&[0x5F], When::Enter(&[2]), g(0x19), Hold::Fixed),
    it(&[0x5F], When::Enter(&[3]), g(0x43), Hold::Fixed),
    // her bombs, Link's and Young Link's
    it(&[0x5D], When::Enter(&[3]), g(0x19), Hold::Fixed),
    it(&[0x3A, 0x3B], When::Enter(&[5]), g(0x43), Hold::Fixed),
    // a bomb or a turnip caught in the air
    it(&[0x3A, 0x3B], When::Caught(&[0]), g(0x5B), Hold::Joint),
    it(&[0x63], When::Caught(&[0, 4]), g(0x5B), Hold::Joint),
    // Young Link's fire arrow in the ground
    it(&[0x41], When::Enter(&[4]), g(0x92), Hold::Space).off([0.0, 0.0, 5.0]),
    // Yoshi's egg breaking, the egg he lays breaking, his down B's stars
    it(&[0x56], When::Enter(&[2]), g(0x2328), Hold::Fixed),
    it(&[0x56], When::Enter(&[2]), What::Shell, Hold::Fixed),
    it(&[0x57, 0x9D], When::Gone, What::Shell, Hold::Fixed),
    it(&[0x58], When::Gone, g(0x4B), Hold::Fixed),
    // Sheik's needles leaving her hand
    it(&[0x4F, 0x98], When::Made, g(0x6A), Hold::Fixed),
    // Thunder Jolt until it touches the ground
    it(&[0x59, 0x5B], When::While(0), g(0x1B58), Hold::Joint),
    it(&[0x93, 0x95], When::While(0), g(0x8CA0), Hold::Joint),
    // Thunder reaching the ground (`itPikachuthunder` attribute +8 below the bolt)
    it(&[0x51, 0x52], When::Enter(&[2]), g(0x19), Hold::Fixed)
        .off([0.0, -38.0, 0.0])
        .first(),
    // the Ice Climbers' ice: made, then struck
    it(&[0x6A], When::Made, g(0x36B0), Hold::Joint).joint(1),
    it(&[0x6A], When::Launched, g(0x36B1), Hold::Joint).joint(1),
    it(&[0x6A], When::Launched, g(0x36B6), Hold::SpaceFacing).joint(1),
    it(&[0x85], When::Made, g(0xB3B0), Hold::Joint).joint(1),
    it(&[0x85], When::Launched, g(0xB3B1), Hold::Joint).joint(1),
    it(&[0x85], When::Launched, g(0xB3B6), Hold::SpaceFacing).joint(1),
    // Zelda's Din's Fire: flying, about to go off, going off
    it(&[0x6C], When::While(0), g(0x6E), Hold::Space),
    it(&[0x6C], When::While(1), g(0x1C8), Hold::Space),
    it(&[0x6D], When::Made, g(0x166), Hold::SpaceSized),
    // Peach Bomber's blast, Toad's spores
    it(&[0x62], When::Made, g(0x22A), Hold::Fixed),
    it(&[0x6F, 0x87], When::Made, g(0x172), Hold::Space),
    it(&[0x6F, 0x87], When::Made, g(0x173), Hold::Space),
    // Bowser's flames (each one of four at random)
    it(&[0x64], When::Made, What::Flame(0x2EE5), Hold::SpaceSized),
    it(&[0x9A], When::Made, What::Flame(0xA028), Hold::SpaceSized),
    // a Shadow Ball that hit a wall or the ground (0x40E)
    it(
        &[0x70, 0x90],
        When::Enter(&[10, 11, 12, 13, 14, 15, 16, 17]),
        g(0x43),
        Hold::Fixed,
    )
    .joint(2),
    // stars along the Grapple Beam as it is out (standing, dashing)
    it(
        &[0x60],
        When::Owner(212, &[20, 23, 26, 29, 32, 35]),
        g(0xB),
        Hold::Fixed,
    )
    .joint(END)
    .spread(2.0),
    it(&[0x60], When::Owner(214, &[20, 23, 26, 29]), g(0xB), Hold::Fixed)
        .joint(END)
        .spread(2.0),
    // it, or a hookshot, catching a wall
    it(&[0x3E, 0x3F, 0x60], When::Enter(&[6]), g(0x5D), Hold::Fixed).joint(END),
    it(&[0x3E, 0x3F, 0x60], When::Enter(&[6]), g(0x14B), Hold::FixedAway).joint(END),
    // the blasters' flash where a laser leaves them
    it(&[0x36, 0x37], When::Made, m(0xBBD), Hold::FixedAlong),
    it(&[0x88, 0x89], When::Made, m(0x80E8), Hold::FixedAlong),
];

/// Whether any item of type `kind` has an effect here.
pub fn has(kind: u16) -> bool {
    ITEMS.iter().any(|e| e.kinds.contains(&kind))
}

/// The effect files the items `kinds` need, as places in the game's list.
pub fn files_for(kinds: impl IntoIterator<Item = u16>) -> Vec<usize> {
    let mut out = Vec::new();
    for kind in kinds {
        for e in ITEMS.iter().filter(|e| e.kinds.contains(&kind)) {
            let file = match e.what {
                What::Thing(Thing::Model { file, .. }) => file,
                What::Thing(Thing::Generator(id)) | What::Flame(id) => (id / 1000) as usize,
                What::Shell => 0,
            };
            if !out.contains(&file) {
                out.push(file);
            }
        }
    }
    out
}

/// A piece of an egg's shell (`efSync_Spawn` 0x4CF).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// Its model (of `EfCoData.dat`).
    pub model: usize,
    pub turn: Mat3,
    vel: Vec3,
}

/// How long the pieces show (the effects' lifetime).
pub const SHELL_LIFE: i32 = 0x32;
const PIECES: usize = 12;

/// The pieces an egg breaks into: each flies its own way.
pub fn shell(seed: u64) -> Vec<Piece> {
    let mut rng = Rng::new(seed);
    (0..PIECES)
        .map(|_| {
            let model = if rng.unit() < 0.5 { 0x1E } else { 0x1F };
            let (y, x) = (TAU * rng.unit(), TAU * rng.unit());
            Piece {
                model,
                turn: Mat3::from_rotation_y(y) * Mat3::from_rotation_x(x),
                vel: 2.0 * Vec3::new(x.cos() * y.sin(), x.sin(), x.cos() * y.cos()),
            }
        })
        .collect()
}

/// Which of the four flames the item numbered `spawn` of Bowser's breath is. He picks each by
/// the one before it: after the first or the last kind, any of the four; after one of the middle
/// two, the first or the last (`ftKp_SpecialN_80134ACC`). Which it was isn't recorded: the picks
/// are ours, the same each time.
pub fn flame(spawn: u32) -> u32 {
    /// Enough flames back for the first one's pick not to matter.
    const BACK: u32 = 32;
    // (from a round number on, so that a flame is the same seen from the next one)
    let first = (spawn / BACK).saturating_sub(1) * BACK;
    (first..=spawn).fold(0, |before, n| {
        let dice = (Rng::new(u64::from(n) ^ 0x464c_414d).unit() * 4.0) as u32;
        match (before, dice) {
            (1 | 2, 0 | 1) => 0,
            (1 | 2, _) => 3,
            (_, d) => d.min(3),
        }
    })
}

impl Piece {
    /// How far it has flown on the frame `t` frames after it started: it falls faster by a tenth
    /// a frame, and moves on the frame it starts too (`efLib_Cb_SetOffset_FromParams`).
    pub fn flown(&self, t: i32) -> Vec3 {
        let n = (t + 1).max(0) as f32;
        self.vel * n - Vec3::Y * (0.1 * n * (n + 1.0) / 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(state: u8, age: u32, vel: [f32; 2]) -> Now {
        Now {
            state,
            age,
            vel,
            owner: Some(0),
            owner_in: None,
        }
    }

    #[test]
    fn effects_start_when_the_items_code_starts_them() {
        let (still, fly) = (now(0, 5, [0.0; 2]), now(1, 0, [2.0, 0.0]));
        assert!(starts(When::Made, None, Some(&still)));
        assert!(!starts(When::Made, Some(&still), Some(&still)));
        assert!(starts(When::Gone, Some(&still), None));
        assert!(!starts(When::Gone, None, None));
        assert!(starts(When::Enter(&[1, 2]), Some(&still), Some(&fly)));
        assert!(starts(When::While(1), None, Some(&fly)));
        assert!(starts(When::Launched, Some(&still), Some(&fly)));
        assert!(!starts(When::Launched, None, Some(&fly)));
        let every = When::Every { state: 1, frames: 3 };
        let on = |age| starts(every, Some(&fly), Some(&now(1, age, [2.0, 0.0])));
        assert_eq!([0, 1, 2, 3].map(on), [true, false, false, true]);
        assert!(starts(
            When::Age(8),
            Some(&now(0, 7, [0.0; 2])),
            Some(&now(0, 8, [0.0; 2]))
        ));
        let grab = |age| Now {
            owner_in: Some((212, age)),
            ..still
        };
        let when = When::Owner(212, &[20, 23]);
        assert!(starts(when, Some(&grab(19)), Some(&grab(20))));
        // (standing still in hitlag is not once more)
        assert!(!starts(when, Some(&grab(20)), Some(&grab(20))));
        assert!(!starts(when, Some(&grab(20)), Some(&grab(21))));
        let held = |state, action| Now {
            owner_in: Some((action, 3)),
            ..now(state, 0, [0.0; 2])
        };
        let caught = |from, to| starts(When::Caught(&[0, 4]), Some(&fly), Some(&held(from, to)));
        // (picked up from the ground its script has the effect)
        assert!(caught(4, 29) && !caught(4, 92) && !caught(2, 29));
        assert!(!starts(When::Caught(&[0]), None, Some(&held(0, 29))));
    }

    #[test]
    fn a_fireball_bounces_when_it_turns_but_not_when_reflected() {
        let down = now(0, 5, [1.0, -2.0]);
        let up = now(0, 6, [1.0, 1.5]);
        assert!(starts(When::Bounce, Some(&down), Some(&up)));
        assert!(!starts(When::Bounce, Some(&up), Some(&down)));
        let back = now(0, 6, [-1.0, -2.0]);
        assert!(starts(When::Bounce, Some(&down), Some(&back)));
        let reflected = Now {
            owner: Some(1),
            ..back
        };
        assert!(!starts(When::Bounce, Some(&down), Some(&reflected)));
    }

    #[test]
    fn shell_pieces_fly_apart_and_fall() {
        let p = shell(7);
        assert_eq!(p.len(), 12);
        assert!(p.iter().all(|p| (p.vel.length() - 2.0).abs() < 1e-4));
        assert!(p.iter().any(|q| q.vel != p[0].vel));
        assert_eq!(p[0].flown(0), p[0].vel - Vec3::Y * 0.1);
        assert!((p[0].flown(1) - (p[0].vel * 2.0 - Vec3::Y * 0.3)).length() < 1e-5);
        assert_eq!(p, shell(7));
    }

    #[test]
    fn flames_middle_kinds_are_never_followed_by_each_other() {
        let all: Vec<u32> = (0..4000).map(flame).collect();
        let middle = |k: &u32| (1..=2).contains(k);
        // (a round number's walk starts afresh)
        let broken = all.windows(2).filter(|w| w.iter().all(middle)).count();
        assert!(broken < 8, "{broken}");
        for (kind, share) in [(0, 1.0 / 3.0), (1, 1.0 / 6.0), (2, 1.0 / 6.0), (3, 1.0 / 3.0)] {
            let had = all.iter().filter(|k| **k == kind).count() as f32 / all.len() as f32;
            assert!((had - share).abs() < 0.03, "{kind}: {had}");
        }
    }

    #[test]
    fn every_items_file_is_known() {
        for e in ITEMS {
            for f in files_for(e.kinds.iter().copied()) {
                assert!(super::super::dispatch::file_name(f).is_some(), "{f} for {e:x?}");
            }
        }
    }
}
