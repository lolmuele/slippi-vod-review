//! Simple meshes of our own for the fighter extras (plan step 6.6): the shield bubble and the
//! respawn platform. Made once, then moved, sized and coloured each frame with [`placed`] (the
//! vertex count never changes, so a renderer only updates its vertices).

use crate::model::{Cull, Material, WorldMesh, rmode};
use glam::{Mat4, Vec3};

fn mesh(pos: Vec<f32>, nrm: Vec<f32>, indices: Vec<u32>, cull: Cull, translucent: bool) -> WorldMesh {
    let n = pos.len() / 3;
    let material = Material {
        ambient: [1.0; 4],
        render_mode: rmode::VERTEX,
        ..Material::plain()
    };
    WorldMesh {
        dobj: 0,
        joint: 0,
        origin: [0.0; 3],
        pos,
        nrm,
        clr: vec![1.0; n * 4],
        uv: vec![0.0; n * 2],
        uv1: vec![0.0; n * 2],
        indices,
        points: false,
        cull,
        material: if translucent {
            material.see_through()
        } else {
            material
        },
        billboard: None,
    }
}

/// A unit sphere around the origin (`rings` × `segments` quads), see-through, back faces
/// culled (front faces wind clockwise, as GX's do).
pub fn sphere(rings: u32, segments: u32) -> WorldMesh {
    let (rings, segments) = (rings.max(2), segments.max(3));
    let mut pos = Vec::new();
    for i in 0..=rings {
        let phi = std::f32::consts::PI * i as f32 / rings as f32;
        for j in 0..=segments {
            let theta = std::f32::consts::TAU * j as f32 / segments as f32;
            pos.extend([phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin()]);
        }
    }
    let row = segments + 1;
    let mut indices = Vec::new();
    for i in 0..rings {
        for j in 0..segments {
            let (a, b) = (i * row + j, (i + 1) * row + j);
            indices.extend([a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    let nrm = pos.clone();
    mesh(pos, nrm, indices, Cull::Back, true)
}

/// A flat round platform: a disc of radius 1 on top (y = 0) with a rim down to y = −1, opaque.
pub fn platform(segments: u32) -> WorldMesh {
    let segments = segments.max(3);
    let (mut pos, mut nrm, mut indices) = (vec![0.0, 0.0, 0.0], vec![0.0, 1.0, 0.0], Vec::new());
    for j in 0..=segments {
        let t = std::f32::consts::TAU * j as f32 / segments as f32;
        let (x, z) = (t.cos(), t.sin());
        // top rim, then the side's top and bottom
        pos.extend([x, 0.0, z, x, 0.0, z, x * 0.8, -1.0, z * 0.8]);
        nrm.extend([0.0, 1.0, 0.0, x, 0.0, z, x, 0.0, z]);
    }
    for j in 0..segments {
        let (k, n) = (1 + 3 * j, 1 + 3 * (j + 1));
        indices.extend([0, k, n]);
        indices.extend([k + 1, k + 2, n + 1, n + 1, k + 2, n + 2]);
    }
    mesh(pos, nrm, indices, Cull::None, false)
}

/// `m` moved by `to` (positions; normals turned by its rotation) and coloured `rgba`.
pub fn placed(m: &WorldMesh, to: Mat4, rgba: [f32; 4]) -> WorldMesh {
    let mut out = m.clone();
    for p in out.pos.as_chunks_mut::<3>().0 {
        *p = to.transform_point3(Vec3::from_array(*p)).to_array();
    }
    for n in out.nrm.as_chunks_mut::<3>().0 {
        *n = to
            .transform_vector3(Vec3::from_array(*n))
            .normalize_or(Vec3::Z)
            .to_array();
    }
    for c in out.clr.as_chunks_mut::<4>().0 {
        *c = rgba;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vertex(m: &WorldMesh, i: u32) -> Vec3 {
        let i = i as usize * 3;
        Vec3::new(m.pos[i], m.pos[i + 1], m.pos[i + 2])
    }

    #[test]
    fn sphere_faces_wind_clockwise_from_outside() {
        let m = sphere(8, 12);
        assert!(m.indices.iter().all(|&i| (i as usize) < m.pos.len() / 3));
        let mut checked = 0;
        for t in m.indices.as_chunks::<3>().0 {
            let (a, b, c) = (vertex(&m, t[0]), vertex(&m, t[1]), vertex(&m, t[2]));
            let n = (b - a).cross(c - a);
            if n.length() < 1e-6 {
                continue; // the poles' squashed triangles
            }
            // counter-clockwise would point the right-hand normal outwards
            assert!(n.dot(a + b + c) < 0.0, "{t:?}");
            checked += 1;
        }
        assert!(checked > 100);
        for p in m.pos.as_chunks::<3>().0 {
            assert!((Vec3::from_array(*p).length() - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn platform_is_a_closed_disc() {
        let m = platform(16);
        assert!(m.indices.iter().all(|&i| (i as usize) < m.pos.len() / 3));
        assert_eq!(m.indices.len(), 16 * 9);
        assert_eq!(m.material.pass, crate::model::Pass::Opaque);
    }

    #[test]
    fn placing_moves_scales_and_colours() {
        let m = sphere(4, 4);
        let p = placed(
            &m,
            Mat4::from_translation(Vec3::new(10.0, 5.0, 0.0)) * Mat4::from_scale(Vec3::splat(3.0)),
            [0.1, 0.2, 0.3, 0.4],
        );
        assert_eq!(p.pos.len(), m.pos.len());
        let top = Vec3::from_slice(&p.pos[0..3]);
        assert!((top - Vec3::new(10.0, 8.0, 0.0)).length() < 1e-5);
        assert!((Vec3::from_slice(&p.nrm[0..3]).length() - 1.0).abs() < 1e-5);
        assert_eq!(&p.clr[4..8], &[0.1, 0.2, 0.3, 0.4]);
    }
}
