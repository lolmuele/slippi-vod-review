//! Where a hit lands and what it shows there (plan step 6.7).
//!
//! From the game's code as the Melee decompilation has it. An attacker's hitboxes are what its
//! action script made (`ftAction_8007121C`: a joint, an offset in the joint's space, a radius, the
//! hit's element and strength), each swept from where it was the frame before to where it is now
//! (`ftColl_8007AD18`). The victim's hurtboxes are capsules on its joints, from its data file
//! (`ftData` +0x30, set up by `ftColl_8007B320`). A hit lands where the first hitbox (lowest id)
//! touches a hurtbox: on the hurtbox's surface toward the hitbox (`lbColl_80006E58`). What shows
//! there depends on the hitbox's element (`ftColl` `hit_effect_ids`, `spawnHitEffect`,
//! `ftColl_80078538`): a normal hit's spark sized by the damage (or a bigger burst for a strong
//! hit), fire, electric sparks, a slash, ice and so on. The limits it uses are read from the
//! disc's `PlCo.dat`.

use super::dispatch::{Anchor, Facing, Spawn, Thing};
use crate::hsd::archive::{Archive, Result};
use crate::script::{Event, Hitbox, Script};
use glam::{Mat4, Vec3};

/// A fighter has four hitboxes.
pub const HITBOXES: usize = 4;

/// Where the hit spark limits are in the common fighter data (`ftCommonData` +0x3F0): the
/// knockback from which a normal hit shows the big burst, then how rarely (one in this many) a
/// normal hit also throws a streak.
const SPARK_LIMITS_AT: u32 = 0x3f0;

/// The hitboxes the script has on at script time `t` (the action's state age), by id: each
/// made by its last command up to `t` and not taken away since. A new action starts with none.
pub fn active(script: &Script, t: f32) -> [Option<Hitbox>; HITBOXES] {
    let mut on = [None; HITBOXES];
    for e in script.between(None, t) {
        match e {
            Event::Hitbox(h) => {
                if let Some(slot) = on.get_mut(usize::from(h.id)) {
                    *slot = Some(h);
                }
            }
            Event::HitboxDamage { id, damage } => {
                if let Some(Some(h)) = on.get_mut(usize::from(id)) {
                    h.damage = damage;
                }
            }
            Event::HitboxSize { id, size } => {
                if let Some(Some(h)) = on.get_mut(usize::from(id)) {
                    h.size = size;
                }
            }
            Event::HitboxOff { id } => {
                if let Some(slot) = on.get_mut(usize::from(id)) {
                    *slot = None;
                }
            }
            Event::HitboxesOff => on = [None; HITBOXES],
            _ => {}
        }
    }
    on
}

/// The hitboxes without damage that `script` puts on as its time goes from after `from` (`None`: it
/// starts) up to `to`, and leaves on: a throw's that only make sparks on the one thrown.
pub fn taps(script: &Script, from: Option<f32>, to: f32) -> impl Iterator<Item = Hitbox> {
    let new = script.between(from, to);
    let on = active(script, to).into_iter().flatten();
    on.filter(move |h| h.damage == 0 && new.contains(&Event::Hitbox(*h)))
}

/// Whether a hitbox of `damage` can have dealt `dealt` percent in action `state`: a move used
/// again and again wears down to 55 %, a fresh one deals 5 % more, and a charged smash attack
/// (`AttackS4Hi` to `AttackLw4`) up to 1.3671 times as much.
pub fn could_deal(damage: f32, dealt: f32, state: u16) -> bool {
    let most = if (58..=64).contains(&state) { 1.3671 } else { 1.0 } * 1.05;
    // (percents are recorded rounded down now and then: a point of leeway)
    (damage * 0.55 - 1.0..=damage * most + 1.0).contains(&dealt)
}

