//! Meshes ready to draw: each PObj decoded and moved into world space by its joint's matrix (a
//! rigid mesh) or its envelopes' blended matrices (a skinned one), for a pose given as joint
//! world matrices (see [`crate::pose`]).
//!
//! The matrix rules are ported from melee-3d-viewer's `Skeleton` (`skeleton.ts`: `matrices`,
//! `setupNode`; MIT) in plain `f32`.

use crate::gx::dlist::{Mesh, decode_pobj};
use crate::hsd::archive::{Archive, Result};
use crate::hsd::scene::{JointTree, MObj, PObj, PObjKind, jflag};
use crate::pose::mtx34;
use glam::{Mat3, Mat4, Vec3};

/// HSD render-mode bit: the material is drawn see-through (after the opaque ones).
pub const RENDER_XLU: u32 = 1 << 30;

/// The material colours a mesh is drawn with until textures and TEV come in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub diffuse: [f32; 4],
    pub ambient: [f32; 4],
    pub alpha: f32,
    pub render_mode: u32,
    pub translucent: bool,
}

impl Material {
    fn of(m: Option<&MObj>) -> Material {
        match m {
            Some(m) => Material {
                diffuse: m.diffuse,
                ambient: m.ambient,
                alpha: m.alpha,
                render_mode: m.render_mode,
                translucent: m.render_mode & RENDER_XLU != 0 || m.alpha < 1.0,
            },
            None => Material {
                diffuse: [1.0; 4],
                ambient: [0.5, 0.5, 0.5, 1.0],
                alpha: 1.0,
                render_mode: 0,
                translucent: false,
            },
        }
    }
}

/// One PObj in world space.
#[derive(Clone, Debug)]
pub struct WorldMesh {
    /// The DObj it belongs to and the joint that DObj hangs off.
    pub dobj: usize,
    pub joint: usize,
    /// 3 per vertex, world space.
    pub pos: Vec<f32>,
    /// 3 per vertex, world space, unit length (`0, 0, 1` where the mesh has none).
    pub nrm: Vec<f32>,
    /// 4 per vertex.
    pub clr: Vec<f32>,
    /// 2 per vertex (TEX0).
    pub uv: Vec<f32>,
    pub indices: Vec<u32>,
    pub points: bool,
    /// Which faces GX culls: [`Cull`] from the PObj's flags. GX's front faces wind clockwise.
    pub cull: Cull,
    pub material: Material,
}

/// Face culling from a PObj's flags (bits 14 and 15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cull {
    None,
    Front,
    Back,
    Both,
}

impl Cull {
    pub fn of_pobj_flags(flags: u16) -> Cull {
        match flags & 0xc000 {
            0x4000 => Cull::Front,
            0x8000 => Cull::Back,
            0xc000 => Cull::Both,
            _ => Cull::None,
        }
    }
}

/// Every visible mesh of `tree` posed by `world` (one matrix per joint, as [`crate::pose`] makes
/// them). Hidden joints' meshes and shape-animation meshes (not drawn yet) are left out.
pub fn world_meshes(a: &Archive, tree: &JointTree, world: &[Mat4]) -> Result<Vec<WorldMesh>> {
    let by_offset = tree.index_by_offset();
    let mut out = Vec::new();
    for d in &tree.dobjs {
        let Some(j) = tree.joints.get(d.joint) else {
            continue;
        };
        if j.flags & jflag::HIDDEN != 0 {
            continue;
        }
        let material = Material::of(d.mobj.as_ref());
        for p in &d.pobjs {
            if p.kind == PObjKind::Shape {
                continue;
            }
            let mesh = decode_pobj(a, p)?;
            if mesh.indices.is_empty() {
                continue;
            }
            let mats = slot_matrices(tree, world, &by_offset, d.joint, p);
            let mut w = transform(mesh, &mats, d.index, d.joint, material);
            w.cull = Cull::of_pobj_flags(p.flags);
            out.push(w);
        }
    }
    Ok(out)
}

