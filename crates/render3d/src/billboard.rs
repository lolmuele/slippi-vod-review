//! Meshes that turn to the camera (HSD's billboard joints): glows, lights, flares.
//!
//! The game turns them as it draws (`HSD_JObjMakePositionMtx`): the joint's matrix in the
//! camera's space keeps its place and the length of its axes, and its axes are laid along the
//! camera's. Only the joint's own meshes are turned, not the joints under it. A mesh carries its
//! [`Billboard`], so that it can be turned for whatever camera draws it.

use crate::hsd::scene::{JObj, jflag};
use glam::{Mat4, Vec3};

/// Which axes turn to the camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// All: it faces the camera, its up as near the joint's as it can be.
    Full,
    /// Turned about the joint's own Y axis.
    AboutY,
    /// Turned about the joint's own X axis.
    AboutX,
    /// Flat to the screen, turned only by the joint's own Z rotation.
    Flat,
}

/// A mesh's camera-facing joint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Billboard {
    pub kind: Kind,
    /// It faces the camera's place rather than its plane.
    pub to_eye: bool,
    /// The joint's own Z rotation (for [`Kind::Flat`]).
    pub turn: f32,
    /// The joint's matrix the mesh was placed with.
    pub joint: Mat4,
}

impl Billboard {
    /// The one of joint `j`, placed by `world`; `None` for an ordinary joint.
    pub fn of(j: &JObj, world: Mat4) -> Option<Billboard> {
        let kind = match (j.flags & jflag::BILLBOARD_MASK) >> 9 {
            1 => Kind::Full,
            2 => Kind::AboutY,
            3 => Kind::AboutX,
            4 => Kind::Flat,
            _ => return None,
        };
        Some(Billboard {
            kind,
            to_eye: j.flags & jflag::PBILLBOARD != 0,
            turn: j.rot[2],
            joint: world,
        })
    }

    /// What turns the placed mesh to the camera of `view` (world to camera space, looking along
    /// -Z). Nothing for a joint without size, or seen along an axis it can't turn away from.
    pub fn turned(&self, view: Mat4) -> Mat4 {
        let m = view * self.joint;
        let (x, y, z) = (m.x_axis.truncate(), m.y_axis.truncate(), m.z_axis.truncate());
        let pos = m.w_axis.truncate();
        let size = Vec3::new(x.length(), y.length(), z.length());
        let (x, y, z) = match self.kind {
            Kind::Full if self.to_eye => {
                let side = pos.cross(y);
                (side, side.cross(pos), -pos)
            }
            Kind::Full => {
                let side = y.cross(Vec3::Z);
                (side, Vec3::Z.cross(side), Vec3::Z)
            }
            Kind::AboutY => {
                let side = if self.to_eye {
                    pos.cross(y)
                } else {
                    y.cross(Vec3::Z)
                };
                (side, y, side.cross(y))
            }
            Kind::AboutX => {
                let flat = pos.x.hypot(pos.z);
                let up = if self.to_eye {
                    Vec3::new(-pos.y / flat * pos.x, flat, -pos.y / flat * pos.z)
                } else {
                    Vec3::Y
                };
                let out = x.cross(up);
                (x, out.cross(x), out)
            }
            Kind::Flat => {
                let (s, c) = self.turn.sin_cos();
                (Vec3::new(c, s, 0.0), Vec3::new(-s, c, 0.0), Vec3::Z)
            }
        };
        let to = |axis: Vec3, len: f32| (axis.normalize_or_zero() * len).extend(0.0);
        let turned = Mat4::from_cols(to(x, size.x), to(y, size.y), to(z, size.z), pos.extend(1.0));
        let whole = view.inverse() * turned * self.joint.inverse();
        if whole.is_finite() && whole.determinant().abs() > 1e-6 {
            whole
        } else {
            Mat4::IDENTITY
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::look_at;

    fn of(kind: Kind, joint: Mat4) -> Billboard {
        Billboard {
            kind,
            to_eye: false,
            turn: 0.0,
            joint,
        }
    }

    /// The normal of the joint's XY plane, once turned for `view`, in the camera's space.
    fn normal(b: &Billboard, view: Mat4) -> Vec3 {
        (view * b.turned(view) * b.joint)
            .transform_vector3(Vec3::Z)
            .normalize()
    }

    #[test]
    fn an_edge_on_glow_faces_the_camera_and_keeps_its_place_and_size() {
        // seen from +Z, a plane turned a quarter about Y shows only its edge
        let place = Mat4::from_translation(Vec3::new(3.0, 4.0, 5.0))
            * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2)
            * Mat4::from_scale(Vec3::splat(2.0));
        let view = look_at(Vec3::new(0.0, 10.0, 100.0), Vec3::ZERO, Vec3::Y);
        let b = of(Kind::Full, place);
        assert!((normal(&b, view) - Vec3::Z).length() < 1e-4);
        let m = b.turned(view) * place;
        assert!((m.transform_point3(Vec3::ZERO) - Vec3::new(3.0, 4.0, 5.0)).length() < 1e-3);
        assert!((m.transform_vector3(Vec3::X).length() - 2.0).abs() < 1e-3);
        assert!(m.determinant() > 0.0, "it isn't turned inside out");
    }

    #[test]
    fn one_about_its_own_axis_keeps_it() {
        let place = Mat4::from_rotation_z(0.4) * Mat4::from_rotation_y(1.0);
        let view = look_at(Vec3::new(0.0, 30.0, 100.0), Vec3::ZERO, Vec3::Y);
        let b = of(Kind::AboutY, place);
        let m = b.turned(view) * place;
        let up = place.transform_vector3(Vec3::Y);
        assert!((m.transform_vector3(Vec3::Y) - up).length() < 1e-4);
        // turned as far to the camera as that axis lets it: its X lies in the screen
        let side = (view * m).transform_vector3(Vec3::X);
        assert!(side.z.abs() < 1e-4, "{side}");
    }

    #[test]
    fn no_size_no_turn() {
        let b = of(Kind::Full, Mat4::ZERO);
        assert_eq!(b.turned(Mat4::IDENTITY), Mat4::IDENTITY);
    }
}
