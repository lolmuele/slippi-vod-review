//! The game's effect files (plan step 6.6, effects): `EfCoData.dat` (the effects every fighter
//! shares) and the fighters' own (`EfFxData.dat`, …).
//!
//! An effect file's root (`effCommonDataTable` in `EfCoData.dat`) is HSDLib's `SBM_EffectTable`:
//! a particle bank at +0x00, a texture bank at +0x04 and, from +0x08, the effect models, 0x14
//! bytes each (`SBM_EffectModel`: frame count, root joint, AnimJoint, MatAnimJoint,
//! ShapeAnimJoint). Layouts from HSDLib (MIT); nothing of the game is in this crate, every effect
//! is read from the user's disc at run time.
//!
//! Which effect the game plays on which occasion, where and how it is placed is game logic; what
//! this module knows of it, and where that knowledge comes from, is in [`dispatch`] (the effects
//! the fighters' scripts start), [`events`], [`hits`] (where hits land and the sparks they
//! make), [`launch`], [`moves`] (the effects the special moves' code starts) and [`items`] (those
//! the items' code starts).

pub mod dispatch;
pub mod events;
pub mod hits;
pub mod items;
pub mod knock;
pub mod launch;
pub mod moves;

use crate::LoadError;
use crate::anim::{Srt, rest_pose, track};
use crate::hsd::aobj::{AObj, MatAnim, jtrack, load_anim_joint, load_mat_anim_joint};
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::{JObj, JointTree, PeDesc, jflag, load_joint};
use crate::iso::GameFiles;
use crate::material::{TexTable, animate, hidden_joints, tex_table, visibility};
use crate::model::{PreparedModel, Textures, WorldMesh};
use crate::pose::pose;
use crate::stage_scene::spline_point;
use glam::Mat4;
use std::collections::HashMap;

/// `SBM_EffectModel`'s size.
const MODEL_SIZE: u32 = 0x14;
/// Where the model table starts in `SBM_EffectTable`.
const MODELS_AT: u32 = 0x08;
/// More models than any effect file has: a table claiming more is damaged.
const MAX_MODELS: usize = 1024;

/// The pixel processing HSD gives a material without a PE description of its own
/// (`HSD_SetupPEMode` with no `HSD_PEDesc`): blended by its alpha (`SRCALPHA`, `INVSRCALPHA`)
/// only when its render mode says see-through (`RENDER_XLU`), else drawn opaque; depth-tested
/// (`LEQUAL`) and written unless the render mode says not to (`RENDER_NO_ZUPDATE`); a
/// see-through material that writes depth drops its fully transparent pixels (alpha > 0).
/// The reflector's hexagon is such an opaque mesh: drawn added, it came out a pale outline.
pub fn default_pe(render_mode: u32) -> PeDesc {
    use crate::model::rmode;
    let xlu = render_mode & rmode::XLU != 0;
    let z_update = render_mode & rmode::NO_ZUPDATE == 0;
    let cut = xlu && z_update;
    PeDesc {
        // colour update, depth test, depth update
        flags: 0x01 | 0x10 | if z_update { 0x20 } else { 0 },
        ref0: 0,
        ref1: 0,
        dest_alpha: 0,
        kind: u8::from(xlu),
        src: 4,
        dst: 5,
        logic_op: 0xF,
        z_comp: if render_mode & ZMODE_ALWAYS != 0 { 7 } else { 3 },
        alpha_comp0: if cut { 4 } else { 7 },
        alpha_op: 0,
        alpha_comp1: if cut { 4 } else { 7 },
    }
}

/// Whether a length has tenths as the game counts them (`(u32)(10 * frames) % 10 != 0`).
fn has_tenths(frames: f32) -> bool {
    !((10.0 * frames) as u32).is_multiple_of(10)
}

/// HSD render mode: depth test always passes (`RENDER_ZMODE_ALWAYS`).
const ZMODE_ALWAYS: u32 = 1 << 27;

