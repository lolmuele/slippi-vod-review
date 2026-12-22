//! Particles as quads facing the camera (HSDLib's `Particle.Render`, MIT): a square of half-size
//! `size` turned by the particle's rotation, or stretched back along its velocity for trails.

use super::bank::ParticleBank;
use super::kind;
use super::sim::{Particle, Rgba8};
use glam::{Mat3, Mat4, Quat, Vec3};

/// How a sprite is blended over what is behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Blend {
    /// Ordinary alpha blending.
    Alpha,
    /// Added by its alpha.
    Add,
    /// Drawn over what is behind.
    Opaque,
}

/// The game's drawing order (`particleSort`): the cut-out particles, then the others; in each the
/// last list last, by the particles' group bits, the newest first. Sprites of several banks are put
/// together by sorting them (stably) by this.
pub type Order = (bool, bool, u8, u32);

/// One particle to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Sprite {
    /// Corners in order around the quad (two triangles: 0 1 2 and 0 2 3).
    pub corners: [Vec3; 4],
    pub uv: [[f32; 2]; 4],
    /// Per corner (trails fade towards their tail).
    pub alpha: [f32; 4],
    pub prim: Rgba8,
    pub env: Rgba8,
    /// The texture lerps from `env` to `prim` (else it is multiplied by `prim`).
    pub prim_env: bool,
    /// Index into the bank's images (`None`: no texture, plain colour).
    pub image: Option<usize>,
    pub blend: Blend,
    /// GX alpha compare: op (0 and, 1 or, 2 xor, 3 xnor), two comparisons, two references.
    pub alpha_test: (u8, [u8; 2], [u8; 2]),
    /// Cut out by its alpha test: drawn before the others, writing depth.
    pub edge: bool,
    pub nearest: bool,
    /// Texture repeats mirrored (the coordinates run over two repeats).
    pub mirror: [bool; 2],
    /// Its place in the game's drawing order: [`Order`].
    pub order: Order,
    /// A prim colour per corner instead of `prim` (sword trails).
    pub corner_prim: Option<[Rgba8; 4]>,
}

/// The corners' texture coordinates by flip (S, T): HSDLib's `TexFlipCoords`.
const FLIP_UV: [[[f32; 2]; 4]; 4] = [
    [[0.0, 1.0], [0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
    [[1.0, 1.0], [1.0, 0.0], [0.0, 0.0], [0.0, 1.0]],
    [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]],
    [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.0, 0.0]],
];

/// The particles as sprites for a camera with `view` and `view_proj`, in the game's drawing
/// order.
pub fn sprites(particles: &[Particle], bank: &ParticleBank, view: Mat4, view_proj: Mat4) -> Vec<Sprite> {
    let inv = view.inverse();
    let right = inv.x_axis.truncate();
    let up = inv.y_axis.truncate();
    let axes = Mat3::from_cols(right, up, inv.z_axis.truncate());
    let mut out = Vec::new();
    for p in particles {
        if p.has(kind::POINT) || !p.position.is_finite() || !p.size.is_finite() {
            continue;
        }
        let mut p = p.clone();
        if let Some(at) = p.camera_at {
            p.position = at + axes * p.position;
            p.velocity = axes * p.velocity;
        }
        out.push(sprite(&p, bank, right, up, view_proj));
    }
    out.sort_by_key(|s| s.order);
    out
}

