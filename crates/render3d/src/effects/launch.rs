//! The smoke a fighter leaves while it flies from a hit (plan step 6.7).
//!
//! From the game's code as the Melee decompilation has it (`ftCo_DamageFly_Anim`,
//! `ftCo_Damage_SetMv8FromKbThreshold`): on entering a flying-hit action the game works out a
//! countdown from the knockback speed (no smoke below the slowest threshold; the faster, the more
//! often), set to one frame for the first puff. Every frame the fighter's animation runs (not in
//! hitlag) it counts down; at zero it starts the common particle generator [`SMOKE`] at the
//! fighter's root, turned so its up points along the knockback, and counts down again from the
//! speed then. The thresholds and countdowns are read from the disc's `PlCo.dat`.

use crate::LoadError;
use crate::hsd::archive::{Archive, Result};
use crate::iso::GameFiles;
use glam::Vec2;

/// A Slippi frame index.
type Frame = i32;

/// The smoke's particle generator (`EfCoData.dat`'s bank; the game's effect 1032).
pub const SMOKE: u32 = 0x3E;

/// The common fighter data's file.
const COMMON_FILE: &str = "PlCo.dat";
/// Where the speed thresholds start in the common fighter data (`ftCommonData` +0x568): five
/// speeds, then four countdowns.
const THRESHOLDS_AT: u32 = 0x568;

/// The longest a flying run is followed back to where it started (frames).
const MAX_RUN: i32 = 600;

/// How often the smoke comes at each knockback speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmokeTimes {
    /// Speeds: below the first, no smoke; below the second and third, the first countdown; and
    /// so on, up to the last countdown at the fastest.
    pub speeds: [f32; 5],
    pub countdowns: [i32; 4],
}

impl SmokeTimes {
    /// Read from `PlCo.dat`'s `ftLoadCommonData` (its first pointer is the common data).
    pub fn parse(a: &Archive) -> Result<Option<SmokeTimes>> {
        let Some(root) = a.public("ftLoadCommonData") else {
            return Ok(None);
        };
        let Some(data) = a.ptr(root)? else {
            return Ok(None);
        };
        let at = data.saturating_add(THRESHOLDS_AT);
        let mut speeds = [0.0; 5];
        for (i, s) in speeds.iter_mut().enumerate() {
            *s = a.f32(at + 4 * i as u32)?;
        }
        let mut countdowns = [0; 4];
        for (i, c) in countdowns.iter_mut().enumerate() {
            *c = a.i32(at + 0x14 + 4 * i as u32)?.clamp(0, 600);
        }
        Ok(speeds
            .iter()
            .all(|s| s.is_finite())
            .then_some(SmokeTimes { speeds, countdowns }))
    }

    /// Read `PlCo.dat` from the disc.
    pub fn load(files: &mut GameFiles) -> std::result::Result<Option<SmokeTimes>, LoadError> {
        let bytes = files
            .read(COMMON_FILE)
            .map_err(|e| LoadError::read(COMMON_FILE, e))?;
        let damaged = |source| LoadError::Damaged {
            file: COMMON_FILE.to_owned(),
            source,
        };
        let a = Archive::parse(&bytes).map_err(damaged)?;
        SmokeTimes::parse(&a).map_err(damaged)
    }

    /// The countdown at knockback speed `speed` (0: no smoke).
    pub fn countdown(&self, speed: f32) -> i32 {
        let [s0, s1, s2, s3, s4] = self.speeds;
        let [c0, c1, c2, c3] = self.countdowns;
        if speed < s0 {
            0
        } else if speed < s1 || speed < s2 {
            c0
        } else if speed < s3 {
            c1
        } else if speed < s4 {
            c2
        } else {
            c3
        }
    }
}

/// A fighter on one frame, as the smoke needs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlyFrame {
    /// In a flying-hit action.
    pub flying: bool,
    /// The action began on this frame (entered, or entered again by a new hit).
    pub entered: bool,
    /// In hitlag: its animation doesn't run.
    pub hitlag: bool,
    /// The knockback velocity at the end of the frame.
    pub knockback: Vec2,
}

