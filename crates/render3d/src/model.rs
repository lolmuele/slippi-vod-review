//! Meshes ready to draw: each PObj decoded and moved into world space by its joint's matrix (a
//! rigid mesh) or its envelopes' blended matrices (a skinned one), for a pose given as joint
//! world matrices (see [`crate::pose`]).
//!
//! The matrix rules are ported from melee-3d-viewer's `Skeleton` (`skeleton.ts`: `matrices`,
//! `setupNode`; MIT) in plain `f32`. The material a mesh is drawn with follows HSDLib's viewer
//! (`RenderJObj.SetupMObj`, `LiveTObj.MakeMatrix`; MIT): up to four textures, each with its
//! lightmap pass, colour and alpha operation, texture coordinate transform and own TEV stage.

use crate::anim::Srt;
use crate::billboard::Billboard;
use crate::gx::dlist::{Mesh, decode_pobj};
use crate::gx::texture::{Rgba, decode_image};
use crate::hsd::archive::{Archive, Result};
use crate::hsd::scene::{Image, JointTree, MObj, PObj, PObjKind, PeDesc, TObj, TevDesc, Tlut, jflag};
use crate::pose::mtx34;
use glam::{Mat3, Mat4, Vec2, Vec3};
use std::collections::HashMap;

/// HSD render-mode bits (`RENDER_MODE`, as HSDLib names them).
pub mod rmode {
    pub const CONSTANT: u32 = 1 << 0;
    pub const VERTEX: u32 = 1 << 1;
    pub const DIFFUSE: u32 = 1 << 2;
    pub const SPECULAR: u32 = 1 << 3;
    /// TEX0; TEX1..TEX3 follow.
    pub const TEX0: u32 = 1 << 4;
    /// Shadows fall on it.
    pub const SHADOW: u32 = 1 << 26;
    /// The depth test always passes.
    pub const Z_ALWAYS: u32 = 1 << 27;
    pub const NO_ZUPDATE: u32 = 1 << 29;
    pub const XLU: u32 = 1 << 30;
}

/// When a mesh is drawn: HSD draws everything in three passes, these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    Opaque,
    /// See-through, writing depth.
    Edge,
    /// See-through, not writing depth.
    Clear,
}

impl Pass {
    /// In the order they are drawn.
    pub const ALL: [Pass; 3] = [Pass::Opaque, Pass::Edge, Pass::Clear];

    /// The pass a DObj is drawn in, from its render mode as loaded.
    fn of(render_mode: u32) -> Pass {
        match (
            render_mode & rmode::XLU != 0,
            render_mode & rmode::NO_ZUPDATE != 0,
        ) {
            (false, _) => Pass::Opaque,
            (true, false) => Pass::Edge,
            (true, true) => Pass::Clear,
        }
    }
}

/// What part a mesh has in the look of what is outlined (Mr. Game & Watch and his props): slightly
/// larger shells are drawn under the body in the outline's colour, and once more after it into the
/// depth buffer only, so that nothing cuts into the outline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layer {
    #[default]
    Body,
    /// The shells in their colour ([`Material::tint`], whatever else colours the body), not
    /// writing depth.
    Outline,
    /// The shells' depth.
    OutlineDepth,
}

/// Textures a material can use at once.
pub const MAX_TEX: usize = 4;

