//! How hard and which way a hit knocks a fighter, where the replay doesn't say (plan step 6.7).
//!
//! From the game's code as the Melee decompilation has it (`ftColl_80079AB0`, `ftCo_8008DCE0`):
//! the knockback from what the attack deals and the victim's damage and weight, its level (which
//! picks the hurt action, with the height of the hurtbox that was hit), and whether it drives
//! someone standing into the floor: a hard hit well downward bounces them off it with a splash.
//! All numbers are read from the disc's `PlCo.dat`.

use crate::hsd::archive::Archive;
use crate::script::Hitbox;
use glam::Vec2;

/// The common attribute (byte offset) with a fighter's weight.
pub const WEIGHT: u16 = 0x88;

/// Hit angles from here on aren't angles, but say how to find one.
const NO_ANGLE: u16 = 361;

/// The common data's numbers about knockback.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knock {
    /// +0xF4, +0xF8: what a weight counts, and the whole it is taken from.
    pub weight: [f32; 2],
    /// +0x108: the most there is.
    pub most: f32,
    /// +0x110, +0x114, +0x118: a percent, a percent times the attack's damage, and the percent
    /// attacks of a set knockback go by.
    pub percent: [f32; 3],
    /// +0x11C, +0x120: what comes of that, times and plus.
    pub grows: [f32; 2],
    /// +0x154: a knockback's hitstun, and +0x158 to +0x160: the hitstuns the levels start at.
    pub stun: f32,
    pub levels: [f32; 3],
    /// +0x1E8: how far below the floor's line a hit must point to drive someone into it.
    pub steep: f32,
}

impl Knock {
    /// Read from `PlCo.dat`; `None` when it has no common data or its numbers are absurd.
    pub fn parse(a: &Archive) -> Option<Knock> {
        let data = a.ptr(a.public("ftLoadCommonData")?).ok()??;
        let f = |o: u32| a.f32(data.checked_add(o)?).ok().filter(|v| v.is_finite());
        Some(Knock {
            weight: [f(0xf4)?, f(0xf8)?],
            most: f(0x108)?,
            percent: [f(0x110)?, f(0x114)?, f(0x118)?],
            grows: [f(0x11c)?, f(0x120)?],
            stun: f(0x154)?,
            levels: [f(0x158)?, f(0x15c)?, f(0x160)?],
            steep: f(0x1e8)?,
        })
    }

    /// The knockback `h` gives a fighter of `weight` whose damage it brought to `percent`.
    pub fn knockback(&self, h: &Hitbox, weight: f32, percent: f32) -> f32 {
        let [per, whole] = self.weight;
        let w = weight * per;
        let light = whole - w * whole / (1.0 + w);
        let [plain, times, set] = self.percent;
        let from = if h.set_knockback != 0 {
            set * plain + times * set * f32::from(h.set_knockback)
        } else {
            let p = percent.trunc();
            plain * p + times * f32::from(h.damage) * p
        };
        let [grows, least] = self.grows;
        let kb = 0.01 * f32::from(h.growth) * (grows * light * from + least) + f32::from(h.base_knockback);
        kb.min(self.most)
    }

    /// The level (0 to 3) of a hit of `knockback`; the last one sends flying.
    pub fn level(&self, knockback: f32) -> usize {
        let stun = knockback * self.stun;
        self.levels.iter().take_while(|l| stun >= **l).count()
    }

    /// Whether a hit at `angle` (degrees, up from the way it sends) drives someone standing on a
    /// floor whose up is `up` into it; they are sent to `side` (+1: the right).
    pub fn drives_in(&self, angle: u16, up: Vec2, side: f32) -> bool {
        if angle >= NO_ANGLE {
            return false;
        }
        let a = f32::from(angle).to_radians();
        let way = Vec2::new(a.cos() * side, a.sin());
        way.dot(up) < -self.steep.sin()
    }
}