/// The frames from `from` to `to` on which the fighter `at` describes starts a puff of smoke,
/// each with the puff's turn (radians about the depth axis).
pub fn puffs(
    times: &SmokeTimes,
    at: impl Fn(Frame) -> Option<FlyFrame>,
    from: Frame,
    to: Frame,
) -> Vec<(Frame, f32)> {
    let mut out = Vec::new();
    let Some(now) = at(to) else { return out };
    if !now.flying {
        return out;
    }
    // back to where the run began
    let mut start = to;
    while start > to - MAX_RUN {
        let Some(s) = at(start) else { break };
        if !s.flying {
            start += 1;
            break;
        }
        if s.entered {
            break;
        }
        start -= 1;
    }
    let Some(first) = at(start).filter(|s| s.flying) else {
        return out;
    };
    let mut count = times.countdown(first.knockback.length()).min(1);
    let mut kb = first.knockback;
    for n in start + 1..=to {
        let Some(s) = at(n) else { break };
        if s.entered {
            count = times.countdown(s.knockback.length()).min(1);
            kb = s.knockback;
            continue;
        }
        if !s.hitlag && count != 0 {
            count -= 1;
            if count == 0 {
                // turned so that its up points along the knockback (the game's
                // `atan2(-kb.x, kb.y)`), the knockback as it was going into the frame
                if n >= from {
                    out.push((n, crate::trig::atan2(-kb.x, kb.y)));
                }
                count = times.countdown(kb.length());
            }
        }
        kb = s.knockback;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMES: SmokeTimes = SmokeTimes {
        speeds: [1.0, 2.0, 3.0, 4.0, 5.0],
        countdowns: [8, 6, 4, 2],
    };

    #[test]
    fn faster_knockback_smokes_more_often() {
        assert_eq!(TIMES.countdown(0.5), 0);
        assert_eq!(TIMES.countdown(1.5), 8);
        assert_eq!(TIMES.countdown(2.5), 8);
        assert_eq!(TIMES.countdown(3.5), 6);
        assert_eq!(TIMES.countdown(4.5), 4);
        assert_eq!(TIMES.countdown(9.0), 2);
    }

    #[test]
    fn puffs_start_after_hitlag_and_follow_the_speed() {
        // entered on 10 at speed 4.5 (up), in hitlag to 13; the speed drops to 3.5 from 20
        let at = |n: Frame| {
            Some(FlyFrame {
                flying: (10..40).contains(&n),
                entered: n == 10,
                hitlag: n <= 13,
                knockback: Vec2::new(0.0, if n < 20 { 4.5 } else { 3.5 }),
            })
        };
        let p = puffs(&TIMES, at, 0, 39);
        let frames: Vec<Frame> = p.iter().map(|(n, _)| *n).collect();
        // first on the first frame out of hitlag, then every 4, every 6 once slower
        assert_eq!(frames, vec![14, 18, 22, 28, 34]);
        assert!(p[0].1.abs() < 1e-6, "straight up is not turned");
        // only those in the window asked for, and none once landed
        assert_eq!(puffs(&TIMES, at, 20, 30).len(), 2);
        assert!(puffs(&TIMES, at, 0, 45).is_empty());
    }

    #[test]
    fn slow_knockback_leaves_no_smoke_and_a_new_hit_restarts() {
        let at = |n: Frame| {
            Some(FlyFrame {
                flying: true,
                entered: n == 0 || n == 20,
                hitlag: false,
                knockback: Vec2::new(if n < 20 { 0.5 } else { -9.0 }, 0.0),
            })
        };
        let p = puffs(&TIMES, at, 0, 30);
        assert_eq!(
            p.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            vec![21, 23, 25, 27, 29]
        );
        // sent left: its up turned a quarter turn anticlockwise
        assert!((p[0].1 - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
    }
}
