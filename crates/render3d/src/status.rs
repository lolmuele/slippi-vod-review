//! What a fighter's recorded state looks like on top of its animation (plan step 6.6, fighter
//! extras): the shield bubble, flashes and blinking, hitlag shake and the respawn platform.
//!
//! Only state the replay records is used (Slippi's post-frame update: action state, shield
//! health, the state bit flags, hurtbox collision state and hitlag frames; see the public
//! Slippi replay spec). The shield shrinks by our own formula and the shake is a fixed
//! back-and-forth. The tints were fitted to the game by observation (playback Dolphin frame
//! dumps, plan step 6.7): white during the match entry and pulsing white while invulnerable
//! after a respawn; nothing for dodges, ledge or throw intangibility, Rest, or being hit.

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
    /// Frames the fighter has been in `state` before this one (0 on its first frame); see
    /// [`look_back`].
    pub in_state: u32,
    /// Frames since it left the respawn platform, while that is less than
    /// [`RESPAWN_INVULNERABLE`] frames ago; see [`look_back`].
    pub after_rebirth: Option<u32>,
}

/// `EntryStart` and `EntryEnd`: the fighter appears in its column of light at the match start
/// (`Entry`, before them, is hidden).
pub const ENTRY_START: u16 = 323;
pub const ENTRY_END: u16 = 324;
/// How long `EntryEnd` lasts, and how white the fighter is at its start and end (the eyes show
/// through more and more; the colours come back at once when it ends).
const ENTRY_END_FRAMES: f32 = 30.0;
const ENTRY_END_WHITE: (f32, f32) = (0.85, 0.6);
/// Invulnerable frames after leaving the respawn platform (the replay's hurtbox state shows
/// 120 frames).
pub const RESPAWN_INVULNERABLE: u32 = 120;
/// The respawn glow: how white the fighter is on each frame of its 11-frame cycle (frame 0 =
/// the first frame off the platform). Measured from frame dumps of Jigglypuff's body colour.
const RESPAWN_PULSE: [f32; 11] = [0.0, 0.45, 0.28, 0.18, 0.1, 0.04, 0.0, 0.0, 0.0, 0.0, 0.0];

/// How many frames a fighter has been in its current state, and how long ago it left the
/// respawn platform (only within [`RESPAWN_INVULNERABLE`] frames). `state_at(n)` is its state
/// `n` frames before this one (`None` before the game or while absent).
pub fn look_back(state_at: impl Fn(u32) -> Option<u16>) -> (u32, Option<u32>) {
    let Some(now) = state_at(0) else {
        return (0, None);
    };
    let in_state = (1..=64).find(|&n| state_at(n) != Some(now)).map_or(64, |n| n - 1);
    let after_rebirth = (0..=RESPAWN_INVULNERABLE)
        .find(|&n| state_at(n).is_none_or(|s| REBIRTH_STATES.contains(&s)))
        .filter(|&n| n > 0 && state_at(n).is_some())
        .map(|n| n - 1);
    (in_state, after_rebirth)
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

    /// A flat tint over the fighter: `[r, g, b, amount]` (amount 0 = none). White in
    /// `EntryStart`, a little less over `EntryEnd`. After a respawn, while invulnerable: a short
    /// white pulse every 11 frames ([`RESPAWN_PULSE`]; the game seems to pause it during
    /// hitlag, which we don't).
    pub fn tint(&self) -> [f32; 4] {
        let white = |amount: f32| [1.0, 1.0, 1.0, amount.clamp(0.0, 1.0)];
        match (self.state, self.after_rebirth) {
            (ENTRY_START, _) => white(1.0),
            (ENTRY_END, _) => {
                let (from, to) = ENTRY_END_WHITE;
                let k = (self.in_state as f32 / (ENTRY_END_FRAMES - 1.0)).min(1.0);
                white(from + (to - from) * k)
            }
            (_, Some(t)) if self.hurtbox == 1 => white(RESPAWN_PULSE[t as usize % RESPAWN_PULSE.len()]),
            _ => [0.0; 4],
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
        // invulnerable or intangible without a respawn (throws, ledge, dodges, Rest): no tint
        for hurtbox in [1, 2] {
            s.hurtbox = hurtbox;
            assert_eq!(s.tint(), [0.0; 4]);
        }
        // after a respawn: a pulse every 11 frames, peaking 1 frame in
        s.hurtbox = 1;
        let amount = |s: &mut Status, t| {
            s.after_rebirth = Some(t);
            s.tint()[3]
        };
        assert_eq!(amount(&mut s, 0), 0.0);
        assert_eq!(amount(&mut s, 1), 0.45);
        assert!(amount(&mut s, 4) < amount(&mut s, 2));
        assert_eq!(amount(&mut s, 8), 0.0);
        assert_eq!(amount(&mut s, 12), 0.45);
        s.hurtbox = 0;
        assert_eq!(amount(&mut s, 12), 0.0);
        s.after_rebirth = None;
        // being hit: shaking, no flash
        s.flags = flags(1, 0x30);
        assert_eq!(s.tint(), [0.0; 4]);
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
    fn entry_is_white_then_fades() {
        let mut s = Status {
            state: ENTRY_START,
            ..Status::default()
        };
        assert_eq!(s.tint(), [1.0; 4]);
        s.state = ENTRY_END;
        let fade: Vec<f32> = [0, 29, 40]
            .iter()
            .map(|&n| {
                s.in_state = n;
                s.tint()[3]
            })
            .collect();
        assert_eq!(fade, [0.85, 0.6, 0.6]);
    }

    #[test]
    fn looking_back() {
        // frames: platform (13) up to 5 frames ago, then falling (29)
        let states = |n: u32| Some(if n >= 5 { 13 } else { 29 });
        assert_eq!(look_back(states), (4, Some(4)));
        // left the platform too long ago
        let long = |n: u32| Some(if n >= 200 { 13 } else { 29 });
        assert_eq!(look_back(long), (64, None));
        // the game starts 3 frames ago, no respawn
        let start = |n: u32| (n < 3).then_some(29);
        assert_eq!(look_back(start), (2, None));
        // on the platform now
        assert_eq!(look_back(|_| Some(13)), (64, None));
        assert_eq!(look_back(|_| None), (0, None));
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