/// What a mesh is drawn with: the MObj's colours, pixel processing and textures, and the flags
/// of the joint it hangs off. Material animation changes these from frame to frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub diffuse: [f32; 4],
    pub ambient: [f32; 4],
    pub specular: [f32; 4],
    pub alpha: f32,
    pub shininess: f32,
    pub render_mode: u32,
    /// When it is drawn (changing `render_mode` later doesn't change it, as in the game).
    pub pass: Pass,
    /// Drawn without the scene's fog.
    pub no_fog: bool,
    /// A flat colour over it: `[r, g, b, amount]`.
    pub tint: [f32; 4],
    /// The scene's mirror image is laid over it (Fountain of Dreams' water), after so much of it
    /// is mixed in.
    pub mirror: Option<f32>,
    /// Only shadows of what is higher than its joint (less this) fall on it (`None`: all).
    pub shadow_above: Option<f32>,
    /// Pokémon Stadium's big screen, whose picture is made while drawing (black without one).
    pub screen: bool,
    pub layer: Layer,
    pub pe: Option<PeDesc>,
    /// The PE alpha test references, 0..1 (animated).
    pub alpha_ref: [f32; 2],
    /// The MObj's first four TObjs, by position (a TObj that isn't drawn is `None`).
    pub textures: [Option<TexUse>; MAX_TEX],
}

impl Material {
    fn of(m: Option<&MObj>, textures: [Option<TexUse>; MAX_TEX]) -> Material {
        match m {
            Some(m) => Material {
                diffuse: m.diffuse,
                ambient: m.ambient,
                specular: m.specular,
                alpha: m.alpha,
                shininess: m.shininess,
                render_mode: m.render_mode,
                pass: Pass::of(m.render_mode),
                no_fog: false,
                tint: [0.0; 4],
                mirror: None,
                shadow_above: None,
                screen: false,
                layer: Layer::Body,
                pe: m.pe,
                alpha_ref: m.pe.map_or([0.0; 2], |p| {
                    [f32::from(p.ref0) / 255.0, f32::from(p.ref1) / 255.0]
                }),
                textures,
            },
            None => Material::plain(),
        }
    }

    /// Colour it as Mr. Game & Watch and his props are: `body` as its own, `outline` over the
    /// shells.
    pub fn paint(&mut self, (body, outline): ([f32; 4], [f32; 4])) {
        self.diffuse = body;
        if self.layer == Layer::Outline {
            self.tint = outline;
        }
    }

    /// A lit white material without textures.
    pub fn plain() -> Material {
        Material {
            diffuse: [1.0; 4],
            ambient: [0.5, 0.5, 0.5, 1.0],
            specular: [0.0, 0.0, 0.0, 1.0],
            alpha: 1.0,
            shininess: 1.0,
            render_mode: rmode::DIFFUSE,
            pass: Pass::Opaque,
            no_fog: false,
            tint: [0.0; 4],
            mirror: None,
            shadow_above: None,
            screen: false,
            layer: Layer::Body,
            pe: None,
            alpha_ref: [0.0; 2],
            textures: [None; MAX_TEX],
        }
    }

    /// The same, drawn see-through without depth writes.
    pub fn see_through(mut self) -> Material {
        self.render_mode |= rmode::XLU | rmode::NO_ZUPDATE;
        self.pass = Pass::Clear;
        self
    }
}

/// How a mesh uses one texture (one TObj).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TexUse {
    /// Index into [`Textures::images`] (texture animation can swap it).
    pub image: usize,
    /// The TObj's texture map id (texture animations find their TObj by it).
    pub id: u32,
    /// The TObj's flags: coordinate type (bits 0-3), lightmap passes (4-7), colour map
    /// (16-19), alpha map (20-23).
    pub flags: u32,
    /// GX texture coordinate source (4: TEX0, 5: TEX1, ...).
    pub src: u32,
    /// GX wrap modes, S and T: 0 clamp, 1 repeat, 2 mirror.
    pub wrap: [u32; 2],
    /// Linear magnification (else nearest).
    pub linear: bool,
    /// GX's minification filter (0 nearest, 1 linear, 2.. with the image's smaller levels).
    pub min_filter: u8,
    /// The blending factor (for the blend maps).
    pub blending: f32,
    pub repeat: [u8; 2],
    pub scale: [f32; 3],
    pub rotate: [f32; 3],
    pub translate: [f32; 3],
    pub tev: Option<TevDesc>,
}

