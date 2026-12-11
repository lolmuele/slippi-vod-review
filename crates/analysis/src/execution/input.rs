//! Reading one player's inputs: what counts as a press, and how many frames lie between two
//! frames for the game's input timers.
//!
//! What the game reacts to was checked on the fixtures (every air dodge and L-cancel in them):
//! - **Air dodge**: a new *digital* L/R press (the click). Every air dodge in the fixtures starts on
//!   a frame with a click; pressing the trigger in analog first (often 1–4 frames earlier) doesn't
//!   start one, so an analog press during a jumpsquat followed by the click later gives a late air
//!   dodge, not a wavedash.
//! - **L-cancel**: the *first* press of a hold, analog (≥ [`ANALOG_PRESS`]) or digital L/R or Z,
//!   whichever comes first. A click while the trigger is already held in analog doesn't restart
//!   the window (an analog press 7 frames before landing with the click 5 frames before: missed).
//! - **Tech**: like the L-cancel (the hold's first frame), without Z. The fixtures have one tech and
//!   two missed techs; the analog/click question isn't settled by them, so the earlier of the two
//!   is used, the same as the L-cancel.

use super::Both;
use crate::stats::{Game, GameFrame, Post, Pre};
use svr_core::Frame;

pub const DPAD_MASK: u16 = 0x000f;
pub const Z: u16 = 0x0010;
pub const R: u16 = 0x0020;
pub const L: u16 = 0x0040;
pub const A: u16 = 0x0100;
pub const B: u16 = 0x0200;
pub const X: u16 = 0x0400;
pub const Y: u16 = 0x0800;

/// An analog trigger at or above this counts as pressed (Melee's light-shield threshold).
pub const ANALOG_PRESS: f32 = 0.3;

/// L or R clicked (digital).
pub fn shield_click(pre: &Pre) -> bool {
    pre.buttons & (L | R) != 0
}

/// L or R pressed: clicked, or either trigger at [`ANALOG_PRESS`] or more.
pub fn trigger(pre: &Pre) -> bool {
    shield_click(pre) || pre.triggers.iter().any(|&t| t >= ANALOG_PRESS)
}

/// What L-cancels: L/R ([`trigger`]) or Z.
pub fn l_cancel_input(pre: &Pre) -> bool {
    trigger(pre) || pre.buttons & Z != 0
}

/// X or Y held.
pub fn jump_button(pre: &Pre) -> bool {
    pre.buttons & (X | Y) != 0
}

/// A grab input: Z, or A with L/R.
pub fn grab_input(pre: &Pre) -> bool {
    pre.buttons & Z != 0 || (pre.buttons & A != 0 && trigger(pre))
}

/// The control stick's distance from the centre.
pub fn stick_len(pre: &Pre) -> f32 {
    pre.joystick[0].hypot(pre.joystick[1])
}

/// One player's frames in a game, by frame index (0 = the game's first frame).
pub struct View<'a> {
    pub game: &'a Game,
    pub port: u8,
}

impl<'a> View<'a> {
    pub fn new(game: &'a Game, port: u8) -> Self {
        Self { game, port }
    }

    pub fn len(&self) -> usize {
        self.game.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.game.frames.is_empty()
    }

    /// The frame number of frame index `i`.
    pub fn frame(&self, i: usize) -> Frame {
        self.game.frames.get(i).map_or(Frame::MIN, |f| f.frame)
    }

    fn at(&self, i: usize) -> Option<(&'a GameFrame, u8)> {
        Some((self.game.frames.get(i)?, self.port))
    }

    pub fn post(&self, i: usize) -> Option<&'a Post> {
        let (f, p) = self.at(i)?;
        Some(&f.player(p)?.post)
    }

    pub fn pre(&self, i: usize) -> Option<&'a Pre> {
        let (f, p) = self.at(i)?;
        Some(&f.player(p)?.pre)
    }

    pub fn both(&self, i: usize) -> Option<Both<'a>> {
        let (f, p) = self.at(i)?;
        let pf = f.player(p)?;
        Some((&pf.pre, &pf.post))
    }

    /// The state at `i`, `None` off the ends.
    pub fn state(&self, i: usize) -> Option<u16> {
        self.post(i).map(|p| p.state)
    }

    /// `i` is the first frame of its action state.
    pub fn starts(&self, i: usize, state: u16) -> bool {
        self.state(i) == Some(state) && (i == 0 || self.state(i - 1) != Some(state))
    }

    /// `held` is true at `i` and wasn't at `i - 1` (a new press; never on the first frame).
    pub fn pressed(&self, i: usize, held: fn(&Pre) -> bool) -> bool {
        let (Some(prev), Some(cur)) = (i.checked_sub(1).and_then(|j| self.pre(j)), self.pre(i)) else {
            return false;
        };
        held(cur) && !held(prev)
    }

    /// The player's own logic ran on frame `i`: not frozen in hitlag. A frame is frozen when the
    /// action state and its frame counter are the same as on the frame before. Without the frame
    /// counter (Slippi < 0.2) every frame counts.
    pub fn ran(&self, i: usize) -> bool {
        let (Some(prev), Some(cur)) = (i.checked_sub(1).and_then(|j| self.post(j)), self.post(i)) else {
            return true;
        };
        cur.state != prev.state || cur.state_age.is_none() || cur.state_age != prev.state_age
    }

    /// Frames between `a` and `b` (`a ≤ b`) that the player's input timers see: the frames in
    /// `a + 1 ..= b` that [`ran`](View::ran).
    pub fn active(&self, a: usize, b: usize) -> u32 {
        (a + 1..=b).filter(|&k| self.ran(k)).count() as u32
    }

    /// The last frame in `from..=to` (searching backwards) where `held` was newly pressed.
    pub fn last_press(&self, from: usize, to: usize, held: fn(&Pre) -> bool) -> Option<usize> {
        (from..=to).rev().find(|&k| self.pressed(k, held))
    }

    /// The first frame in `from..=to` where `held` was newly pressed.
    pub fn first_press(&self, from: usize, to: usize, held: fn(&Pre) -> bool) -> Option<usize> {
        (from..=to).find(|&k| self.pressed(k, held))
    }

    /// The first frame after `i` whose state differs from `i`'s (or the end).
    pub fn state_end(&self, i: usize) -> usize {
        let s = self.state(i);
        let mut j = i + 1;
        while j < self.len() && self.state(j) == s {
            j += 1;
        }
        j
    }

    /// The first frame of the run of `i`'s state that contains `i`.
    pub fn state_start(&self, i: usize) -> usize {
        let s = self.state(i);
        let mut j = i;
        while j > 0 && self.state(j - 1) == s {
            j -= 1;
        }
        j
    }
}

/// The air-dodge angle in degrees below the horizontal (0 = flat, 90 = straight down; negative
/// = upwards), from the control stick.
pub fn angle_below_horizontal(pre: &Pre) -> f64 {
    let [x, y] = pre.joystick;
    f64::from(-y).atan2(f64::from(x.abs())).to_degrees()
}

/// Rounded to a tenth for `data`.
pub fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
