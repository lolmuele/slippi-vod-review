//! When effects start, from what a replay records (plan step 6.6, effects).
//!
//! Only facts the replay states are used here: action states (their numbers and names as the
//! public Slippi spec and libmelee's `Action` list give them), positions, hitlag and the state
//! flags. Which effect model a moment shows was found by watching the game in Dolphin next to
//! the effect file's models (see plan.md's decision log, 6.6 effects).

use crate::hsd::archive::{Archive, Result};
use crate::script::{Event, Script};
use glam::{Mat4, Vec3};

/// `EfCoData.dat`'s model of the blast-zone explosion: its shape (the column with the green
/// flames) and its first frames match the game's at the first frame of a `DeadDown`,
/// `DeadLeft`, `DeadRight` or `DeadUp` state (watched in Dolphin on the FD fixture's three
/// blast-zone deaths, frames 2055, 3296 and 5260).
pub const DEATH_BLAST_MODEL: usize = 25;

/// The death states (`DeadDown` 0 … `DeadUpFallHitCameraIce` 10).
pub const DEAD_STATES: std::ops::RangeInclusive<u16> = 0..=10;

/// How a fighter left the stage, by its death state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeathKind {
    /// `DeadDown`.
    Bottom,
    /// `DeadLeft`.
    Left,
    /// `DeadRight`.
    Right,
    /// `DeadUp`.
    Top,
    /// `DeadUpStar`, `DeadUpStarIce`: the star KO.
    Star,
    /// `DeadUpFall*`: the screen KO.
    Screen,
}

impl DeathKind {
    /// The kind for a death state; `None` for any other state.
    pub fn of_state(state: u16) -> Option<DeathKind> {
        Some(match state {
            0 => DeathKind::Bottom,
            1 => DeathKind::Left,
            2 => DeathKind::Right,
            3 => DeathKind::Top,
            4 | 5 => DeathKind::Star,
            6..=10 => DeathKind::Screen,
            _ => return None,
        })
    }

    /// A blast-zone death (the explosion at the edge), as opposed to a star or screen KO.
    pub fn blast(self) -> bool {
        matches!(
            self,
            DeathKind::Bottom | DeathKind::Left | DeathKind::Right | DeathKind::Top
        )
    }
}

impl DeathKind {
    /// Where the blast-zone explosion is drawn: at the fighter's position on the death's first
    /// frame, its column (the model's +y) pointing back into the stage. `None` for star and
    /// screen KOs, which have no explosion.
    pub fn blast_place(self, x: f32, y: f32) -> Option<Mat4> {
        use std::f32::consts::{FRAC_PI_2, PI};
        let turn = match self {
            DeathKind::Bottom => 0.0,
            DeathKind::Right => FRAC_PI_2,
            DeathKind::Top => PI,
            DeathKind::Left => -FRAC_PI_2,
            DeathKind::Star | DeathKind::Screen => return None,
        };
        Some(Mat4::from_translation(Vec3::new(x, y, 0.0)) * Mat4::from_rotation_z(turn))
    }
}

/// How a star KO flies into the background (`ftCo_DeadUpStar_Anim`, numbers from `PlCo.dat`'s
/// common fighter data).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarKo {
    /// Frames before it goes.
    pub wait: i32,
    /// Frames it flies.
    pub flight: i32,
    /// How deep it ends up (world z).
    pub depth: f32,
}

/// Where the star KO's numbers are in the common fighter data.
const STAR_KO_AT: u32 = 0x504;
/// The twinkle a star KO ends with (`efAsync_Spawn` 0x42D).
pub const STAR_KO_TWINKLE: u32 = 0x121;

impl StarKo {
    /// Read from `PlCo.dat`'s `ftLoadCommonData` (its first pointer is the common data).
    pub fn parse(a: &Archive) -> Result<Option<StarKo>> {
        let Some(root) = a.public("ftLoadCommonData") else {
            return Ok(None);
        };
        let Some(data) = a.ptr(root)? else {
            return Ok(None);
        };
        let at = data.saturating_add(STAR_KO_AT);
        let s = StarKo {
            wait: a.i32(at)?,
            flight: a.i32(at + 4)?,
            depth: a.f32(at + 12)?,
        };
        let sane = (0..600).contains(&s.wait) && (1..600).contains(&s.flight) && s.depth.is_finite();
        Ok(sane.then_some(s))
    }

    /// How deep the fighter is `age` frames after its death state began, `None` once it is gone.
    pub fn depth_on(&self, age: i32) -> Option<f32> {
        let flown = age - self.wait + 1;
        (flown <= self.flight).then(|| self.depth * flown.max(0) as f32 / self.flight as f32)
    }