impl TexUse {
    fn of(t: &TObj, image: usize) -> TexUse {
        TexUse {
            image,
            id: t.id,
            flags: t.flags,
            src: t.src,
            wrap: [t.wrap_s, t.wrap_t],
            linear: t.mag_filt == 1,
            // (HSD's default is both, with the levels blended)
            min_filter: t.lod.map_or(5, |(f, _)| f.min(5) as u8),
            blending: t.blending,
            repeat: [t.repeat_s, t.repeat_t],
            scale: t.scale,
            rotate: t.rotate,
            translate: t.translate,
            tev: t.tev,
        }
    }

    pub fn color_map(&self) -> u32 {
        tflag::color_map(self.flags)
    }

    pub fn alpha_map(&self) -> u32 {
        tflag::alpha_map(self.flags)
    }

    /// The texture coordinate transform: minus the translation (and, for a mirrored T, one more
    /// repeat), turned (X, then Y, then minus the Z rotation), then times repeat / scale.
    fn matrix4(&self) -> Mat4 {
        let k = |rep: u8, s: f32| {
            if s.abs() < f32::EPSILON {
                0.0
            } else {
                f32::from(rep) / s
            }
        };
        let (ks, kt) = (k(self.repeat[0], self.scale[0]), k(self.repeat[1], self.scale[1]));
        let mirror = if self.wrap[1] == 2 && kt != 0.0 {
            1.0 / kt
        } else {
            0.0
        };
        let [tx, ty, tz] = self.translate;
        let [rx, ry, rz] = self.rotate;
        let t = Mat4::from_translation(Vec3::new(-tx, -(ty + mirror), tz));
        let r = Mat4::from_rotation_z(-rz) * Mat4::from_rotation_y(ry) * Mat4::from_rotation_x(rx);
        let s = Mat4::from_scale(Vec3::new(ks, kt, self.scale[2]));
        let m = s * r * t;
        if m.is_finite() { m } else { Mat4::IDENTITY }
    }

    /// [`TexUse::matrix4`] for plane coordinates `(s, t, 1)`: GX hands the matrix `(s, t, 1, 1)`,
    /// so its Z column adds to the translation.
    pub fn matrix(&self) -> Mat3 {
        let m = self.matrix4();
        let (x, y, z) = (m.x_axis, m.y_axis, m.z_axis + m.w_axis);
        Mat3::from_cols(
            Vec3::new(x.x, x.y, 0.0),
            Vec3::new(y.x, y.y, 0.0),
            Vec3::new(z.x, z.y, 1.0),
        )
    }

    /// The scale and translation a highlight's coordinates take (HSD uses only these two).
    pub fn highlight(&self) -> [[f32; 2]; 2] {
        let m = self.matrix4();
        [[m.x_axis.x, m.w_axis.x], [m.x_axis.y, m.w_axis.y]]
    }

    /// `uv` through [`TexUse::matrix`].
    pub fn coord(&self, uv: [f32; 2]) -> [f32; 2] {
        self.matrix().transform_point2(Vec2::from(uv)).to_array()
    }
}

/// HSD TObj flag fields.
pub mod tflag {
    pub const COORD_MASK: u32 = 0xf;
    pub const COORD_UV: u32 = 0;
    pub const COORD_REFLECTION: u32 = 1;
    pub const COORD_HIGHLIGHT: u32 = 2;
    /// Bump and toon textures (not drawn).
    pub const COORD_TOON: u32 = 4;
    pub const BUMP: u32 = 1 << 24;
    pub const LIGHTMAP_DIFFUSE: u32 = 1 << 4;
    pub const LIGHTMAP_SPECULAR: u32 = 1 << 5;
    pub const LIGHTMAP_AMBIENT: u32 = 1 << 6;
    pub const LIGHTMAP_EXT: u32 = 1 << 7;
    pub fn color_map(flags: u32) -> u32 {
        (flags >> 16) & 0xf
    }
    pub fn alpha_map(flags: u32) -> u32 {
        (flags >> 20) & 0xf
    }
}