/// One effect model: a joint tree with its animations, shown for `frames` frames.
#[derive(Clone, Debug)]
pub struct EffectModel {
    /// The model's index in its file's table.
    pub index: usize,
    /// How long the effect lives (the table's frame count).
    pub frames: f32,
    pub tree: JointTree,
    /// The AnimJoint, one entry per joint in preorder (empty: no animation).
    pub anims: Vec<Option<AObj>>,
    /// The MatAnimJoint, per joint one entry per DObj (empty: none).
    pub mat_anims: Vec<Vec<MatAnim>>,
    /// The particle generators its animation starts.
    pub emits: Vec<Emit>,
}

/// A particle generator an effect model's animation starts: a key of a joint's particle track
/// (`HSD_A_J_PTCL`, track type 0x28) whose value's bits are the bank (low 6) and the generator's
/// id (the rest). The game starts it on the joint when the animation reaches the key, and the
/// generator follows the joint (`efLib_Cb_DPtcl`, `efLib_SpawnParticleEffect`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Emit {
    pub joint: usize,
    /// The frame of the effect it starts on.
    pub frame: f32,
    pub id: u32,
    /// Whether the animation loops every `period` frames, starting it again each time.
    pub period: Option<f32>,
    /// The joint holds it instead of a mesh: it starts as the joint is first drawn, so it runs
    /// from the frame after, and stays where the joint was.
    pub still: bool,
}

/// The particle track's type.
pub(crate) const PTCL_TRACK: u8 = 0x28;

impl EffectModel {
    /// The generators started up to `age` frames after the effect started: each with the frame
    /// it started on.
    pub fn emitted(&self, age: f32) -> Vec<(f32, Emit)> {
        let mut out = Vec::new();
        for e in &self.emits {
            let mut at = e.frame;
            while at <= age && out.len() < 256 {
                out.push((at, *e));
                match e.period {
                    Some(p) if p >= 1.0 => at += p,
                    _ => break,
                }
            }
        }
        out
    }
}

/// The particle keys of an AnimJoint (per joint, in preorder).
fn emits(anims: &[Option<AObj>]) -> Vec<Emit> {
    let mut out = Vec::new();
    for (joint, a) in anims.iter().enumerate() {
        let Some(a) = a else { continue };
        let period = (a.looping() && a.end.is_finite() && a.end >= 1.0).then_some(a.end);
        for t in a.tracks.iter().filter(|t| t.kind == PTCL_TRACK) {
            for k in &t.keys {
                let bits = k.value.to_bits();
                out.push(Emit {
                    joint,
                    frame: (k.frame - t.start).max(0.0),
                    id: bits >> 6,
                    period,
                    still: false,
                });
            }
        }
    }
    out
}

/// The most particle references a joint's list is read for (more than any effect has).
const MAX_PARTICLE_REFS: usize = 16;

/// The generators a model's particle joints start (`JOBJ_PTCL`: the joint holds, in place of
/// its meshes, a list of particle references, bank in the low 6 bits and the generator's id
/// above). The game starts each once, on the joint, the first time the joint is drawn
/// (`HSD_JObjDisp`, `efLib_Cb_SPtcl`): when it is first not hidden.
fn static_emits(a: &Archive, tree: &JointTree, anims: &[Option<AObj>], frames: f32) -> Vec<Emit> {
    let mut out = Vec::new();
    // the first frame each joint shows (`None`: never within the effect's length)
    let last = (frames.ceil() as i32).clamp(1, 600);
    let mut first: Vec<Option<f32>> = vec![None; tree.joints.len()];
    for (j, jo) in tree.joints.iter().enumerate() {
        if jo.flags & jflag::PTCL == 0 {
            continue;
        }
        let mut refs = Vec::new();
        let mut node = a.ptr(jo.offset + 0x10).ok().flatten();
        while let Some(n) = node {
            if refs.len() >= MAX_PARTICLE_REFS {
                break;
            }
            let Ok(data) = a.u32(n + 4) else { break };
            refs.push(data);
            node = a.ptr(n).ok().flatten();
        }
        if refs.is_empty() {
            continue;
        }
        if first.iter().all(Option::is_none) {
            for t in 0..=last {
                let (_, hidden) = joint_values(tree, anims, t as f32);
                for (k, f) in first.iter_mut().enumerate() {
                    if f.is_none() && !hidden.get(k).copied().unwrap_or(false) {
                        *f = Some(t as f32);
                    }
                }
            }
        }
        let Some(frame) = first[j] else { continue };
        for data in refs {
            out.push(Emit {
                joint: j,
                frame,
                id: (data >> 6) & 0x00FF_FFFF,
                period: None,
                still: true,
            });
        }
    }
    out
}