fn sprite(p: &Particle, bank: &ParticleBank, right: Vec3, up: Vec3, view_proj: Mat4) -> Sprite {
    let pos = p.position;
    let mut s = (right + up) * p.size;
    let mut e = (right - up) * p.size;
    let mut rotation = p.rotate;
    let prev = pos - p.velocity;
    let moving = p.has(kind::TRAIL) || p.has(kind::DIR_VEC);
    if moving && !p.has(kind::TORNADO) {
        // turn the quad along the particle's motion on screen
        let a = view_proj.project_point3(pos);
        let b = view_proj.project_point3(prev);
        let d = a - b;
        if d.x.is_finite() && d.y.is_finite() && (d.x != 0.0 || d.y != 0.0) {
            rotation = crate::trig::atan2(d.x, d.y);
            if p.has(kind::DIR_VEC) {
                rotation += p.rotate;
            }
        }
    }
    if rotation.abs() > 0.01 {
        let axis = s.cross(e).normalize_or_zero();
        if axis != Vec3::ZERO {
            let q = Quat::from_axis_angle(axis, rotation);
            s = q * s;
            e = q * e;
        }
    }
    let flip = ((p.kind >> 18) & 3) as usize;
    let uv = FLIP_UV[flip];
    let (corners, alpha) = if p.has(kind::TRAIL) && !p.has(kind::TORNADO) {
        let t = p.trail_alpha;
        ([prev - s, pos - e, pos + s, prev + e], [t, 1.0, 1.0, t])
    } else {
        ([pos - s, pos - e, pos + s, pos + e], [1.0; 4])
    };
    let mirror = [p.has(kind::MIRROR_S), p.has(kind::MIRROR_T)];
    let uv = uv.map(|[u, v]| {
        [
            if mirror[0] { u * 2.0 } else { u },
            // (one repeat further down than across: `psDispParticles`' texture matrix)
            if mirror[1] { v * 2.0 + 1.0 } else { v },
        ]
    });
    let image = if p.has(kind::HAS_TEXTURE) {
        bank.image(p.tex_group, p.pose)
    } else {
        None
    };
    let (mode, refs) = p.alpha_compare();
    Sprite {
        corners,
        uv,
        alpha,
        prim: p.prim(),
        env: p.env(),
        prim_env: p.has(kind::PRIM_ENV),
        image,
        blend: match (p.kind >> kind::BLEND_SHIFT) & 3 {
            0 => Blend::Alpha,
            1 => Blend::Add,
            _ => Blend::Opaque,
        },
        alpha_test: (mode >> 6, [(mode >> 3) & 7, mode & 7], refs),
        edge: p.has(kind::TEX_EDGE),
        nearest: p.has(kind::NEAREST_TEX),
        mirror,
        order: (
            !p.has(kind::TEX_EDGE),
            p.late,
            ((p.kind & kind::BIT_GROUP) >> 25) as u8,
            p.age,
        ),
        corner_prim: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::look_at;
    use crate::particles::Put;
    use crate::particles::bank::GeneratorDesc;
    use crate::particles::sim::System;

    #[test]
    fn a_particle_faces_the_camera_and_is_twice_its_size_wide() {
        let d = GeneratorDesc {
            shape: 1,
            flags: 0,
            tex_group: -1,
            gen_life: 2,
            life: 10,
            kind: 0,
            gravity: 0.0,
            friction: 0.0,
            velocity: Vec3::ZERO,
            radius: 0.0,
            angle: 0.0,
            random: -1.0,
            size: 3.0,
            params: [0.0; 3],
            commands: vec![0x10, 0xff],
        };
        let bank = ParticleBank {
            generators: vec![Some(d)],
            ..Default::default()
        };
        let mut s = System::new(&bank, 1);
        s.spawn(0, Put::At(Vec3::new(1.0, 2.0, 0.0)));
        s.step(None);
        let view = look_at(Vec3::new(1.0, 2.0, 50.0), Vec3::new(1.0, 2.0, 0.0), Vec3::Y);
        let out = sprites(&s.particles, &bank, view, view);
        assert_eq!(out.len(), 1);
        let c = out[0].corners;
        // in the z = 0 plane (facing a camera on +z), 6 wide and high, around the particle
        assert!(c.iter().all(|v| v.z.abs() < 1e-4));
        let xs: Vec<f32> = c.iter().map(|v| v.x).collect();
        let w = xs.iter().cloned().fold(f32::MIN, f32::max) - xs.iter().cloned().fold(f32::MAX, f32::min);
        assert!((w - 6.0).abs() < 1e-4, "{c:?}");
        assert_eq!(out[0].blend, Blend::Alpha);
        assert!(out[0].image.is_none());
    }
}