/// Decoded textures, each image and palette once.
#[derive(Clone, Debug, Default)]
pub struct Textures {
    pub images: Vec<Rgba>,
    /// By the archive it is in (where its bytes are in memory: they all stay loaded while one of
    /// these is filled) and the offsets of the picture and its palette there.
    by_key: HashMap<(usize, u32, Option<u32>), usize>,
}

impl Textures {
    /// The index of `img` (with its palette) in [`Textures::images`], decoding it the first time.
    pub fn image(&mut self, a: &Archive, img: &Image, tlut: Option<&Tlut>) -> Result<usize> {
        let key = (a.data().as_ptr().addr(), img.offset, tlut.map(|p| p.offset));
        if let Some(&i) = self.by_key.get(&key) {
            return Ok(i);
        }
        let rgba = decode_image(a, img, tlut)?;
        self.images.push(rgba);
        let i = self.images.len() - 1;
        self.by_key.insert(key, i);
        Ok(i)
    }

    fn get(&mut self, a: &Archive, t: &TObj) -> Result<usize> {
        self.image(a, &t.image, t.tlut.as_ref())
    }
}

/// A material's textures: its first four TObjs (an image that doesn't decode leaves its slot
/// empty).
fn tex_uses(a: &Archive, m: Option<&MObj>, textures: &mut Textures) -> [Option<TexUse>; MAX_TEX] {
    let mut out = [None; MAX_TEX];
    if let Some(m) = m {
        for (slot, t) in out.iter_mut().zip(&m.tobjs) {
            *slot = textures.get(a, t).ok().map(|i| TexUse::of(t, i));
        }
    }
    out
}

/// One PObj in world space.
#[derive(Clone, Debug)]
pub struct WorldMesh {
    /// The DObj it belongs to and the joint that DObj hangs off.
    pub dobj: usize,
    pub joint: usize,
    /// Where the joint is (GX works a specular light out once per joint, from there).
    pub origin: [f32; 3],
    /// 3 per vertex, world space.
    pub pos: Vec<f32>,
    /// 3 per vertex, world space, unit length (`0, 0, 1` where the mesh has none).
    pub nrm: Vec<f32>,
    /// 4 per vertex.
    pub clr: Vec<f32>,
    /// 2 per vertex: the mesh's TEX0 coordinates as stored (each texture's own transform is
    /// applied when drawing; zeros where the mesh has none).
    pub uv: Vec<f32>,
    /// 2 per vertex: TEX1, likewise.
    pub uv1: Vec<f32>,
    pub indices: Vec<u32>,
    pub points: bool,
    /// Which faces GX culls: [`Cull`] from the PObj's flags. GX's front faces wind clockwise.
    pub cull: Cull,
    pub material: Material,
    /// It turns to the camera when drawn.
    pub billboard: Option<Billboard>,
}

impl WorldMesh {
    /// `m` without its vertices: not drawn this time.
    pub fn empty(m: &PreparedMesh) -> WorldMesh {
        WorldMesh {
            dobj: m.dobj,
            joint: m.joint,
            origin: [0.0; 3],
            pos: Vec::new(),
            nrm: Vec::new(),
            clr: Vec::new(),
            uv: Vec::new(),
            uv1: Vec::new(),
            indices: Vec::new(),
            points: m.mesh.points,
            cull: m.cull,
            material: m.material,
            billboard: None,
        }
    }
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

/// One PObj decoded once (display list, material), to be posed again for every frame of an
/// animation.
#[derive(Clone, Debug)]
pub struct PreparedMesh {
    pub dobj: usize,
    /// The PObj's index in its DObj.
    pub pobj: usize,
    pub joint: usize,
    pub mesh: Mesh,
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
    /// Make the meshes `shell` picks an outline (see [`Layer`]): before the others in the
    /// outline's colour, and after them for depth.
    pub fn outline(&mut self, shell: &dyn Fn(&PreparedMesh) -> bool) {
        let (shells, body): (Vec<_>, Vec<_>) = std::mem::take(&mut self.meshes).into_iter().partition(shell);
        let layered = |layer: Layer| {
            shells.iter().cloned().map(move |mut m| {
                m.material.layer = layer;
                m
            })
        };
        self.meshes = layered(Layer::Outline)
            .chain(body)
            .chain(layered(Layer::OutlineDepth))
            .collect();
    }