/// An effect file read from the disc.
#[derive(Debug)]
pub struct EffectFile {
    pub archive: Archive,
    /// The model table; `None` where an entry has no joint tree or doesn't read.
    pub models: Vec<Option<EffectModel>>,
    /// The particle bank (HSDLib's `HSD_ParticleGroup`), if any.
    pub particles: Option<u32>,
    /// The particle texture bank (HSDLib's `HSD_TEXGraphicBank`), if any.
    pub textures: Option<u32>,
}

impl EffectFile {
    /// Read `name` (e.g. `EfCoData.dat`) from the disc.
    pub fn load(files: &mut GameFiles, name: &str) -> std::result::Result<EffectFile, LoadError> {
        let bytes = files.read(name).map_err(|e| LoadError::read(name, e))?;
        EffectFile::parse(&bytes).map_err(|source| LoadError::Damaged {
            file: name.to_owned(),
            source,
        })
    }

    /// Parse an effect file: its one root is the effect table (whatever its name; the common
    /// file names it `effCommonDataTable`, the fighters' files after the fighter).
    pub fn parse(bytes: &[u8]) -> Result<EffectFile> {
        let archive = Archive::parse(bytes)?;
        let root = archive
            .publics
            .iter()
            .find(|(n, _)| n.ends_with("DataTable"))
            .or_else(|| archive.publics.first())
            .map(|(_, o)| *o)
            .ok_or_else(|| HsdError::NotAnArchive("no effect table".into()))?;
        archive.bytes(root, MODELS_AT as usize)?;
        let particles = archive.ptr(root)?;
        let textures = archive.ptr(root + 4)?;
        let count = archive
            .extent(root)
            .saturating_sub(MODELS_AT as usize)
            .checked_div(MODEL_SIZE as usize)
            .unwrap_or(0);
        if count > MAX_MODELS {
            return Err(HsdError::Malformed(format!("{count} effect models")));
        }
        let mut models = Vec::with_capacity(count);
        for i in 0..count {
            let at = root + MODELS_AT + i as u32 * MODEL_SIZE;
            models.push(read_model(&archive, at, i).ok().flatten());
        }
        Ok(EffectFile {
            archive,
            models,
            particles,
            textures,
        })
    }
}

fn read_model(a: &Archive, at: u32, index: usize) -> Result<Option<EffectModel>> {
    a.bytes(at, MODEL_SIZE as usize)?;
    let Some(root) = a.ptr(at + 4)? else {
        return Ok(None);
    };
    let frames = a.f32(at)?;
    let mut tree = load_joint(a, root)?;
    let mut anims = match a.ptr(at + 8)? {
        Some(o) => load_anim_joint(a, o).unwrap_or_default(),
        None => Vec::new(),
    };
    // The game puts the root where the effect goes in place of the offset it is stored with, and
    // holds it there against its animation (`efLib_Create_Attach`).
    if let Some(j) = tree.joints.first_mut() {
        j.trans = [0.0; 3];
    }
    if let Some(Some(a)) = anims.first_mut() {
        a.tracks
            .retain(|t| !(track::TRA_X..=track::TRA_Z).contains(&t.kind));
    }
    let mat_anims = match a.ptr(at + 0x0c)? {
        Some(o) => load_mat_anim_joint(a, o).unwrap_or_default(),
        None => Vec::new(),
    };
    let frames = if frames.is_finite() { frames.max(0.0) } else { 0.0 };
    let mut all = emits(&anims);
    all.extend(static_emits(a, &tree, &anims, frames));
    Ok(Some(EffectModel {
        index,
        frames,
        tree,
        emits: all,
        anims,
        mat_anims,
    }))
}