/// A hurtbox: a capsule from `a` to `b` (in its joint's space) of radius `radius` (also in the
/// joint's space: it grows with the joint's scale).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hurtbox {
    /// The joint: the part number as read; [`crate::fighter::FighterAssets`] gives our joint.
    pub bone: usize,
    pub a: Vec3,
    pub b: Vec3,
    pub radius: f32,
    /// How high on the body it counts as (0 low, 1 in the middle, 2 high); items' have none.
    pub height: u8,
}

impl Hurtbox {
    /// The hurtboxes in a fighter data file (`ftData` at `root`; +0x30 → a count and a list of
    /// 0x28-byte entries: joint, height, grabbable, two ends, radius). Empty when it has none.
    pub fn read_all(a: &Archive, root: u32) -> Result<Vec<Hurtbox>> {
        match a.ptr(root + 0x30)? {
            Some(table) => Hurtbox::read_list(a, table, true),
            None => Ok(Vec::new()),
        }
    }

    /// The list at `table`; a `fighter`'s says more of each than an item's (its height and
    /// whether it can be grabbed).
    pub fn read_list(a: &Archive, table: u32, fighter: bool) -> Result<Vec<Hurtbox>> {
        let (size, more) = if fighter { (0x28, 8) } else { (0x20, 0) };
        let count = a.i32(table)?.clamp(0, 32) as u32;
        let Some(list) = a.ptr(table + 4)? else {
            return Ok(Vec::new());
        };
        let v = |at: u32| -> Result<Vec3> { Ok(Vec3::new(a.f32(at)?, a.f32(at + 4)?, a.f32(at + 8)?)) };
        (0..count)
            .map(|i| {
                let at = list + i * size;
                Ok(Hurtbox {
                    bone: a.u32(at)? as usize,
                    a: v(at + more + 4)?,
                    b: v(at + more + 0x10)?,
                    radius: a.f32(at + more + 0x1c)?,
                    height: if fighter { a.u32(at + 4)?.min(2) as u8 } else { 1 },
                })
            })
            .collect()
    }
}

/// Where a ball of radius `r` swept from `from` to `to` (world) touches the capsule `a`..`b`
/// (world) of radius `hurt_r` (in the space of `hurt_m`, the hurtbox joint's world matrix): the
/// point on the capsule's surface toward the ball (`lbColl_80006E58`). `None` when they don't
/// touch.
pub fn contact(from: Vec3, to: Vec3, r: f32, a: Vec3, b: Vec3, hurt_r: f32, hurt_m: Mat4) -> Option<Vec3> {
    let (at, overlap) = touch(from, to, r, a, b, hurt_r, hurt_m);
    (overlap >= 0.0).then_some(at)
}

/// As [`contact`], whether they touch or not: the point and how far they overlap (negative: the
/// gap between them).
pub fn touch(from: Vec3, to: Vec3, r: f32, a: Vec3, b: Vec3, hurt_r: f32, hurt_m: Mat4) -> (Vec3, f32) {
    let (s, u) = closest(from, to, a, b);
    let hit = from + (to - from) * s;
    let hurt = a + (b - a) * u;
    let d = hit - hurt;
    let dist = d.length();
    if dist < 1e-5 {
        return (hit, r + hurt_r);
    }
    // the hurtbox's radius measured in its joint's space (scaled joints)
    let local = hurt_m.inverse().transform_vector3(d).length();
    let hurt_r = if local > 1e-5 {
        hurt_r * dist / local
    } else {
        hurt_r
    };
    (hurt + d * (hurt_r / dist), r + hurt_r - dist)
}