    /// Decode every visible mesh of `tree` (see [`world_meshes`] for which are left out).
    pub fn new(
        a: &Archive,
        tree: &JointTree,
        textures: &mut Textures,
        show: &dyn Fn(usize) -> bool,
    ) -> Result<PreparedModel> {
        Self::decode(a, tree, textures, show, false)
    }

    /// Like [`PreparedModel::new`], with the meshes of hidden joints kept too: an animation's
    /// visibility track may show them (a stage's background phases). The caller decides what
    /// is shown, starting from [`jflag::HIDDEN`].
    pub fn with_hidden(
        a: &Archive,
        tree: &JointTree,
        textures: &mut Textures,
        show: &dyn Fn(usize) -> bool,
    ) -> Result<PreparedModel> {
        Self::decode(a, tree, textures, show, true)
    }

    fn decode(
        a: &Archive,
        tree: &JointTree,
        textures: &mut Textures,
        show: &dyn Fn(usize) -> bool,
        keep_hidden: bool,
    ) -> Result<PreparedModel> {
        let mut out = Vec::new();
        for d in &tree.dobjs {
            let Some(j) = tree.joints.get(d.joint) else {
                continue;
            };
            if (j.flags & jflag::HIDDEN != 0 && !keep_hidden) || !show(d.index) {
                continue;
            }
            let tex = tex_uses(a, d.mobj.as_ref(), textures);
            let material = Material::of(d.mobj.as_ref(), tex);
            for (pi, p) in d.pobjs.iter().enumerate() {
                if p.kind == PObjKind::Shape {
                    continue;
                }
                let mesh = decode_pobj(a, p)?;
                if mesh.indices.is_empty() {
                    continue;
                }
                out.push(PreparedMesh {
                    dobj: d.index,
                    pobj: pi,
                    joint: d.joint,
                    mesh,
                    cull: Cull::of_pobj_flags(p.flags),
                    material,
                });
            }
        }
        // what is drawn again through an instance joint, on the copies' joints: when the tree's
        // walk comes by the instance
        let mut copies = false;
        for copy in tree.joints.iter().filter(|j| !j.dobjs.is_empty()) {
            let Some(inst) = copy.instance else { continue };
            copies = true;
            let again: Vec<PreparedMesh> = out
                .iter()
                .filter(|m| m.joint == inst.source && copy.dobjs.contains(&m.dobj))
                .cloned()
                .collect();
            out.extend(again.into_iter().map(|m| PreparedMesh {
                joint: copy.index,
                ..m
            }));
        }
        if copies {
            let at = |j: usize| tree.joints.get(j).and_then(|j| j.instance);
            out.sort_by_key(|m| at(m.joint).map_or((m.joint, 0), |i| (i.joint, m.joint)));
        }
        Ok(PreparedModel {
            meshes: out,
            by_offset: tree.index_by_offset(),
        })
    }

