//! How a fighter stands on a floor that leans, and how its code turns its whole body.
//!
//! Scripts say which of its feet are on the ground (command 52): those are put where the floor
//! is under them, the leg bending at hip and knee, and turned the way it leans
//! (`ft_80089B08`, `lbBgFlash_80021410`, `lbBgFlash_80020E38`); a body that lies or slides leans
//! as a whole. Some moves turn the body by their own code: along the way it flies, or by the
//! floor's lean.

use crate::anim::Srt;
use crate::ground::Ground;
use crate::hsd::archive::Archive;
use crate::trig::atan2;
use glam::{EulerRot, Mat3, Mat4, Quat, Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

/// The bits of command 52's value: the one foot, the other, the whole body.
const FEET: [u8; 2] = [2, 1];
const BODY: u8 = 4;
/// How steeply at most a foot goes up or down from the fighter's place.
const STEEPEST: f32 = 0.45;
/// How far a foot turns at most.
const FOOT_TURN: f32 = 20.0 * PI / 180.0;
/// A floor shorter than this leans as the ones beside it do.
const SHORT: f32 = 5.0;

/// A leg: the joints of hip, knee and foot (part numbers in the file).
pub type Leg = [u8; 3];

/// The legs of a fighter, and how far below the knee its foot is (`ftData` +0x58).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Legs {
    pub legs: [Leg; 2],
    pub shin: f32,
}

impl Legs {
    /// Read from a fighter's data file whose `ftData` is at `root`.
    pub fn parse(a: &Archive, root: u32) -> Option<Legs> {
        let at = a.ptr(root.checked_add(0x58)?).ok()??;
        let b = |o: u32| a.u8(at + o).ok();
        let f = |o: u32| a.f32(at + o).ok().filter(|v| v.is_finite());
        Some(Legs {
            legs: [[b(0)?, b(8)?, b(0x10)?], [b(1)?, b(9)?, b(0x11)?]],
            shin: f(0x0c)? + f(0x18)?,
        })
    }
}

/// Which way the floor under a fighter at `at`, facing `facing`, makes its body lean (about its
/// side): at most `most`.
pub fn lean(ground: &Ground, at: Vec2, facing: f32, most: f32) -> f32 {
    let of = |up: Vec2| facing * atan2(up.x, up.y);
    let mut angle = of(ground.normal(at.x, at.y));
    if let Some((long, [before, after])) = ground.beside(at)
        && long < SHORT
    {
        let next = after.map_or(0.0, of);
        let both = before.map_or(next, |b| 0.5 * (of(b) + next));
        if (both - angle).abs() > 10f32.to_radians() {
            angle = both;
        }
    }
    angle.clamp(-most, most)
}

/// What a fighter does on a frame, as far as its body's turns go by it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Doing {
    pub state: u16,
    pub facing: f32,
    /// Its own speed.
    pub velocity: [f32; 2],
    pub airborne: bool,
    /// The direction up from the floor it stands on.
    pub up: Vec2,
    /// Its script's variable 3 is set: its move follows the floor.
    pub follows: bool,
    /// What command 52 last said.
    pub feet: u8,
    /// How far it leans when it lies ([`lean`]), as last worked out on the floor.
    pub lean: f32,
}

/// How the code of fighter `code` turns its root: about its side (x), and about the line of
/// sight (z).
pub fn root_turn(code: &str, d: &Doing) -> [f32; 2] {
    let floor = d.facing * atan2(d.up.x, d.up.y);
    let grounded = !d.airborne;
    match (code, d.state) {
        // PK Thunder at himself: the way he flies
        ("Ns", 361 | 365) => [d.facing * atan2(d.velocity[0], d.velocity[1]) - FRAC_PI_2, 0.0],
        // Falcon Kick
        ("Ca" | "Gn", 357..=362) if grounded => [0.0, -atan2(d.up.x, d.up.y)],
        // Whirling Fortress, Mario's and Luigi's tornadoes, the climbers' hammers and Blizzard
        ("Kp", 359 | 360)
        | ("Mr" | "Dr", 349 | 350)
        | ("Lg", 357 | 358)
        | ("Pp" | "Nn", 343..=346 | 357..=360)
            if grounded && d.follows =>
        {
            [floor, 0.0]
        }
        // Final Cutter landing, Kirby's Stone
        ("Kb", 388 | 392..=398) if grounded => [floor, 0.0],
        _ if d.feet & BODY != 0 => [d.lean, 0.0],
        _ => [0.0; 2],
    }
}