/// The parameters (along `p0`..`p1`, along `q0`..`q1`, both in 0..=1) of the two segments'
/// closest points.
fn closest(p0: Vec3, p1: Vec3, q0: Vec3, q1: Vec3) -> (f32, f32) {
    let d1 = p1 - p0;
    let d2 = q1 - q0;
    let r = p0 - q0;
    let a = d1.length_squared();
    let e = d2.length_squared();
    let f = d2.dot(r);
    const EPS: f32 = 1e-6;
    if a <= EPS && e <= EPS {
        return (0.0, 0.0);
    }
    if e <= EPS {
        return ((-d1.dot(r) / a).clamp(0.0, 1.0), 0.0);
    }
    let c = d1.dot(r);
    if a <= EPS {
        return (0.0, (f / e).clamp(0.0, 1.0));
    }
    let b = d1.dot(d2);
    let denom = a * e - b * b;
    let mut s = if denom > EPS {
        ((b * f - c * e) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut t = (b * s + f) / e;
    if t < 0.0 {
        t = 0.0;
        s = (-c / a).clamp(0.0, 1.0);
    } else if t > 1.0 {
        t = 1.0;
        s = ((b - c) / a).clamp(0.0, 1.0);
    }
    (s, t)
}

/// The game's hit spark limits (`ftCommonData` +0x3F0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SparkLimits {
    /// From this knockback on, a normal hit shows the big burst instead of the spark.
    pub burst_knockback: f32,
    /// One normal hit in this many also throws a streak (fighters of the first spark kind).
    pub streak_chance: i32,
}

impl SparkLimits {
    /// Read from `PlCo.dat`'s `ftLoadCommonData` (its first pointer is the common data).
    pub fn parse(a: &Archive) -> Result<Option<SparkLimits>> {
        let Some(root) = a.public("ftLoadCommonData") else {
            return Ok(None);
        };
        let Some(data) = a.ptr(root)? else {
            return Ok(None);
        };
        let at = data.saturating_add(SPARK_LIMITS_AT);
        let burst_knockback = a.f32(at)?;
        let streak_chance = a.i32(at + 4)?;
        Ok(burst_knockback.is_finite().then_some(SparkLimits {
            burst_knockback,
            streak_chance,
        }))
    }
}

/// The game's hit elements that show something of their own (`HitElement`).
pub mod element {
    pub const NORMAL: u8 = 0;
    pub const FIRE: u8 = 1;
    pub const ELECTRIC: u8 = 2;
    pub const SLASH: u8 = 3;
    pub const COIN: u8 = 4;
    pub const ICE: u8 = 5;
    pub const NAP: u8 = 6;
    pub const SLEEP: u8 = 7;
    pub const GROUND: u8 = 9;
    pub const CAPE: u8 = 10;
    pub const DISABLE: u8 = 12;
    pub const DARK: u8 = 13;
}

/// A landed hit, as its effect needs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landed {
    pub element: u8,
    pub damage: f32,
    /// The hit's sound strength (a normal hit's streak needs at least 1).
    pub severity: u8,
    /// The knockback it gave.
    pub knockback: f32,
}

/// The normal hit spark's size for `damage` (`efAsync_Dispatch` 0x3E8).
pub fn spark_size(damage: f32) -> f32 {
    (0.04 * damage + 0.3).clamp(0.3, 1.5)
}

/// What the game starts where `hit` lands (all at the point, facing the victim's way where
/// turned), sized by the returned size. `roll(n)` is the game's `HSD_Randi(n)`; `streaks`
/// is whether the victim's kind of fighter throws the extra streak (its common attribute
/// `hit_spark_variant` is 0). Elements that show nothing (sleep, grab, ...) give nothing.
pub fn effect(
    hit: Landed,
    limits: SparkLimits,
    streaks: bool,
    mut roll: impl FnMut(i32) -> i32,
) -> (Vec<Spawn>, f32) {
    use element::*;
    let at = |thing| Spawn::of(thing, Anchor::Point);
    let model = |index| Thing::Model { file: 0, index };
    let ptcl = Thing::Generator;
    match hit.element {
        NORMAL | GROUND | CAPE => {
            let mut out = Vec::new();
            let mut size = 1.0;
            if hit.knockback < limits.burst_knockback {
                // `efAsync_Dispatch` 0x3E8: one spark in eight is the other kind
                out.push(at(model(if roll(8) == 0 { 9 } else { 0xa })));
                size = spark_size(hit.damage);
            } else {
                out.push(at(ptcl(0xb)));
            }
            if hit.severity >= 1 && streaks && limits.streak_chance > 0 && roll(limits.streak_chance) == 0 {
                out.push(at(ptcl(0x42)).facing(Facing::Reversed));
            }
            (out, size)
        }
        FIRE => (vec![at(ptcl(0x14))], 1.0),
        ELECTRIC => (vec![at(ptcl(0xc))], 1.0),
        SLASH => (vec![at(model(8)).random_z()], 1.0),
        // Mario's coins: a generator of his own file's bank
        COIN => (vec![at(ptcl(0x3f2))], 1.0),
        ICE => (
            vec![at(ptcl(0x50)), at(ptcl(0x54)).facing(Facing::HalfRight)],
            1.0,
        ),
        DARK => (vec![at(ptcl(0x196))], 1.0),
        _ => (Vec::new(), 1.0),
    }
}

