//! Meshes ready to draw: each PObj decoded and moved into world space by its joint's matrix (a
//! rigid mesh) or its envelopes' blended matrices (a skinned one), for a pose given as joint
//! world matrices (see [`crate::pose`]).
//!
//! The matrix rules are ported from melee-3d-viewer's `Skeleton` (`skeleton.ts`: `matrices`,
//! `setupNode`; MIT) in plain `f32`.

use crate::gx::dlist::{Mesh, decode_pobj};
use crate::gx::texture::{Rgba, decode_image};
use crate::hsd::archive::{Archive, Result};
use crate::hsd::scene::{JointTree, MObj, PObj, PObjKind, TObj, jflag};
use crate::pose::mtx34;
use glam::{Mat3, Mat4, Vec3};
use std::collections::HashMap;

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
    /// 2 per vertex: the texture coordinates of [`WorldMesh::texture`], already through its
    /// TObj's transform (zeros without a texture).
    pub uv: Vec<f32>,
    /// The texture it is drawn with (its first colour-map TObj), if any.
    pub texture: Option<TexUse>,
    pub indices: Vec<u32>,
    pub points: bool,
    /// Which faces GX culls: [`Cull`] from the PObj's flags. GX's front faces wind clockwise.
    pub cull: Cull,
    pub material: Material,
}

/// How a mesh uses a texture (one TObj; multi-texturing and TEV come later).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TexUse {
    /// Index into [`Textures::images`].
    pub image: usize,
    /// GX wrap modes, S and T: 0 clamp, 1 repeat, 2 mirror.
    pub wrap: [u32; 2],
    /// Linear magnification (else nearest).
    pub linear: bool,
    /// HSD colour map: 3 blend, 4 modulate, 5 replace (others are drawn as modulate).
    pub color_map: u32,
    /// HSD alpha map (0: the texture's alpha is not used).
    pub alpha_map: u32,
    /// The TObj's blending factor (for the blend maps).
    pub blending: f32,
}

/// HSD TObj flag fields.
pub mod tflag {
    pub const COORD_MASK: u32 = 0xf;
    pub const COORD_UV: u32 = 0;
    pub fn color_map(flags: u32) -> u32 {
        (flags >> 16) & 0xf
    }
    pub fn alpha_map(flags: u32) -> u32 {
        (flags >> 20) & 0xf
    }
}

/// GX texture coordinate sources a TObj names: TEX0 and TEX1.
const GX_TG_TEX0: u32 = 4;
const GX_TG_TEX1: u32 = 5;

/// Decoded textures, each image and palette once.
#[derive(Clone, Debug, Default)]
pub struct Textures {
    pub images: Vec<Rgba>,
    by_key: HashMap<(u32, Option<u32>), usize>,
}

impl Textures {
    fn get(&mut self, a: &Archive, t: &TObj) -> Result<usize> {
        let key = (t.image.offset, t.tlut.map(|p| p.offset));
        if let Some(&i) = self.by_key.get(&key) {
            return Ok(i);
        }
        let img = decode_image(a, &t.image, t.tlut.as_ref())?;
        self.images.push(img);
        let i = self.images.len() - 1;
        self.by_key.insert(key, i);
        Ok(i)
    }
}

/// A TObj's texture coordinate transform, as HSDLib's `LiveTObj.MakeMatrix` (MIT) builds it:
/// minus the translation (and, for a mirrored T, one more repeat), then times repeat / scale.
/// (The rotation is left out: no stage TObj has one.)
pub fn tex_coord(t: &TObj, uv: [f32; 2]) -> [f32; 2] {
    let k = |rep: u8, s: f32| {
        if s.abs() < f32::EPSILON {
            0.0
        } else {
            f32::from(rep) / s
        }
    };
    let (ks, kt) = (k(t.repeat_s, t.scale[0]), k(t.repeat_t, t.scale[1]));
    let mirror = if t.wrap_t == 2 && kt != 0.0 { 1.0 / kt } else { 0.0 };
    [
        (uv[0] - t.translate[0]) * ks,
        (uv[1] - (t.translate[1] + mirror)) * kt,
    ]
}