    /// [`PreparedModel::pose`] with the joints' values `srt` that made `world`: camera-facing
    /// meshes turn with their joint's animated rotation.
    pub fn pose_with(&self, tree: &JointTree, srt: &[Srt], world: &[Mat4]) -> Vec<WorldMesh> {
        let mut out = self.pose(tree, world);
        for m in &mut out {
            if let (Some(b), Some(s)) = (&mut m.billboard, srt.get(m.joint)) {
                b.turn = s.rot[2];
            }
        }
        out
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
                if let Some(at) = world.get(m.joint) {
                    w.origin = at.w_axis.truncate().to_array();
                }
                if let (PObjKind::Rigid, Some(j), Some(at)) =
                    (&p.kind, tree.joints.get(m.joint), world.get(m.joint))
                {
                    w.billboard = Billboard::of(j, *at);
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
    let coords = |c: &Vec<f32>| {
        if c.len() == n * 2 {
            c.clone()
        } else {
            vec![0.0; n * 2]
        }
    };
    WorldMesh {
        dobj,
        joint,
        origin: [0.0; 3],
        pos,
        nrm,
        clr: mesh.clr.clone(),
        uv: coords(&mesh.uv),
        uv1: coords(&mesh.uv1),
        indices: mesh.indices.clone(),
        points: mesh.points,
        cull: Cull::None,
        material,
        billboard: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::scene::{DObj, JObj, VtxAttr};

    #[test]
    fn pictures_at_one_place_in_two_files_are_two() {
        let file = |v: u8| {
            let mut b = crate::hsd::archive::tests::Builder::default();
            let at = b.alloc(32);
            b.put_bytes(at, &[v; 32]);
            (Archive::parse(&b.build()).unwrap(), at)
        };
        let ((a, at), (b, same)) = (file(10), file(200));
        assert_eq!(at, same);
        let img = Image {
            offset: 0,
            data_off: at,
            width: 8,
            height: 4,
            format: 1,
            mipmap: false,
            min_lod: 0.0,
            max_lod: 0.0,
        };
        let mut t = Textures::default();
        assert_eq!(t.image(&a, &img, None).unwrap(), 0);
        assert_eq!(t.image(&b, &img, None).unwrap(), 1);
        assert_eq!(t.image(&a, &img, None).unwrap(), 0);
        assert_eq!(t.images[1].pixels[0], 200);
    }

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
        let w = transform(&mesh, &mats, 0, 0, Material::plain());
        assert_eq!(&w.pos, &[0.0, 0.0, 5.0, 1.0, 0.0, 0.0]);
        assert_eq!(&w.nrm, &[0.0, 0.0, 1.0, 0.0, 0.0, -1.0]);
    }

    #[test]
    fn tex_coord_transform() {
        let mut t = TObj {
            id: 0,
            src: 4,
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
        assert_eq!(TexUse::of(&t, 0).coord([0.75, 1.0]), [2.0, 0.5]);
        t.wrap_t = 2; // mirrored: one repeat (1 / 0.5 = 2) further
        assert_eq!(TexUse::of(&t, 0).coord([0.75, 1.0]), [2.0, -0.5]);
        t.scale = [0.0, 0.0, 1.0];
        assert_eq!(TexUse::of(&t, 0).coord([0.75, 1.0]), [0.0, 0.0]);
    }

    #[test]
    fn cull_bits() {
        assert_eq!(Cull::of_pobj_flags(0x2000), Cull::None);
        assert_eq!(Cull::of_pobj_flags(0x4000), Cull::Front);
        assert_eq!(Cull::of_pobj_flags(0x8001), Cull::Back);
        assert_eq!(Cull::of_pobj_flags(0xc000), Cull::Both);
    }

    #[test]
    fn an_outline_is_drawn_round_the_body() {
        let mesh = |dobj| PreparedMesh {
            dobj,
            pobj: 0,
            joint: 0,
            mesh: Mesh::default(),
            cull: Cull::None,
            material: Material::plain(),
        };
        let mut m = PreparedModel {
            meshes: vec![mesh(0), mesh(1), mesh(2)],
            ..Default::default()
        };
        m.outline(&|m| m.dobj == 1);
        let order: Vec<_> = m.meshes.iter().map(|m| (m.dobj, m.material.layer)).collect();
        assert_eq!(
            order,
            [
                (1, Layer::Outline),
                (0, Layer::Body),
                (2, Layer::Body),
                (1, Layer::OutlineDepth)
            ]
        );
    }
}