/// Put the feet command 52 (`feet`) names on the ground. `pose` works out the joints in the world
/// from the fighter's joints; it stands at `at`. `joints` are changed.
pub fn plant(
    joints: &mut [Srt],
    legs: &[[usize; 3]; 2],
    shin: f32,
    feet: u8,
    ground: &Ground,
    at: Vec2,
    pose: impl Fn(&[Srt]) -> Vec<Mat4>,
) {
    for ([hip, knee, foot], bit) in legs.iter().zip(FEET) {
        if feet & bit == 0 {
            continue;
        }
        let world = pose(joints);
        let of = |j: &usize| world.get(*j).copied().filter(|m| m.is_finite());
        let (Some(h), Some(k), Some(f)) = (of(hip), of(knee), of(foot)) else {
            continue;
        };
        let place = |m: Mat4| m.w_axis.truncate();
        let below = place(k) + (place(f) - place(k)).normalize_or_zero() * shin;
        let Some((height, up)) = ground.along(at, below.x) else {
            continue;
        };
        let by = step(height - at.y, below.x - at.x);
        if by != 0.0 {
            let to = below + Vec3::Y * by;
            let axis = k.z_axis.truncate().normalize_or_zero();
            let [hips, knees] = bend(axis, [place(h), place(k), place(f)], below, to);
            turn_about(joints, *hip, h, axis, -hips);
            let world = pose(joints);
            if let Some(k) = world.get(*knee) {
                turn_about(joints, *knee, *k, axis, -knees);
            }
        }
        if let (Some(up), Some(j)) = (up, joints.get_mut(*foot)) {
            let side = f.z_axis.truncate().normalize_or_zero().z;
            j.rot[2] += atan2(-up.x * side, up.y).clamp(-FOOT_TURN, FOOT_TURN);
        }
    }
}

/// How far a foot goes up where the floor is `rise` higher than under the fighter, `aside` from
/// it (`fn_8008998C`).
fn step(rise: f32, aside: f32) -> f32 {
    if rise.abs() < 1e-4 || aside == 0.0 {
        0.0
    } else if (rise / aside).abs() > STEEPEST {
        STEEPEST * aside * (rise / aside).signum()
    } else {
        rise
    }
}

/// How far hip and knee turn about `axis` for the foot, held at `below`, to get to `to`.
fn bend(axis: Vec3, [hip, knee, ankle]: [Vec3; 3], below: Vec3, to: Vec3) -> [f32; 2] {
    // (all in the plane the knee bends in)
    let level = |p: Vec3| p - axis * axis.dot(p - knee);
    let (to, hip) = (level(to), level(hip));
    let thigh = knee - hip;
    let hips = (to - hip).angle_between(thigh);
    let knees = PI - (ankle - knee).angle_between(thigh);
    let (upper, lower) = (thigh.length(), (knee - below).length());
    let mut far = (hip - to).length();
    // it never stretches all the way
    let whole = 10.0 * (upper + lower) / 11.0;
    if far > whole {
        far = 1.1 * whole - whole * (whole / far).powi(10) / 10.0;
    }
    let corner = |a: f32, b: f32, c: f32| ((a * a + b * b - c * c) / (2.0 * a * b)).clamp(-1.0, 1.0).acos();
    let mut open = corner(upper, lower, far);
    let left = PI - open;
    let soft = 10f32.to_radians();
    if left < soft {
        let from = PI - soft;
        open = from + left / soft * (open - from);
    }
    let out = [corner(upper, far, lower) - hips, open - knees];
    if out.iter().all(|v| v.is_finite()) {
        out
    } else {
        [0.0; 2]
    }
}