/// Less than this much stronger than another attack, an attack is stopped by it (`ftCommonData`
/// +0x3CC, in percent).
const CLANK_RANGE: i32 = 9;

/// Which of two attacks that meet are stopped, by what they deal: each that is makes a spark
/// (`ftColl_80077970`).
pub fn clank(damage: [f32; 2]) -> [bool; 2] {
    let [a, b] = damage.map(|d| d as i32);
    [a - CLANK_RANGE < b, b - CLANK_RANGE < a]
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_weaker_attack_is_stopped() {
        assert_eq!(clank([3.0, 12.0]), [true, false]);
        assert_eq!(clank([10.0, 12.0]), [true, true]);
        assert_eq!(clank([12.0, 3.0]), [false, true]);
    }

    use super::*;
    use crate::script::Hitbox;

    fn hitbox(id: u8, element: u8) -> Hitbox {
        Hitbox {
            id,
            bone: 0,
            common_bone: false,
            damage: 10,
            size: 1.0,
            offset: Vec3::ZERO,
            angle: 0,
            growth: 0,
            set_knockback: 0,
            base_knockback: 0,
            element,
            severity: 1,
            sound: 0,
            ignore_scale: false,
            clanks: true,
            shield_damage: 0,
            hits_ground: true,
            hits_air: true,
        }
    }

    #[test]
    fn a_hitbox_deals_about_its_damage() {
        // Zelda's lightning kick: 20 on the foot, 8 beside it
        assert!(could_deal(20.0, 20.0, 66) && !could_deal(8.0, 20.0, 66));
        assert!(could_deal(8.0, 5.0, 66) && !could_deal(20.0, 8.0, 66));
        // a charged forward smash
        assert!(could_deal(20.0, 28.0, 60) && !could_deal(20.0, 28.0, 66));
    }

    #[test]
    fn hitboxes_come_and_go_with_the_script() {
        let s = Script {
            events: vec![
                (2.0, Event::Hitbox(hitbox(0, 2))),
                (2.0, Event::Hitbox(hitbox(1, 0))),
                (3.0, Event::HitboxDamage { id: 0, damage: 17 }),
                (3.0, Event::HitboxSize { id: 0, size: 9.0 }),
                (4.0, Event::HitboxOff { id: 0 }),
                (6.0, Event::HitboxesOff),
            ],
            ..Script::default()
        };
        assert_eq!(active(&s, 1.0), [None; 4]);
        let on = active(&s, 3.0);
        assert_eq!(on[0].map(|h| (h.element, h.damage, h.size)), Some((2, 17, 9.0)));
        assert!(on[1].is_some());
        let on = active(&s, 5.0);
        assert!(on[0].is_none() && on[1].is_some());
        assert_eq!(active(&s, 6.0), [None; 4]);
    }

    #[test]
    fn a_hitbox_without_damage_taps_once() {
        let tap = Hitbox {
            damage: 0,
            ..hitbox(0, 0)
        };
        let s = Script {
            events: vec![
                (2.0, Event::Hitbox(tap)),
                (2.0, Event::Hitbox(hitbox(1, 0))),
                (4.0, Event::HitboxesOff),
                (5.0, Event::Hitbox(tap)),
                (6.0, Event::HitboxesOff),
            ],
            ..Script::default()
        };
        let on = |from, to| taps(&s, from, to).collect::<Vec<_>>();
        assert_eq!(on(None, 2.0), [tap]);
        assert_eq!(on(Some(1.5), 2.5), [tap]);
        assert_eq!(on(Some(2.5), 3.5), []);
        // on and off again in one frame
        assert_eq!(on(Some(4.5), 6.0), []);
    }

    #[test]
    fn a_hit_lands_on_the_hurtbox_surface_toward_the_hitbox() {
        // a hurtbox along y from 0 to 10, radius 2; a hitbox of radius 3 at x 4
        let at = contact(
            Vec3::new(4.0, 5.0, 0.0),
            Vec3::new(4.0, 5.0, 0.0),
            3.0,
            Vec3::ZERO,
            Vec3::new(0.0, 10.0, 0.0),
            2.0,
            Mat4::IDENTITY,
        );
        assert_eq!(at, Some(Vec3::new(2.0, 5.0, 0.0)));
        // too far
        let far = Vec3::new(6.0, 5.0, 0.0);
        assert_eq!(
            contact(far, far, 3.0, Vec3::ZERO, Vec3::Y * 10.0, 2.0, Mat4::IDENTITY),
            None
        );
        // swept through it from the left to the right of the capsule's top
        let at = contact(
            Vec3::new(-9.0, 12.0, 0.0),
            Vec3::new(9.0, 12.0, 0.0),
            1.0,
            Vec3::ZERO,
            Vec3::new(0.0, 10.0, 0.0),
            2.0,
            Mat4::IDENTITY,
        );
        assert_eq!(at, Some(Vec3::new(0.0, 12.0, 0.0)));
        // a joint scaled by 2 doubles the radius
        let m = Mat4::from_scale(Vec3::splat(2.0));
        assert!(contact(far, far, 3.0, Vec3::ZERO, Vec3::Y * 10.0, 2.0, m).is_some());
    }

    #[test]
    fn elements_show_their_own_effects() {
        let limits = SparkLimits {
            burst_knockback: 120.0,
            streak_chance: 5,
        };
        let hit = |element, knockback| Landed {
            element,
            damage: 20.0,
            severity: 2,
            knockback,
        };
        // a normal hit: spark model 10, or 9 one time in eight, sized by the damage
        let (s, size) = effect(hit(element::NORMAL, 50.0), limits, false, |_| 3);
        assert_eq!(
            s,
            vec![Spawn::of(Thing::Model { file: 0, index: 10 }, Anchor::Point)]
        );
        assert_eq!(size, spark_size(20.0));
        let (s, _) = effect(hit(element::NORMAL, 50.0), limits, false, |_| 0);
        assert_eq!(s[0].thing, Thing::Model { file: 0, index: 9 });
        // strong: the burst; with the streak
        let (s, _) = effect(hit(element::NORMAL, 150.0), limits, true, |_| 0);
        assert_eq!(s[0].thing, Thing::Generator(0xb));
        assert_eq!(s[1].thing, Thing::Generator(0x42));
        assert_eq!(
            effect(hit(element::FIRE, 50.0), limits, true, |_| 0).0[0].thing,
            Thing::Generator(0x14)
        );
        assert_eq!(
            effect(hit(element::ELECTRIC, 50.0), limits, true, |_| 0).0[0].thing,
            Thing::Generator(0xc)
        );
        assert!(effect(hit(7, 50.0), limits, true, |_| 0).0.is_empty());
        assert_eq!(spark_size(0.0), 0.3);
        assert_eq!(spark_size(100.0), 1.5);
    }
}