/// An effect model's meshes decoded once, ready to pose at any age.
#[derive(Debug)]
pub struct PreparedEffect {
    pub model: EffectModel,
    pub prepared: PreparedModel,
    /// Per mesh: its joint and its DObj's place in the joint's list (to find its MatAnim).
    mesh_mat: Vec<Option<(usize, usize)>>,
    tables: HashMap<(usize, usize), Vec<TexTable>>,
}

/// An effect at one age: always the same meshes in the same order.
#[derive(Clone, Debug, Default)]
pub struct PosedEffect {
    pub meshes: Vec<WorldMesh>,
    /// Hidden by a joint visibility track.
    pub visible: Vec<bool>,
}

impl PreparedEffect {
    /// Decode `model`'s meshes (and its texture animations' images) into `textures`.
    pub fn new(a: &Archive, model: EffectModel, textures: &mut Textures) -> Result<PreparedEffect> {
        // (meshes of joints drawn hidden are kept: their visibility tracks show them)
        let prepared = PreparedModel::with_hidden(a, &model.tree, textures, &|_| true)?;
        let mesh_mat = prepared
            .meshes
            .iter()
            .map(|m| {
                let j = model.tree.joints.get(m.joint)?;
                let k = j.dobjs.iter().position(|&d| d == m.dobj)?;
                // (a copy has the materials of the joint it copies)
                Some((j.instance.map_or(m.joint, |i| i.source), k))
            })
            .collect();
        let mut tables = HashMap::new();
        for (j, list) in model.mat_anims.iter().enumerate() {
            for (k, ma) in list.iter().enumerate() {
                let t: Vec<TexTable> = ma.tex.iter().map(|t| tex_table(a, t, textures)).collect();
                if !t.is_empty() {
                    tables.insert((j, k), t);
                }
            }
        }
        Ok(PreparedEffect {
            model,
            prepared,
            mesh_mat,
            tables,
        })
    }

    /// Whether the effect is over at `age` frames after it started.
    pub fn ended(&self, age: f32) -> bool {
        age >= self.model.frames
    }

    /// How many frames the game keeps the effect when nothing ends it sooner (`efLib_Create`
    /// counts down the whole frames of its length); `None`: until the code that started it
    /// ends it (a length under one frame, as the reflector's).
    pub fn lifetime(&self) -> Option<i32> {
        let n = self.model.frames as i32;
        (n > 0).then_some(n)
    }

    /// Whether the game draws it over everything (its meshes without a PE description of their
    /// own skip the depth test): `efLib_Create` marks so every effect whose length has tenths
    /// (the reflector's 0.1, 12.1 and 20.1 frames), `RENDER_ZMODE_ALWAYS` on all its materials.
    pub fn over_everything(&self) -> bool {
        has_tenths(self.model.frames)
    }

    /// Its joints in the world `age` frames after it started, placed by `place`.
    pub fn joints(&self, age: f32, place: Mat4) -> Vec<Mat4> {
        let (srt, _) = joint_values(&self.model.tree, &self.model.anims, age.max(0.0));
        pose(&self.model.tree, &srt, place)
    }

    /// The effect `age` frames after it started, placed by `place`. Its animations play once
    /// from the start (their own loop flag decides whether they start over).
    pub fn pose(&self, age: f32, place: Mat4) -> PosedEffect {
        self.pose_with(age, place, &Changes::default())
    }

