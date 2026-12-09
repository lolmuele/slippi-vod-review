//! What a fighter's recorded state looks like on top of its animation (plan step 6.6, fighter
//! extras): the shield bubble, flashes and blinking, hitlag shake and the respawn platform.
//!
//! Only state the replay records is used (Slippi's post-frame update: action state, shield
//! health, the state bit flags, hurtbox collision state and hitlag frames; see the public
//! Slippi replay spec). The looks are our own simple stand-ins, not the game's effects: the
//! shield shrinks by our own formula, flashes and blinks are flat tints on fixed frame rhythms,
//! and the shake is a fixed back-and-forth.

/// A fighter's recorded state on one frame, as far as these visuals need it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Status {
    /// The frame (any steady count: blinking and shaking alternate on it).
    pub frame: i32,
    /// The action state.
    pub state: u16,
    /// Shield health, 0–60.
    pub shield: f32,
    /// The five state bit-flag bytes (Slippi ≥ 2.0), `None` for older replays.
    pub flags: Option<[u8; 5]>,
    /// Hurtbox collision state: 0 vulnerable, 1 invulnerable, 2 intangible (Slippi ≥ 2.0).
    pub hurtbox: u8,
    /// Hitlag frames left (Slippi ≥ 3.8; 0 before).
    pub hitlag: f32,
}

/// The guard states (`GuardOn`, `Guard`, `GuardOff`, `GuardSetOff`, `GuardReflect`), for replays
/// without state flags.
pub const GUARD_STATES: std::ops::RangeInclusive<u16> = 178..=182;
/// `Rebirth` and `RebirthWait`: on the respawn platform.
pub const REBIRTH_STATES: std::ops::RangeInclusive<u16> = 12..=13;

/// Full shield health.
pub const SHIELD_MAX: f32 = 60.0;

/// Spec flag bits: byte index into [`Status::flags`] and mask.
const SHIELD_ACTIVE: (usize, u8) = (2, 0x80);
const DEFENDER_HITLAG: (usize, u8) = (1, 0x10);
const IN_HITLAG: (usize, u8) = (1, 0x20);

impl Status {
    fn flag(&self, (byte, mask): (usize, u8)) -> Option<bool> {
        self.flags.map(|f| f[byte] & mask != 0)
    }

    /// Whether the shield is up: the spec's "shield active" flag, or a guard state when the
    /// replay has no flags.
    pub fn shielding(&self) -> bool {
        self.flag(SHIELD_ACTIVE)
            .unwrap_or_else(|| GUARD_STATES.contains(&self.state))
    }

    /// The shield's radius for a fighter whose full shield is `size` (the data file's shield
    /// size; HSDLib's viewer draws a full shield with radius `size / 2`). It shrinks with shield
    /// health to a third of that (our own formula, not the game's).
    pub fn shield_radius(&self, size: f32) -> f32 {
        let h = (self.shield / SHIELD_MAX).clamp(0.0, 1.0);
        let h = if h.is_finite() { h } else { 1.0 };
        size / 2.0 * (1.0 / 3.0 + 2.0 / 3.0 * h)
    }

    /// Whether the fighter is being hit and frozen in hitlag (the defender, not the attacker).
    pub fn hit_frozen(&self) -> bool {
        match self.flags {
            Some(_) => self.flag(DEFENDER_HITLAG) == Some(true),
            None => false,
        }
    }

    /// Whether it is in hitlag at all (attacker or defender).
    pub fn in_hitlag(&self) -> bool {
        self.flag(IN_HITLAG).unwrap_or(false) || self.hitlag > 0.0
    }

    /// On the respawn platform.
    pub fn on_platform(&self) -> bool {
        REBIRTH_STATES.contains(&self.state)
    }

    /// A flat tint over the fighter: `[r, g, b, amount]` (amount 0 = none). A red flash while
    /// frozen by a hit; white blinking while invulnerable (respawn, ledge grab) and pale-blue
    /// blinking while intangible (dodges), every other two frames.
    pub fn tint(&self) -> [f32; 4] {
        let blink_on = self.frame.rem_euclid(4) < 2;
        if self.hit_frozen() {
            [1.0, 0.25, 0.2, 0.45]
        } else if self.hurtbox == 1 && blink_on {
            [1.0, 1.0, 1.0, 0.5]
        } else if self.hurtbox == 2 && blink_on {
            [0.55, 0.8, 1.0, 0.45]
        } else {
            [0.0; 4]
        }
    }

