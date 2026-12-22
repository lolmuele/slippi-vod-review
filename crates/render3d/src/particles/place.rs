//! How a particle generator is put in the world, as the game does it (plan step 6.7;
//! decompilation: `psappsrt.c`, `generator.c` `hsd_8039D214`, `hsd_8039EFAC`, `hsd_8039F6CC`,
//! `eflib.c` `efLib_CreateGenerator*`).
//!
//! A generator either makes its particles in the world, where they stay as it moves on, or in a
//! space of its own (HSD's "AppSRT": a place, a turn and a scale): then all its particles move,
//! turn and grow with that space for as long as they live. Some generators' spaces always face
//! the camera (their kind's [`BILLBOARD_A`](super::kind::BILLBOARD_A)).

use glam::{Mat3, Mat4, Vec3};

/// A generator's own space, which its particles live in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Space {
    pub translate: Vec3,
    pub rot: Mat3,
    /// Particles' places and sizes are scaled by it.
    pub scale: Vec3,
    /// Its axes are the camera's (right, up, toward the eye) and unscaled; only the particles'
    /// sizes take the scale (`psDispSubAppSRT` with `xA2`).
    pub camera: bool,
}

impl Space {
    pub const fn at(translate: Vec3) -> Space {
        Space {
            translate,
            rot: Mat3::IDENTITY,
            scale: Vec3::ONE,
            camera: false,
        }
    }

    pub fn turned(mut self, rot: Mat3) -> Space {
        self.rot = rot;
        self
    }

    pub fn scaled(mut self, scale: Vec3) -> Space {
        self.scale = scale;
        self
    }

    /// From the space to the world (not for one facing the camera).
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_translation(self.translate) * Mat4::from_mat3(self.rot * Mat3::from_diagonal(self.scale))
    }
}

/// How a generator is put in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Put {
    /// At a point of the world (`efLib_CreateGenerator`).
    At(Vec3),
    /// On a joint (its world matrix), following its place and turn (`hsd_8039EFAC`).
    Joint(Mat4),
    /// Where the joint is and turned as it is now; it doesn't follow it (`hsd_8039F6CC`).
    Once(Mat4),
    /// In a space of its own that stays (`efLib_CreateGenerator_AddAppSRT`).
    Space(Space),
    /// In a space of its own whose place follows a joint
    /// (`efLib_CreateGenerator_Attach_AddAppSRT`), and its scale too when `scale`.
    JointSpace { joint: Mat4, space: Space, scale: bool },
}

/// The turn of a world matrix, without its scale.
pub fn turn_of(m: Mat4) -> Mat3 {
    let m = Mat3::from_mat4(m);
    let col = |v: Vec3| v.try_normalize().unwrap_or(Vec3::ZERO);
    Mat3::from_cols(col(m.x_axis), col(m.y_axis), col(m.z_axis))
}

/// The scale of a world matrix (`HSD_MtxGetScale`).
pub fn scale_of(m: Mat4) -> Vec3 {
    let m = Mat3::from_mat4(m);
    Vec3::new(m.x_axis.length(), m.y_axis.length(), m.z_axis.length())
}

/// How the game puts generator `id`, started by an effect model's animation, in the world: on
/// `joint`, of an effect whose root joint is `root` (`efLib_SpawnParticleEffect`). `still`: one
/// the joint holds instead of a mesh, not one its animation starts.
pub fn started_by_model(id: u32, joint: Mat4, root: Mat4, still: bool) -> Put {
    let turn = turn_of(root);
    // the root's turns about y and z (it has none about x)
    let turn_y = Mat3::from_rotation_y((-turn.x_axis.z).clamp(-1.0, 1.0).asin());
    let turn_z = Mat3::from_rotation_z((-turn.y_axis.x).atan2(turn.y_axis.y));
    let size = scale_of(root);
    let point = |m: Mat4| m.w_axis.truncate();
    let own = Space::at(point(joint));
    let follow = |space, scale| Put::JointSpace { joint, space, scale };
    match id {
        0x4A38..=0x4A3A | 0xB798..=0xB79A => follow(own.turned(turn_y), false),
        0x2D | 0x2E | 0x31 => follow(own.scaled(scale_of(joint)), true),
        0x127 => follow(own.turned(turn_y).scaled(size), false),
        0x2 | 0x6 | 0xA3 | 0xA7 | 0xAA | 0xF2 | 0x12A | 0x132 | 0x133 => follow(own.scaled(size), false),
        0x16D..=0x170 | 0x7E2 => Put::Space(Space::at(point(root)).turned(turn_y)),
        0xD4 => Put::Space(Space::at(point(root)).turned(turn_z).scaled(size)),
        0x243 => Put::Space(Space::at(point(root)).turned(turn_z)),
        0xE3 => Put::Space(own.scaled(size)),
        _ if still => Put::Once(joint),
        _ => Put::Joint(joint),
    }
}

/// A turn's angles as HSD's joints have them (radians about x, then y, then z).
#[cfg(test)]
fn angles(m: Mat3) -> Vec3 {
    let (z, y, x) = m.to_euler(glam::EulerRot::ZYX);
    Vec3::new(x, y, z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn generators_take_what_the_game_gives_them_from_the_effect() {
        let root = Mat4::from_translation(Vec3::new(3.0, 4.0, 0.0))
            * Mat4::from_rotation_z(0.3)
            * Mat4::from_rotation_y(-0.8)
            * Mat4::from_scale(Vec3::splat(0.42));
        let joint = root * Mat4::from_translation(Vec3::Y * 10.0);
        // a hit spark's: the effect's scale, on the joint, not turned
        let Put::JointSpace { space, scale, .. } = started_by_model(2, joint, root, false) else {
            panic!("in a space of its own");
        };
        assert!((space.scale - Vec3::splat(0.42)).length() < 1e-5);
        assert_eq!((space.rot, scale), (Mat3::IDENTITY, false));
        assert!((space.translate - joint.transform_point3(Vec3::ZERO)).length() < 1e-5);
        // the KO's star: at the root, turned about z only
        let Put::Space(s) = started_by_model(0xD4, joint, root, false) else {
            panic!("a space that stays");
        };
        assert!((angles(s.rot) - Vec3::Z * 0.3).length() < 1e-4, "{:?}", s.rot);
        assert!((s.translate - Vec3::new(3.0, 4.0, 0.0)).length() < 1e-5);
        let Put::Space(s) = started_by_model(0x16D, joint, root, false) else {
            panic!("a space that stays");
        };
        assert!((angles(s.rot) - Vec3::Y * -0.8).length() < 1e-4);
        // the rest: on the joint, unscaled; those a joint holds stay where they start
        assert_eq!(started_by_model(9, joint, root, false), Put::Joint(joint));
        assert_eq!(started_by_model(9, joint, root, true), Put::Once(joint));
        // a quarter turn (the fighters' facing) is read back
        let left = Mat4::from_rotation_y(-FRAC_PI_2);
        let Put::JointSpace { space, .. } = started_by_model(0x127, left, left, false) else {
            panic!("in a space of its own");
        };
        assert!((space.rot * Vec3::Z + Vec3::X).length() < 1e-3);
    }
}