    /// [`PreparedEffect::pose`] with what code changes about its joints.
    pub fn pose_with(&self, age: f32, place: Mat4, changes: &Changes) -> PosedEffect {
        let t = age.max(0.0);
        let tree = &self.model.tree;
        let (mut srt, hidden) =
            joint_values_at(tree, &self.model.anims, &|j| (changes.clocks)(j).unwrap_or(t));
        for (j, s) in srt.iter_mut().enumerate() {
            (changes.joints)(j, s);
        }
        let world = pose(tree, &srt, place);
        let mut out = PosedEffect::default();
        for (i, mut m) in self
            .prepared
            .pose_with(tree, &srt, &world)
            .into_iter()
            .enumerate()
        {
            if let Some(Some((j, k))) = self.mesh_mat.get(i)
                && let Some(ma) = self.model.mat_anims.get(*j).and_then(|l| l.get(*k))
            {
                let tables = self.tables.get(&(*j, *k)).map_or(&[][..], Vec::as_slice);
                let t = (changes.materials)(*j).unwrap_or(t);
                m.material = animate(&m.material, ma, tables, t, false);
            }
            if self.over_everything() {
                m.material.render_mode |= ZMODE_ALWAYS;
            }
            let rm = m.material.render_mode;
            m.material.pe.get_or_insert_with(|| default_pe(rm));
            let shown = !hidden.get(m.joint).copied().unwrap_or(false);
            out.visible.push((changes.shown)(m.joint, shown));
            out.meshes.push(m);
        }
        out
    }
}

/// What code changes about a model's joints, by their number, on top of its animations.
pub struct Changes<'a> {
    /// Changes a joint's values.
    pub joints: &'a dyn Fn(usize, &mut Srt),
    /// Whether a joint's meshes show, given whether they do by the animation.
    pub shown: &'a dyn Fn(usize, bool) -> bool,
    /// The frame a joint's materials and textures are at, if not the model's.
    pub materials: &'a dyn Fn(usize) -> Option<f32>,
    /// The frame a joint's own animation is at, if not the model's.
    pub clocks: &'a dyn Fn(usize) -> Option<f32>,
}

impl Default for Changes<'_> {
    fn default() -> Self {
        Changes {
            joints: &|_, _| {},
            shown: &|_, shown| shown,
            materials: &|_| None,
            clocks: &|_| None,
        }
    }
}

/// Each joint's values at `t` (rotation, translation, scale) and whether it is hidden. As HSD
/// does it: a joint starts hidden when drawn so (`JOBJ_HIDDEN`); its branch visibility track
/// hides or shows it and everything under it, its node track only it, the tracks applied from
/// the root down (a joint's own tracks after its parents').
fn joint_values(tree: &JointTree, anims: &[Option<AObj>], t: f32) -> (Vec<Srt>, Vec<bool>) {
    joint_values_at(tree, anims, &|_| t)
}

