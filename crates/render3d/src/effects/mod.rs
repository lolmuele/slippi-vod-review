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
//! the fighters' scripts start), [`events`] and [`states`].

pub mod dispatch;
pub mod events;
pub mod launch;
pub mod states;

use crate::LoadError;
use crate::anim::{Srt, rest_pose, track};
use crate::hsd::aobj::{AObj, MatAnim, load_anim_joint, load_mat_anim_joint};
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::{JointTree, PeDesc, load_joint};
use crate::iso::GameFiles;
use crate::material::{TexTable, animate, tex_table, visibility};
use crate::model::{PreparedModel, Textures, WorldMesh};
use crate::pose::pose;
use glam::Mat4;
use std::collections::HashMap;

/// `SBM_EffectModel`'s size.
const MODEL_SIZE: u32 = 0x14;
/// Where the model table starts in `SBM_EffectTable`.
const MODELS_AT: u32 = 0x08;
/// More models than any effect file has: a table claiming more is damaged.
const MAX_MODELS: usize = 1024;

/// How an effect mesh without a PE description of its own is blended: added to what is behind
/// it by its alpha (GX `BLEND`, `SRCALPHA`, `ONE`), depth-tested (`LEQUAL`) but not written. The
/// game's effects only ever brighten what is behind them: dark texels of the blast's dome, drawn
/// with ordinary alpha blending, cover the stage in grey, where the game shows the stage
/// (Dolphin, FD fixture frame 3300).
pub const ADDITIVE: PeDesc = PeDesc {
    flags: 0,
    ref0: 0,
    ref1: 0,
    dest_alpha: 0,
    kind: 1,
    src: 4,
    dst: 1,
    logic_op: 0,
    z_comp: 3,
    alpha_comp0: 7,
    alpha_op: 0,
    alpha_comp1: 7,
};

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
}

/// The particle track's type.
const PTCL_TRACK: u8 = 0x28;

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
                });
            }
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
    let tree = load_joint(a, root)?;
    let anims = match a.ptr(at + 8)? {
        Some(o) => load_anim_joint(a, o).unwrap_or_default(),
        None => Vec::new(),
    };
    let mat_anims = match a.ptr(at + 0x0c)? {
        Some(o) => load_mat_anim_joint(a, o).unwrap_or_default(),
        None => Vec::new(),
    };
    Ok(Some(EffectModel {
        index,
        frames: if frames.is_finite() { frames.max(0.0) } else { 0.0 },
        tree,
        emits: emits(&anims),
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
        let prepared = PreparedModel::new(a, &model.tree, textures, &|_| true)?;
        let mesh_mat = prepared
            .meshes
            .iter()
            .map(|m| {
                let j = model.tree.joints.get(m.joint)?;
                let k = j.dobjs.iter().position(|&d| d == m.dobj)?;
                Some((m.joint, k))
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

    /// Its joints in the world `age` frames after it started, placed by `place`.
    pub fn joints(&self, age: f32, place: Mat4) -> Vec<Mat4> {
        let (srt, _) = joint_values(&self.model.tree, &self.model.anims, age.max(0.0));
        pose(&self.model.tree, &srt, place)
    }

    /// The effect `age` frames after it started, placed by `place`. Its animations play once
    /// from the start (their own loop flag decides whether they start over).
    pub fn pose(&self, age: f32, place: Mat4) -> PosedEffect {
        let t = age.max(0.0);
        let (srt, hidden) = joint_values(&self.model.tree, &self.model.anims, t);
        let world = pose(&self.model.tree, &srt, place);
        let mut out = PosedEffect::default();
        for (i, mut m) in self
            .prepared
            .pose(&self.model.tree, &world)
            .into_iter()
            .enumerate()
        {
            if let Some(Some((j, k))) = self.mesh_mat.get(i)
                && let Some(ma) = self.model.mat_anims.get(*j).and_then(|l| l.get(*k))
            {
                let tables = self.tables.get(&(*j, *k)).map_or(&[][..], Vec::as_slice);
                m.material = animate(&m.material, ma, tables, t, false);
            }
            m.material.pe.get_or_insert(ADDITIVE);
            out.visible.push(!hidden.get(m.joint).copied().unwrap_or(false));
            out.meshes.push(m);
        }
        out
    }
}

/// Each joint's values at `t` (rotation, translation, scale) and whether a visibility track hides
/// it (a hidden branch hides its subtree).
fn joint_values(tree: &JointTree, anims: &[Option<AObj>], t: f32) -> (Vec<Srt>, Vec<bool>) {
    let mut srt = rest_pose(tree);
    let n = tree.joints.len();
    let (mut node, mut branch) = (vec![false; n], vec![false; n]);
    for (j, a) in anims.iter().enumerate().take(n) {
        let (Some(a), Some(s)) = (a, srt.get_mut(j)) else {
            continue;
        };
        let at = a.clock(t, false);
        for (kind, v) in a.values(at) {
            match kind {
                track::ROT_X..=track::ROT_Z => s.rot[usize::from(kind - track::ROT_X)] = v,
                track::TRA_X..=track::TRA_Z => s.trans[usize::from(kind - track::TRA_X)] = v,
                track::SCA_X..=track::SCA_Z => {
                    s.scale[usize::from(kind - track::SCA_X)] = if v.abs() < 1e-3 { 1e-3 } else { v };
                }
                _ => {}
            }
        }
        let (nd, br) = visibility(a, at);
        node[j] = nd.is_some_and(|v| !v);
        branch[j] = br.is_some_and(|v| !v);
    }
    let mut hidden = node;
    for j in 0..n {
        let parent_hidden = tree.joints[j]
            .parent
            .and_then(|p| branch.get(p).copied())
            .unwrap_or(false);
        if parent_hidden {
            branch[j] = true;
        }
        if branch[j] {
            hidden[j] = true;
        }
    }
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