/// The TObj a mesh is drawn with for now: the first colour map on TEX0 or TEX1 coordinates.
fn first_color_map(m: Option<&MObj>) -> Option<&TObj> {
    m?.tobjs.iter().find(|t| {
        t.flags & tflag::COORD_MASK == tflag::COORD_UV
            && tflag::color_map(t.flags) != 0
            && (t.src == GX_TG_TEX0 || t.src == GX_TG_TEX1)
    })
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
/// them). Hidden joints' meshes, DObjs `show` says no to (by DObj index) and shape-animation
/// meshes (not drawn yet) are left out. Textures are decoded into `textures` (shared between
/// calls, so a stage's parts share them).
pub fn world_meshes(
    a: &Archive,
    tree: &JointTree,
    world: &[Mat4],
    textures: &mut Textures,
    show: &dyn Fn(usize) -> bool,
) -> Result<Vec<WorldMesh>> {
    let prepared = PreparedModel::new(a, tree, textures, show)?;
    Ok(prepared.pose(tree, world))
}

/// One PObj decoded once (display list, texture coordinates, material), to be posed again for
/// every frame of an animation.
#[derive(Clone, Debug)]
pub struct PreparedMesh {
    pub dobj: usize,
    /// The PObj's index in its DObj.
    pub pobj: usize,
    pub joint: usize,
    pub mesh: Mesh,
    /// Texture coordinates through the TObj's transform (empty without a texture).
    pub uv: Vec<f32>,
    pub texture: Option<TexUse>,
    pub cull: Cull,
    pub material: Material,
}

/// A joint tree's visible meshes, decoded and ready to pose.
#[derive(Clone, Debug, Default)]
pub struct PreparedModel {
    pub meshes: Vec<PreparedMesh>,
    by_offset: HashMap<u32, usize>,
}

impl PreparedModel {
    /// Decode every visible mesh of `tree` (see [`world_meshes`] for which are left out).
    pub fn new(
        a: &Archive,
        tree: &JointTree,
        textures: &mut Textures,
        show: &dyn Fn(usize) -> bool,
    ) -> Result<PreparedModel> {
        let mut out = Vec::new();
        for d in &tree.dobjs {
            let Some(j) = tree.joints.get(d.joint) else {
                continue;
            };
            if j.flags & jflag::HIDDEN != 0 || !show(d.index) {
                continue;
            }
            let material = Material::of(d.mobj.as_ref());
            let tobj = first_color_map(d.mobj.as_ref());
            let texture = match tobj {
                Some(t) => Some(TexUse {
                    image: textures.get(a, t)?,
                    wrap: [t.wrap_s, t.wrap_t],
                    linear: t.mag_filt == 1,
                    color_map: tflag::color_map(t.flags),
                    alpha_map: tflag::alpha_map(t.flags),
                    blending: t.blending,
                }),
                None => None,
            };
            for (pi, p) in d.pobjs.iter().enumerate() {
                if p.kind == PObjKind::Shape {
                    continue;
                }
                let mesh = decode_pobj(a, p)?;
                if mesh.indices.is_empty() {
                    continue;
                }
                let uv: Vec<f32> = match tobj {
                    Some(t) => {
                        let src = if t.src == GX_TG_TEX1 { &mesh.uv1 } else { &mesh.uv };
                        src.as_chunks::<2>()
                            .0
                            .iter()
                            .flat_map(|&c| tex_coord(t, c))
                            .collect()
                    }
                    None => Vec::new(),
                };
                let textured = tobj.is_some() && uv.len() == mesh.vertex_count() * 2;
                out.push(PreparedMesh {
                    dobj: d.index,
                    pobj: pi,
                    joint: d.joint,
                    mesh,
                    uv: if textured { uv } else { Vec::new() },
                    texture: if textured { texture } else { None },
                    cull: Cull::of_pobj_flags(p.flags),
                    material,
                });
            }
        }
        Ok(PreparedModel {
            meshes: out,
            by_offset: tree.index_by_offset(),
        })
    }

    /// Every mesh in world space for the joint matrices `world` (of the same `tree`).
    pub fn pose(&self, tree: &JointTree, world: &[Mat4]) -> Vec<WorldMesh> {
        self.meshes
            .iter()
            .filter_map(|m| {
                let p = tree.dobjs.get(m.dobj)?.pobjs.get(m.pobj)?;
                let mats = slot_matrices(tree, world, &self.by_offset, m.joint, p);
                let mut w = transform(&m.mesh, &mats, m.dobj, m.joint, m.material);
                w.cull = m.cull;
                if m.texture.is_some() {
                    w.uv.clone_from(&m.uv);
                    w.texture = m.texture;
                }
                Some(w)
            })
            .collect()
    }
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

fn transform(mesh: &Mesh, mats: &[Mat4], dobj: usize, joint: usize, material: Material) -> WorldMesh {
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
        clr: mesh.clr.clone(),
        uv: vec![0.0; n * 2],
        texture: None,
        indices: mesh.indices.clone(),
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
        let w = transform(&mesh, &mats, 0, 0, Material::of(None));
        assert_eq!(&w.pos, &[0.0, 0.0, 5.0, 1.0, 0.0, 0.0]);
        assert_eq!(&w.nrm, &[0.0, 0.0, 1.0, 0.0, 0.0, -1.0]);
    }

    #[test]
    fn tex_coord_transform() {
        let mut t = TObj {
            id: 0,
            src: GX_TG_TEX0,
            flags: 4 << 16,
            rotate: [0.0; 3],
            scale: [0.5, 2.0, 1.0],
            translate: [0.25, 0.0, 0.0],
            wrap_s: 1,
            wrap_t: 1,
            repeat_s: 2,
            repeat_t: 1,
            blending: 1.0,
            mag_filt: 1,
            lod: None,
            image: crate::hsd::scene::Image {
                offset: 0,
                data_off: 0,
                width: 8,
                height: 8,
                format: 1,
                mipmap: false,
                min_lod: 0.0,
                max_lod: 0.0,
            },
            tlut: None,
            tev: None,
        };
        // u: (0.75 - 0.25) * 2 / 0.5 = 2; v: 1 * 1 / 2
        assert_eq!(tex_coord(&t, [0.75, 1.0]), [2.0, 0.5]);
        t.wrap_t = 2; // mirrored: one repeat (1 / 0.5 = 2) further
        assert_eq!(tex_coord(&t, [0.75, 1.0]), [2.0, -0.5]);
        t.scale = [0.0, 0.0, 1.0];
        assert_eq!(tex_coord(&t, [0.75, 1.0]), [0.0, 0.0]);
    }

    #[test]
    fn cull_bits() {
        assert_eq!(Cull::of_pobj_flags(0x2000), Cull::None);
        assert_eq!(Cull::of_pobj_flags(0x4000), Cull::Front);
        assert_eq!(Cull::of_pobj_flags(0x8001), Cull::Back);
        assert_eq!(Cull::of_pobj_flags(0xc000), Cull::Both);
    }
}