/// [`joint_values`] with each joint at a frame of its own.
fn joint_values_at(
    tree: &JointTree,
    anims: &[Option<AObj>],
    t: &dyn Fn(usize) -> f32,
) -> (Vec<Srt>, Vec<bool>) {
    let mut srt = rest_pose(tree);
    let n = tree.joints.len();
    // each joint's own visibility values at `t` (shown?): node, branch
    let mut node: Vec<Option<bool>> = vec![None; n];
    let mut branch: Vec<Option<bool>> = vec![None; n];
    for (j, a) in anims.iter().enumerate().take(n) {
        let (Some(a), Some(s)) = (a, srt.get_mut(j)) else {
            continue;
        };
        let at = a.clock(t(j), false);
        for (kind, v) in a.values(at) {
            match kind {
                track::ROT_X..=track::ROT_Z => s.rot[usize::from(kind - track::ROT_X)] = v,
                track::TRA_X..=track::TRA_Z => s.trans[usize::from(kind - track::TRA_X)] = v,
                track::SCA_X..=track::SCA_Z => {
                    s.scale[usize::from(kind - track::SCA_X)] = if v.abs() < 1e-3 { 1e-3 } else { v };
                }
                // (its spline joint is beside it, at its parent's origin)
                jtrack::PATH => {
                    let on = |j: &&JObj| Some(j.offset) == a.object;
                    let spline = tree.joints.iter().find(on).and_then(|j| j.spline.as_ref());
                    if let Some(p) = spline.and_then(|c| spline_point(c, v)) {
                        s.trans = p.to_array();
                    }
                }
                _ => {}
            }
        }
        (node[j], branch[j]) = visibility(a, at);
    }
    let hidden = hidden_joints(tree, &node, &branch);
    (srt, hidden)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::Builder;

    #[test]
    fn an_empty_table_has_no_models() {
        let mut b = Builder::default();
        let root = b.alloc(0x08);
        b.public("effCommonDataTable", root);
        let f = EffectFile::parse(&b.build()).expect("parses");
        assert!(f.models.iter().all(Option::is_none));
        assert_eq!(f.particles, None);
    }

    #[test]
    fn a_joint_goes_along_its_path() {
        let joint = |index, offset| JObj {
            index,
            offset,
            ..JObj::default()
        };
        let mut line = joint(1, 0x80);
        line.spline = Some(crate::hsd::scene::Spline {
            n: 2,
            cv: vec![0.0, 0.0, 0.0, 10.0, 20.0, 0.0],
            total: 1.0,
            seg: vec![0.0, 1.0],
            ..Default::default()
        });
        let tree = JointTree {
            joints: vec![joint(0, 0x40), line],
            dobjs: Vec::new(),
        };
        let key = |frame, value| crate::anim::Key {
            frame,
            value,
            tan: 0.0,
            op: crate::anim::Op::Linear,
        };
        let along = AObj {
            flags: 0,
            end: 10.0,
            tracks: vec![crate::anim::Track {
                kind: jtrack::PATH,
                start: 0.0,
                keys: vec![key(0.0, 0.0), key(10.0, 1.0)],
            }],
            object: Some(0x80),
        };
        let (srt, _) = joint_values(&tree, &[Some(along), None], 5.0);
        assert!((glam::Vec3::from(srt[0].trans) - glam::Vec3::new(5.0, 10.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn garbage_never_panics() {
        let mut seed = 0x1234_5678_u64;
        for len in [0usize, 4, 0x20, 0x40, 0x100, 0x400] {
            for _ in 0..64 {
                let bytes: Vec<u8> = (0..len)
                    .map(|_| {
                        seed = seed
                            .wrapping_mul(6364136223846793005)
                            .wrapping_add(1442695040888963407);
                        (seed >> 33) as u8
                    })
                    .collect();
                let _ = EffectFile::parse(&bytes);
            }
        }
    }

    #[test]
    fn materials_without_a_pe_are_opaque_unless_see_through() {
        use crate::model::rmode;
        let opaque = default_pe(rmode::VERTEX);
        assert_eq!((opaque.kind, opaque.z_comp, opaque.alpha_comp0), (0, 3, 7));
        assert_ne!(opaque.flags & 0x20, 0, "writes depth");
        let xlu = default_pe(rmode::XLU | rmode::NO_ZUPDATE);
        assert_eq!((xlu.kind, xlu.src, xlu.dst, xlu.alpha_comp0), (1, 4, 5, 7));
        assert_eq!(xlu.flags & 0x20, 0, "no depth writes");
        let cut = default_pe(rmode::XLU);
        assert_eq!((cut.alpha_comp0, cut.alpha_comp1), (4, 4), "drops alpha 0");
        assert_eq!(default_pe(ZMODE_ALWAYS).z_comp, 7);
    }

    #[test]
    fn lengths_with_tenths_draw_over_everything() {
        assert!(has_tenths(0.1));
        assert!(has_tenths(12.1));
        assert!(has_tenths(20.1));
        assert!(!has_tenths(0.0));
        assert!(!has_tenths(30.0));
    }

    #[test]
    fn visibility_tracks_show_hidden_joints_as_hsd_does() {
        use crate::anim::{Key, Op, Track};
        use crate::hsd::aobj::jtrack;
        use crate::hsd::scene::JObj;
        let joint = |index: usize, parent: Option<usize>, flags: u32| JObj {
            offset: 0,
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
        };
        let show = |kind: u8, keys: &[(f32, f32)]| AObj {
            flags: 0,
            end: 40.0,
            tracks: vec![Track {
                kind,
                start: 0.0,
                keys: keys
                    .iter()
                    .map(|&(frame, value)| Key {
                        frame,
                        value,
                        tan: 0.0,
                        op: Op::Constant,
                    })
                    .collect(),
            }],
            object: None,
        };
        // root; a hidden joint whose branch track shows it from 10 to 20, with a hidden child;
        // a hidden joint without tracks; a joint whose node track hides it from 5
        let tree = JointTree {
            joints: vec![
                joint(0, None, 0),
                joint(1, Some(0), jflag::HIDDEN),
                joint(2, Some(1), jflag::HIDDEN),
                joint(3, Some(0), jflag::HIDDEN),
                joint(4, Some(0), 0),
            ],
            dobjs: Vec::new(),
        };
        let anims = vec![
            None,
            Some(show(jtrack::BRANCH, &[(0.0, 0.0), (10.0, 1.0), (20.0, 0.0)])),
            None,
            None,
            Some(show(jtrack::NODE, &[(0.0, 1.0), (5.0, 0.0)])),
        ];
        let hidden = |t: f32| joint_values(&tree, &anims, t).1;
        assert_eq!(hidden(2.0), vec![false, true, true, true, false]);
        assert_eq!(hidden(12.0), vec![false, false, false, true, true]);
        assert_eq!(hidden(25.0), vec![false, true, true, true, true]);
    }

    #[test]
    fn particle_keys_start_generators_on_their_joints() {
        use crate::anim::{Key, Op, Track};
        let key = |frame: f32, bank: u32, id: u32| Key {
            frame,
            value: f32::from_bits(id << 6 | bank),
            tan: 0.0,
            op: Op::Key,
        };
        let aobj = |flags, keys, start| AObj {
            flags,
            end: 20.0,
            tracks: vec![Track {
                kind: PTCL_TRACK,
                start,
                keys,
            }],
            object: None,
        };
        let anims = vec![
            None,
            Some(aobj(0, vec![key(0.0, 3, 3000), key(4.0, 0, 9)], 0.0)),
            Some(aobj(crate::hsd::aobj::AOBJ_LOOP, vec![key(0.0, 0, 7)], -2.0)),
        ];
        let e = emits(&anims);
        assert_eq!(e.len(), 3);
        assert_eq!((e[0].joint, e[0].frame, e[0].id), (1, 0.0, 3000));
        assert_eq!((e[1].frame, e[1].id), (4.0, 9));
        // a track starting at -2 reaches its key 2 frames in; a looping one starts it again
        assert_eq!((e[2].joint, e[2].frame, e[2].period), (2, 2.0, Some(20.0)));
        let model = EffectModel {
            index: 0,
            frames: 60.0,
            tree: JointTree {
                joints: Vec::new(),
                dobjs: Vec::new(),
            },
            anims: Vec::new(),
            mat_anims: Vec::new(),
            emits: e,
        };
        let at: Vec<f32> = model.emitted(45.0).iter().map(|(f, _)| *f).collect();
        assert_eq!(at, vec![0.0, 4.0, 2.0, 22.0, 42.0]);
    }

    #[test]
    fn a_model_without_a_tree_is_none_and_others_still_read() {
        let mut b = Builder::default();
        let root = b.alloc(0x08 + 2 * 0x14);
        b.public("effCommonDataTable", root);
        b.put_f32(root + 0x08, 10.0);
        let f = EffectFile::parse(&b.build()).expect("parses");
        assert_eq!(f.models.len(), 2);
        assert!(f.models.iter().all(Option::is_none));
    }
}