/// The hurt action of a hit of level `level` (0 to 3) on a fighter on the ground, on a hurtbox at
/// `height` (0 low, 1 in the middle, 2 high).
pub fn hurt_action(level: usize, height: u8) -> u16 {
    let height = u16::from(height.min(2));
    match level {
        0..=2 => 81 + level as u16 - 3 * height,
        _ => 89 - height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::Builder;
    use glam::Vec3;

    fn numbers() -> Knock {
        Knock {
            weight: [0.01, 2.0],
            most: 2500.0,
            percent: [0.1, 0.05, 10.0],
            grows: [1.4, 18.0],
            stun: 0.4,
            levels: [10.0, 21.0, 32.0],
            steep: 10f32.to_radians(),
        }
    }

    fn hitbox(damage: u16, growth: u16, base: u16, set: u16) -> Hitbox {
        Hitbox {
            id: 0,
            bone: 0,
            common_bone: false,
            damage,
            size: 1.0,
            offset: Vec3::ZERO,
            angle: 0,
            growth,
            set_knockback: set,
            base_knockback: base,
            element: 0,
            severity: 0,
            sound: 0,
            ignore_scale: false,
            clanks: true,
            shield_damage: 0,
            hits_ground: true,
            hits_air: true,
        }
    }

    #[test]
    fn knockback_grows_with_damage_and_shrinks_with_weight() {
        let k = numbers();
        // (100 + 100 × 10 / 2) / 10 = 60 percent's worth; a weight of 100 halves the two wholes
        let h = hitbox(10, 100, 30, 0);
        assert!((k.knockback(&h, 100.0, 100.0) - (60.0 * 1.4 + 18.0 + 30.0)).abs() < 1e-3);
        assert!(k.knockback(&h, 60.0, 100.0) > k.knockback(&h, 117.0, 100.0));
        // one of a set knockback doesn't care about the damage
        let set = hitbox(10, 100, 0, 40);
        assert_eq!(k.knockback(&set, 100.0, 0.0), k.knockback(&set, 100.0, 200.0));
        assert_eq!(k.knockback(&hitbox(100, 1000, 0, 0), 1.0, 999.0), 2500.0);
    }

    #[test]
    fn levels_pick_the_hurt_action() {
        let k = numbers();
        assert_eq!(
            [0.0, 24.0, 25.0, 60.0, 80.0].map(|kb| k.level(kb)),
            [0, 0, 1, 2, 3]
        );
        assert_eq!([0, 1, 2].map(|h| hurt_action(0, h)), [81, 78, 75]);
        assert_eq!([0, 1, 2].map(|h| hurt_action(2, h)), [83, 80, 77]);
        assert_eq!([0, 1, 2, 9].map(|h| hurt_action(3, h)), [89, 88, 87, 87]);
    }

    #[test]
    fn only_steep_hits_downward_drive_into_the_floor() {
        let k = numbers();
        let flat = |a| k.drives_in(a, Vec2::Y, 1.0);
        assert!(flat(270) && flat(290) && flat(200));
        assert!(!flat(45) && !flat(0) && !flat(355) && !flat(361) && !flat(365));
        // level hits do on a floor that rises that way
        let rising = Vec2::new(-0.5, 0.866);
        assert!(k.drives_in(0, rising, 1.0) && !k.drives_in(0, rising, -1.0));
    }

    #[test]
    fn reads_the_common_numbers() {
        let mut b = Builder::default();
        let root = b.alloc(4);
        let data = b.alloc(0x200);
        b.put_ptr(root, data);
        b.put_f32(data + 0xf8, 2.0);
        b.put_f32(data + 0x160, 32.0);
        b.publics.push(("ftLoadCommonData".into(), root));
        let k = Knock::parse(&Archive::parse(&b.build()).unwrap()).unwrap();
        assert_eq!((k.weight, k.levels), ([0.0, 2.0], [0.0, 0.0, 32.0]));
        b.put_f32(data + 0x1e8, f32::NAN);
        assert_eq!(Knock::parse(&Archive::parse(&b.build()).unwrap()), None);
        // no common data in it
        let mut other = Builder::default();
        other.alloc(4);
        assert_eq!(Knock::parse(&Archive::parse(&other.build()).unwrap()), None);
    }
}
