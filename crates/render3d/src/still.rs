//! Action states without an animation (motion-table index `-1`): what the fighter shows there.
//!
//! Observed in the playback Dolphin (`ko-fd-puff-falcon-v3.20.slp`): during `Entry` (frames -123 ..
//! -119) neither fighter is drawn; after a blast-zone KO (`DeadDown`, `DeadRight`, ...) the fighter
//! is gone until `Rebirth`. `EntryEnd` keeps the last pose of `EntryStart`. So: the states where
//! the fighter is out of the game are hidden, every other state without an animation keeps the
//! pose the fighter had when it entered it ([`held_from`]).

/// Action states in which the fighter isn't drawn when it has no animation for them:
/// `DeadDown`, `DeadLeft`, `DeadRight`, `DeadUp` (blast-zone KOs), `Sleep` (out of the game) and
/// `Entry` (before it appears).
pub const HIDDEN: [u16; 6] = [0, 1, 2, 3, 11, 322];

/// Whether a fighter in `state`, for which it has no animation, isn't drawn.
pub fn hidden(state: u16) -> bool {
    HIDDEN.contains(&state)
}

/// `FallF` and `FallB`: no animation index either, but the fighter is falling and leaning by the
/// stick; they keep the Fall animation ([`crate::fighter::FighterAssets::pose`]'s fallback), not a
/// held pose.
pub const FALLING: [u16; 2] = [30, 31];

/// Whether a fighter in `state`, for which it has no animation, keeps its earlier pose.
pub fn keeps_pose(state: u16) -> bool {
    !hidden(state) && !FALLING.contains(&state)
}

/// How far back [`held_from`] looks for a pose to keep (10 s; our own bound).
pub const LOOK_BACK: usize = 600;

/// The frame whose pose a fighter keeps at frame index `i`: the latest index before `i` (at most
/// [`LOOK_BACK`] back) for which `animated(j)` is true. `None` when there is none.
pub fn held_from(i: usize, animated: impl Fn(usize) -> bool) -> Option<usize> {
    (i.saturating_sub(LOOK_BACK)..i).rev().find(|&j| animated(j))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deaths_sleep_and_entry_hide() {
        for s in [0, 1, 2, 3, 11, 322] {
            assert!(hidden(s), "{s}");
        }
        // Rebirth, RebirthWait, Wait, EntryStart, EntryEnd
        for s in [12, 13, 14, 323, 324] {
            assert!(!hidden(s), "{s}");
        }
    }

    #[test]
    fn falling_keeps_the_fall_animation() {
        assert!(!keeps_pose(30));
        assert!(!keeps_pose(31));
        assert!(!keeps_pose(0));
        assert!(keeps_pose(324));
        assert!(keeps_pose(294));
    }

    #[test]
    fn keeps_the_latest_animated_frame() {
        let animated = |j: usize| j < 5 || j == 8;
        assert_eq!(held_from(7, animated), Some(4));
        assert_eq!(held_from(10, animated), Some(8));
        assert_eq!(held_from(0, animated), None);
        assert_eq!(held_from(2000, |_| true), Some(1999));
        assert_eq!(held_from(2000, |j| j < 1000), None);
    }
}