/// The matrices a PObj's vertices pick from by their matrix slot (`Mesh::mtx`).
fn slot_matrices(
    tree: &JointTree,
    world: &[Mat4],
    by_offset: &std::collections::HashMap<u32, usize>,
    joint: usize,
    p: &PObj,
) -> Vec<Mat4> {
    let w = |k: usize| world.get(k).copied().unwrap_or(Mat4::IDENTITY);
    let flags = |k: usize| tree.joints.get(k).map_or(0, |j| j.flags);
    let inv_bind = |k: usize| tree.joints.get(k).and_then(|j| j.inv_bind.as_ref()).map(mtx34);
    match p.kind {
        PObjKind::Envelope => {
            // a joint's skinning matrix: its world matrix times its inverse bind matrix
            let skin = |k: usize| match inv_bind(k) {
                Some(ib) => w(k) * ib,
                None => w(k),
            };
            let root_mesh = flags(joint) & jflag::SKELETON_ROOT != 0;
            let node = node_matrix(tree, world, joint);
            p.envelopes
                .iter()
                .map(|env| {
                    let joints: Vec<(usize, f32)> = env
                        .iter()
                        .map(|&(off, wt)| (by_offset.get(&off).copied().unwrap_or(0), wt))
                        .collect();
                    let m = match joints.as_slice() {
                        [(k, _)] if root_mesh => w(*k),
                        [(k, _)] => skin(*k),
                        _ => {
                            let mut sum = Mat4::ZERO;
                            for &(k, wt) in &joints {
                                sum += skin(k) * wt;
                            }
                            // (a blend of affine matrices: the last row stays 0 0 0 1)
                            sum.x_axis.w = 0.0;
                            sum.y_axis.w = 0.0;
                            sum.z_axis.w = 0.0;
                            sum.w_axis.w = 1.0;
                            sum
                        }
                    };
                    match node {
                        Some(n) => m * n,
                        None => m,
                    }
                })
                .collect()
        }
        _ => {
            // a rigid mesh: its joint's matrix; HSD's shared-vertex skin picks a second joint's by slot 1
            let mut v = vec![w(joint)];
            if let Some(&second) = p.skin_joint.as_ref().and_then(|o| by_offset.get(o)) {
                v.push(w(second));
            }
            v
        }
    }
}

/// An envelope mesh's node matrix, which carries its skinned vertices from the skeleton's bind
/// space to the joint it hangs off; `None` when the mesh's joint is the skeleton root or no
/// skeleton joint is above it.
fn node_matrix(tree: &JointTree, world: &[Mat4], joint: usize) -> Option<Mat4> {
    let flags = |k: usize| tree.joints.get(k).map_or(0, |j| j.flags);
    if flags(joint) & jflag::SKELETON_ROOT != 0 {
        return None;
    }
    let mut s = Some(joint);
    let mut guard = 0;
    while let Some(k) = s {
        if flags(k) & (jflag::SKELETON_ROOT | jflag::SKELETON) != 0 {
            break;
        }
        guard += 1;
        if guard > tree.joints.len() {
            return None;
        }
        s = tree.joints.get(k).and_then(|j| j.parent);
    }
    let s = s?;
    let w = |k: usize| world.get(k).copied().unwrap_or(Mat4::IDENTITY);
    let inv_bind = tree.joints.get(s).and_then(|j| j.inv_bind.as_ref()).map(mtx34);
    if s == joint {
        return Some(inv_bind.map_or(Mat4::IDENTITY, |ib| ib.inverse()));
    }
    let x = if flags(s) & jflag::SKELETON_ROOT != 0 {
        w(s)
    } else {
        w(s) * inv_bind.unwrap_or(Mat4::IDENTITY)
    };
    Some(x * w(joint).inverse())
}