    /// The frame (since the death state began) it is gone on, leaving a twinkle.
    pub fn gone(&self) -> i32 {
        self.wait + self.flight
    }
}

/// What one fighter's frames need for the effects: its state and position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FighterFrame {
    pub present: bool,
    pub state: u16,
    pub x: f32,
    pub y: f32,
}

/// A death: the frame its death state starts, how, and where the fighter was then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Death {
    pub frame: i32,
    pub kind: DeathKind,
    pub x: f32,
    pub y: f32,
}

/// The most recent death that started at or before `frame` and no more than `within` frames
/// before it. `at(f)` gives the fighter on frame `f` (`None` before the replay's first frame or
/// past its end).
pub fn last_death(at: impl Fn(i32) -> Option<FighterFrame>, frame: i32, within: i32) -> Option<Death> {
    for f in (frame - within.max(0)..=frame).rev() {
        let Some(now) = at(f) else { continue };
        if !now.present {
            continue;
        }
        let Some(kind) = DeathKind::of_state(now.state) else {
            continue;
        };
        let before = at(f - 1);
        let entered = before.is_none_or(|b| !b.present || b.state != now.state);
        if entered {
            return Some(Death {
                frame: f,
                kind,
                x: now.x,
                y: now.y,
            });
        }
    }
    None
}

/// One fighter frame as the action scripts see it: the action state and its age (the replay's
/// action state frame counter, which is the script's clock).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateFrame {
    pub state: u16,
    pub age: f32,
}

/// The script events that ran on frames `from..=to`, with the frame each ran on. `at(f)` gives
/// the fighter on frame `f` (`None`: not in the game), `script(state)` the state's script. On the
/// frame a state starts, its events up to its age run; after that, those past the last frame's
/// age (none while the age stands still, as in hitlag).
pub fn script_events<'s>(
    at: impl Fn(i32) -> Option<StateFrame>,
    script: impl Fn(u16) -> Option<&'s Script>,
    from: i32,
    to: i32,
) -> Vec<(i32, Event)> {
    let mut out = Vec::new();
    for f in from..=to {
        let Some(now) = at(f) else { continue };
        let Some(sc) = script(now.state) else {
            continue;
        };
        let before = at(f - 1)
            .filter(|b| b.state == now.state && b.age <= now.age)
            .map(|b| b.age);
        for e in sc.between(before, now.age) {
            out.push((f, e));
        }
    }
    out
}

/// The first frame after `from` (up to `to`) on which the fighter is no longer in the action
/// state it was in on `from` (`None`: still in it on `to`).
pub fn state_left(at: impl Fn(i32) -> Option<StateFrame>, from: i32, to: i32) -> Option<i32> {
    let start = at(from)?.state;
    (from + 1..=to).find(|&f| at(f).is_none_or(|s| s.state != start))
}

/// The frames in `from..=to` on which the fighter took damage: its percent (`at(f)`; `None`:
/// not in the game) went up from the frame before. A respawn sets it back to 0, which isn't one.
pub fn damage_frames(at: impl Fn(i32) -> Option<f32>, from: i32, to: i32) -> Vec<i32> {
    (from..=to)
        .filter(|&f| match (at(f - 1), at(f)) {
            (Some(a), Some(b)) => b > a + 0.01,
            _ => false,
        })
        .collect()
}