/// Turn joint `j`, which is at `world`, by `angle` about `axis` (in the world).
fn turn_about(joints: &mut [Srt], j: usize, world: Mat4, axis: Vec3, angle: f32) {
    let Some(j) = joints.get_mut(j) else { return };
    let m = Mat3::from_mat4(world);
    let m = Mat3::from_cols(
        m.x_axis.normalize_or_zero(),
        m.y_axis.normalize_or_zero(),
        m.z_axis.normalize_or_zero(),
    );
    let own = (m.transpose() * axis).normalize_or_zero();
    if own == Vec3::ZERO {
        return;
    }
    let was = Quat::from_euler(EulerRot::ZYX, j.rot[2], j.rot[1], j.rot[0]);
    let (z, y, x) = (was * Quat::from_axis_angle(own, angle)).to_euler(EulerRot::ZYX);
    if [x, y, z].iter().all(|v| v.is_finite()) {
        j.rot = [x, y, z];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doing(state: u16) -> Doing {
        Doing {
            state,
            facing: 1.0,
            up: Vec2::Y,
            ..Doing::default()
        }
    }

    #[test]
    fn ness_flies_head_first() {
        let fly = |velocity| {
            root_turn(
                "Ns",
                &Doing {
                    velocity,
                    airborne: true,
                    ..doing(365)
                },
            )
        };
        // level: as he is; up: a quarter turn back
        assert!(fly([3.0, 0.0])[0].abs() < 1e-6);
        assert!((fly([0.0, 3.0])[0] + FRAC_PI_2).abs() < 1e-6);
        assert!((fly([0.0, -3.0])[0] - FRAC_PI_2).abs() < 1e-6);
        assert_eq!(root_turn("Ns", &doing(14)), [0.0; 2]);
    }

    #[test]
    fn a_leaning_floor_turns_what_follows_it() {
        let up = Vec2::new(1.0, 1.0).normalize();
        let on = |state, follows, feet| Doing {
            up,
            follows,
            feet,
            lean: 0.5,
            ..doing(state)
        };
        let half = std::f32::consts::FRAC_PI_4;
        assert!((root_turn("Mr", &on(349, true, 0))[0] - half).abs() < 1e-6);
        assert_eq!(root_turn("Mr", &on(349, false, 0)), [0.0; 2]);
        assert!((root_turn("Ca", &on(357, false, 0))[1] + half).abs() < 1e-6);
        assert_eq!(root_turn("Fx", &on(23, false, 4)), [0.5, 0.0]);
        assert_eq!(root_turn("Fx", &on(14, false, 3)), [0.0; 2]);
        let air = Doing {
            airborne: true,
            ..on(357, true, 4)
        };
        assert_eq!(root_turn("Ca", &air), [0.5, 0.0]);
        let air = Doing { feet: 3, ..air };
        assert_eq!(root_turn("Ca", &air), [0.0; 2]);
    }

    #[test]
    fn a_step_isnt_steeper_than_a_leg_gives() {
        assert_eq!(step(0.0, 2.0), 0.0);
        assert_eq!(step(0.5, 2.0), 0.5);
        assert!((step(3.0, 2.0) - 0.9).abs() < 1e-6);
        assert!((step(-3.0, 2.0) + 0.9).abs() < 1e-6);
        assert!((step(-3.0, -2.0) + 0.9).abs() < 1e-6);
    }

    /// A leg straight down with a slight bend at the knee, the way round the models have it.
    fn leg() -> Vec<Srt> {
        let one = |x: f32, turn: f32| Srt {
            scale: [1.0; 3],
            rot: [0.0, 0.0, turn],
            trans: [x, 0.0, 0.0],
        };
        vec![one(0.0, -FRAC_PI_2 - 0.3), one(3.0, 0.6), one(3.0, -0.3)]
    }

    fn posed(j: &[Srt]) -> Vec<Mat4> {
        let mut at = Mat4::from_translation(Vec3::Y * 6.0);
        j.iter()
            .map(|j| {
                at *= Mat4::from_rotation_translation(Quat::from_rotation_z(j.rot[2]), Vec3::from(j.trans));
                at
            })
            .collect()
    }

    #[test]
    fn a_foot_goes_where_the_floor_is() {
        let slope = Ground {
            floors: vec![[[-20.0, -6.0], [20.0, 6.0]]],
            walls: Vec::new(),
            ..Ground::default()
        };
        let mut joints = leg();
        // (a step aside, so that the floor is higher or lower than under the fighter)
        joints[0].rot[2] += 0.35;
        let foot = |j: &[Srt]| posed(j)[2].w_axis.truncate();
        let was = foot(&joints);
        plant(&mut joints, &[[0, 1, 2]; 2], 3.0, 2, &slope, Vec2::ZERO, posed);
        let now = foot(&joints);
        let rise = 0.3 * was.x;
        assert!(rise.abs() > 0.3, "{was}");
        assert!((now - was - Vec3::Y * rise).length() < 1e-3, "{was} {now} {rise}");
        // a floor out of reach: the leg stretches as far as it goes
        let slope = Ground {
            floors: vec![[[-20.0, 6.0], [20.0, -6.0]]],
            walls: Vec::new(),
            ..Ground::default()
        };
        let mut joints = leg();
        joints[0].rot[2] += 0.35;
        plant(&mut joints, &[[0, 1, 2]; 2], 3.0, 2, &slope, Vec2::ZERO, posed);
        let now = foot(&joints);
        assert!(now.y < was.y && now.y > was.y - rise, "{was} {now}");
        // not this foot: nothing
        let mut other = leg();
        plant(&mut other, &[[0, 1, 2]; 2], 3.0, 0, &slope, Vec2::ZERO, posed);
        assert_eq!(other, leg());
    }
}