fn transform(mesh: Mesh, mats: &[Mat4], dobj: usize, joint: usize, material: Material) -> WorldMesh {
    let normal_mats: Vec<Mat3> = mats
        .iter()
        .map(|m| Mat3::from_mat4(*m).inverse().transpose())
        .collect();
    let n = mesh.vertex_count();
    let mut pos = Vec::with_capacity(n * 3);
    let mut nrm = Vec::with_capacity(n * 3);
    for v in 0..n {
        // (a slot past the mesh's matrices takes the first, as melee-3d-viewer fills them)
        let slot = mesh.mtx.get(v).map_or(0, |&s| s.round().max(0.0) as usize);
        let slot = if slot < mats.len() { slot } else { 0 };
        let (m, nm) = match (mats.get(slot), normal_mats.get(slot)) {
            (Some(m), Some(nm)) => (*m, *nm),
            _ => (Mat4::IDENTITY, Mat3::IDENTITY),
        };
        let p = Vec3::from_slice(mesh.pos.get(v * 3..v * 3 + 3).unwrap_or(&[0.0; 3]));
        let q = Vec3::from_slice(mesh.nrm.get(v * 3..v * 3 + 3).unwrap_or(&[0.0, 0.0, 1.0]));
        pos.extend_from_slice(&m.transform_point3(p).to_array());
        let nn = (nm * q).normalize_or(Vec3::Z);
        nrm.extend_from_slice(&nn.to_array());
    }
    WorldMesh {
        dobj,
        joint,
        pos,
        nrm,
        clr: mesh.clr,
        uv: mesh.uv,
        indices: mesh.indices,
        points: mesh.points,
        cull: Cull::None,
        material,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::scene::{DObj, JObj, VtxAttr};

    fn joint(index: usize, parent: Option<usize>, flags: u32) -> JObj {
        JObj {
            offset: 0x100 + index as u32 * 0x40,
            index,
            parent,
            flags,
            rot: [0.0; 3],
            scale: [1.0; 3],
            trans: [0.0; 3],
            inv_bind: None,
            children: Vec::new(),
            dobjs: Vec::new(),
            spline: None,
            instance: None,
        }
    }

    fn pobj(kind: PObjKind) -> PObj {
        PObj {
            flags: 0,
            kind,
            attrs: Vec::<VtxAttr>::new(),
            dl_off: 0,
            dl_size: 0,
            envelopes: Vec::new(),
            skin_joint: None,
        }
    }

    #[test]
    fn rigid_mesh_takes_its_joint_and_second_joint() {
        let tree = JointTree {
            joints: vec![joint(0, None, 0), joint(1, Some(0), 0)],
            dobjs: Vec::<DObj>::new(),
        };
        let world = vec![Mat4::from_translation(Vec3::X), Mat4::from_translation(Vec3::Y)];
        let by = tree.index_by_offset();
        let mut p = pobj(PObjKind::Rigid);
        assert_eq!(slot_matrices(&tree, &world, &by, 0, &p), vec![world[0]]);
        p.skin_joint = Some(tree.joints[1].offset);
        assert_eq!(slot_matrices(&tree, &world, &by, 0, &p), world);
    }

    #[test]
    fn envelopes_blend_skinning_matrices() {
        let mut root = joint(0, None, jflag::SKELETON_ROOT);
        root.inv_bind = Some([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        let mut j1 = joint(1, Some(0), jflag::SKELETON);
        // bound at x = 2: inverse bind moves it back
        j1.inv_bind = Some([1.0, 0.0, 0.0, -2.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        let tree = JointTree {
            joints: vec![root, j1],
            dobjs: Vec::new(),
        };
        // j1 posed at x = 4, the root at 0
        let world = vec![Mat4::IDENTITY, Mat4::from_translation(Vec3::new(4.0, 0.0, 0.0))];
        let by = tree.index_by_offset();
        let mut p = pobj(PObjKind::Envelope);
        let (o0, o1) = (tree.joints[0].offset, tree.joints[1].offset);
        p.envelopes = vec![vec![(o1, 1.0)], vec![(o0, 0.5), (o1, 0.5)]];
        // the mesh hangs off the skeleton root: no node matrix, and a one-joint envelope is that
        // joint's world matrix alone (its vertices are in the joint's space)
        let m = slot_matrices(&tree, &world, &by, 0, &p);
        assert_eq!(m[0].transform_point3(Vec3::ZERO), Vec3::new(4.0, 0.0, 0.0));
        assert_eq!(m[1].transform_point3(Vec3::ZERO), Vec3::new(1.0, 0.0, 0.0));
        // off another joint: a one-joint envelope is skinned, then carried by the node matrix
        let m = slot_matrices(&tree, &world, &by, 1, &p);
        assert_eq!(m.len(), 2);
        assert!(m.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn transform_moves_points_and_normals_by_slot() {
        let mesh = Mesh {
            pos: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            nrm: vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
            clr: vec![1.0; 8],
            uv: vec![0.0; 4],
            mtx: vec![0.0, 1.0],
            indices: vec![0, 1, 0],
            ..Mesh::default()
        };
        let mats = [
            Mat4::from_translation(Vec3::new(0.0, 0.0, 5.0)),
            Mat4::from_scale(Vec3::new(1.0, 1.0, -3.0)),
        ];
        let w = transform(mesh, &mats, 0, 0, Material::of(None));
        assert_eq!(&w.pos, &[0.0, 0.0, 5.0, 1.0, 0.0, 0.0]);
        assert_eq!(&w.nrm, &[0.0, 0.0, 1.0, 0.0, 0.0, -1.0]);
    }

    #[test]
    fn cull_bits() {
        assert_eq!(Cull::of_pobj_flags(0x2000), Cull::None);
        assert_eq!(Cull::of_pobj_flags(0x4000), Cull::Front);
        assert_eq!(Cull::of_pobj_flags(0x8001), Cull::Back);
        assert_eq!(Cull::of_pobj_flags(0xc000), Cull::Both);
    }
}