/// Where a hit's spark shows: between the hit fighter's middle and the nearest other fighter's,
/// at most `reach` from the hit one.
pub fn hit_point(victim: Vec3, attackers: impl IntoIterator<Item = Vec3>, reach: f32) -> Vec3 {
    let nearest = attackers
        .into_iter()
        .filter(|a| a.is_finite())
        .min_by(|a, b| a.distance_squared(victim).total_cmp(&b.distance_squared(victim)));
    match nearest {
        Some(a) => {
            let d = (a - victim) * 0.5;
            victim + d.clamp_length_max(reach)
        }
        None => victim,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_ko_flies_away_and_is_gone() {
        let k = StarKo {
            wait: 1,
            flight: 100,
            depth: -300.0,
        };
        assert_eq!(k.depth_on(0), Some(0.0));
        assert_eq!(k.depth_on(1), Some(-3.0));
        assert_eq!(k.depth_on(100), Some(-300.0));
        assert_eq!(k.depth_on(101), None);
        assert_eq!(k.gone(), 101);
    }

    #[test]
    fn damage_is_a_rise_in_percent() {
        let pc = [0.0, 0.0, 7.0, 7.0, 7.0, 23.0, 0.0, 0.0, 12.0];
        let at = |f: i32| usize::try_from(f).ok().and_then(|i| pc.get(i).copied());
        assert_eq!(damage_frames(at, 0, 20), vec![2, 5, 8]);
        assert_eq!(damage_frames(at, 3, 7), vec![5]);
        assert!(damage_frames(|_| None, 0, 10).is_empty());
    }

    #[test]
    fn the_spark_is_between_the_fighters() {
        let v = Vec3::new(0.0, 5.0, 0.0);
        let p = hit_point(v, [Vec3::new(10.0, 5.0, 0.0), Vec3::new(100.0, 0.0, 0.0)], 8.0);
        assert!((p - Vec3::new(5.0, 5.0, 0.0)).length() < 1e-5);
        let far = hit_point(v, [Vec3::new(-40.0, 5.0, 0.0)], 8.0);
        assert!((far - Vec3::new(-8.0, 5.0, 0.0)).length() < 1e-5);
        assert_eq!(hit_point(v, [], 8.0), v);
        assert_eq!(hit_point(v, [Vec3::NAN], 8.0), v);
    }

    fn f(state: u16, x: f32) -> Option<FighterFrame> {
        Some(FighterFrame {
            present: true,
            state,
            x,
            y: 0.0,
        })
    }

    #[test]
    fn death_states_map_to_kinds() {
        assert_eq!(DeathKind::of_state(0), Some(DeathKind::Bottom));
        assert_eq!(DeathKind::of_state(2), Some(DeathKind::Right));
        assert_eq!(DeathKind::of_state(4), Some(DeathKind::Star));
        assert_eq!(DeathKind::of_state(7), Some(DeathKind::Screen));
        assert_eq!(DeathKind::of_state(11), None);
        assert!(DeathKind::Left.blast());
        assert!(!DeathKind::Star.blast());
    }

    #[test]
    fn blasts_point_back_into_the_stage() {
        let up = |k: DeathKind| {
            let m = k.blast_place(10.0, 20.0).expect("a blast");
            let d = m.transform_vector3(Vec3::Y);
            assert_eq!(m.transform_point3(Vec3::ZERO), Vec3::new(10.0, 20.0, 0.0));
            [d.x.round(), d.y.round()]
        };
        assert_eq!(up(DeathKind::Bottom), [0.0, 1.0]);
        assert_eq!(up(DeathKind::Top), [0.0, -1.0]);
        assert_eq!(up(DeathKind::Right), [-1.0, 0.0]);
        assert_eq!(up(DeathKind::Left), [1.0, 0.0]);
        assert!(DeathKind::Star.blast_place(0.0, 0.0).is_none());
    }

    #[test]
    fn a_death_is_found_from_its_first_frame() {
        // frames 0..10 standing (14 = Wait), dead right from 5
        let at = |i: i32| match i {
            0..=4 => f(14, i as f32),
            5..=9 => f(2, 250.0),
            _ => None,
        };
        assert_eq!(last_death(at, 4, 60), None);
        let d = last_death(at, 7, 60).expect("a death");
        assert_eq!((d.frame, d.kind, d.x), (5, DeathKind::Right, 250.0));
        assert_eq!(last_death(at, 7, 1), None);
        assert_eq!(last_death(at, 5, 0).map(|d| d.frame), Some(5));
    }

    #[test]
    fn script_events_run_once_by_the_state_age() {
        let gfx = |id| Event::SoundGfx { id };
        let sc = Script {
            events: vec![(0.0, gfx(1)), (4.0, gfx(2))],
            repeat: None,
        };
        // state 20 from frame 10 (age 1, 2, ... with a hitlag stop at 12-13), state 14 from 20
        let at = |f: i32| match f {
            10..=11 => Some(StateFrame {
                state: 20,
                age: (f - 9) as f32,
            }),
            12..=13 => Some(StateFrame { state: 20, age: 2.0 }),
            14..=19 => Some(StateFrame {
                state: 20,
                age: (f - 11) as f32,
            }),
            20..=30 => Some(StateFrame {
                state: 14,
                age: (f - 20) as f32,
            }),
            _ => None,
        };
        let s = |st: u16| (st == 20).then_some(&sc);
        let ev = script_events(at, s, 0, 30);
        assert_eq!(ev, vec![(10, gfx(1)), (15, gfx(2))]);
        assert_eq!(state_left(at, 10, 30), Some(20));
        assert_eq!(state_left(at, 20, 30), None);
    }
}