    /// How far to shake the fighter sideways (world units): back and forth every frame while
    /// frozen by a hit.
    pub fn shake(&self) -> f32 {
        if self.hit_frozen() {
            if self.frame.rem_euclid(2) == 0 { 0.8 } else { -0.8 }
        } else {
            0.0
        }
    }
}

/// Our own tint for a team battle's shade (`1` light, `2` dark; the Slippi spec's Game Start
/// "team shade"), which tells teammates with the same character and costume apart; none for `0`.
pub fn shade_tint(shade: u8) -> [f32; 4] {
    match shade {
        1 => [1.0, 1.0, 1.0, 0.3],
        2 => [0.0, 0.0, 0.0, 0.35],
        _ => [0.0; 4],
    }
}

/// The port colours (P1 red, P2 blue, P3 yellow, P4 green), as the 2D view draws them.
pub fn port_rgb(port: u8) -> [f32; 3] {
    let c = |r: u8, g: u8, b: u8| [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0];
    match port {
        0 => c(0xe8, 0x4f, 0x4f),
        1 => c(0x4f, 0x80, 0xe8),
        2 => c(0xe8, 0xc5, 0x4f),
        3 => c(0x4f, 0xb8, 0x64),
        _ => c(0x90, 0x90, 0x90),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flags(byte: usize, mask: u8) -> Option<[u8; 5]> {
        let mut f = [0; 5];
        f[byte] = mask;
        Some(f)
    }

    #[test]
    fn shield_from_flags_or_guard_states() {
        let mut s = Status {
            state: 179,
            ..Status::default()
        };
        assert!(s.shielding());
        s.flags = Some([0; 5]);
        assert!(!s.shielding(), "the flag wins when the replay has flags");
        s.flags = flags(2, 0x80);
        s.state = 14;
        assert!(s.shielding());
        s.flags = None;
        assert!(!s.shielding());
    }

    #[test]
    fn shield_shrinks_with_health() {
        let mut s = Status {
            shield: 60.0,
            ..Status::default()
        };
        assert_eq!(s.shield_radius(15.0), 7.5);
        s.shield = 0.0;
        assert!((s.shield_radius(15.0) - 2.5).abs() < 1e-5);
        s.shield = 30.0;
        assert!((s.shield_radius(15.0) - 5.0).abs() < 1e-5);
        s.shield = 1e9;
        assert_eq!(s.shield_radius(15.0), 7.5);
        s.shield = f32::NAN;
        assert!(s.shield_radius(15.0).is_finite());
    }

    #[test]
    fn tints_and_shake() {
        let mut s = Status::default();
        assert_eq!(s.tint(), [0.0; 4]);
        assert_eq!(s.shake(), 0.0);
        s.hurtbox = 1;
        let on: Vec<bool> = (0..8)
            .map(|f| {
                s.frame = f;
                s.tint()[3] > 0.0
            })
            .collect();
        assert_eq!(on, [true, true, false, false, true, true, false, false]);
        s.frame = -2; // the first frames are negative
        assert!(s.tint()[3] == 0.0);
        s.hurtbox = 2;
        s.frame = 0;
        assert_eq!(s.tint(), [0.55, 0.8, 1.0, 0.45]);
        s.flags = flags(1, 0x30);
        assert_eq!(s.tint()[0], 1.0);
        assert!(s.hit_frozen() && s.in_hitlag());
        assert_eq!(s.shake(), 0.8);
        s.frame = 1;
        assert_eq!(s.shake(), -0.8);
        // the attacker is in hitlag but isn't frozen by a hit
        s.flags = flags(1, 0x20);
        assert!(s.in_hitlag() && !s.hit_frozen());
        assert_eq!(s.shake(), 0.0);
    }

    #[test]
    fn respawn_platform_states() {
        let s = |state| Status {
            state,
            ..Status::default()
        };
        assert!(s(12).on_platform() && s(13).on_platform());
        assert!(!s(14).on_platform() && !s(11).on_platform());
        assert_eq!(port_rgb(9), port_rgb(200));
    }

    #[test]
    fn team_shades_lighten_or_darken() {
        assert_eq!(shade_tint(0), [0.0; 4]);
        assert_eq!(shade_tint(7), [0.0; 4]);
        assert!(shade_tint(1)[0] == 1.0 && shade_tint(1)[3] > 0.0);
        assert!(shade_tint(2)[0] == 0.0 && shade_tint(2)[3] > 0.0);
    }
}
