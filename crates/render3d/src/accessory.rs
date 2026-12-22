//! Costume accessories that are models of their own: Jigglypuff's flower and hats.
//!
//! Every Jigglypuff costume but the default has a second joint tree in its model file, under the
//! public name `PlyPurin<Colour>Hat_TopN_joint`. The game (from the Melee decompilation,
//! `ftPurin/ftpurin.c`; our own code) draws it with the fighter, its root sitting exactly on the
//! fighter's joint 6: the root's own translation, rotation and scale aren't used. Which of its
//! meshes are the high-detail ones is in the data file (`ftData` +0x48, second entry), in the
//! same kind of table as the fighter's own.
//!
//! Other fighters' accessories are meshes of the fighter's model, picked by costume
//! ([`crate::fighter::starting_parts`]).

use crate::anim::{Srt, rest_pose};
use crate::costume::costume_code;
use crate::fighter::{FighterData, FighterModel};
use crate::hsd::archive::{Archive, Result};
use crate::hsd::scene::{JointTree, load_joint};
use crate::model::{PreparedModel, Textures, WorldMesh};
use crate::pose::pose;
use crate::sway::{Chains, Sway};
use glam::Mat4;
use std::collections::HashSet;

/// Jigglypuff's file code.
const JIGGLYPUFF: &str = "Pr";

/// The joint of the fighter the accessory sits on.
const ATTACH_JOINT: usize = 6;

/// An accessory, decoded once for posing. Its textures are in the fighter's [`Textures`].
#[derive(Clone, Debug)]
pub struct Accessory {
    tree: JointTree,
    prepared: PreparedModel,
    /// The joints' values: the file's, the root's replaced by none.
    srt: Vec<Srt>,
    /// What of it swings.
    pub(crate) chains: Chains,
}

/// Something worn with parts that swing: what [`Chains`] needs to know of it on one frame.
pub struct Worn<'a> {
    pub tree: &'a JointTree,
    pub chains: &'a Chains,
    /// Its joints without the swinging, and where that puts them.
    pub joints: Vec<Srt>,
    pub world: Vec<Mat4>,
}

/// The chains of Jigglypuff's costumes: the ends of the headband of the third and the fourth, in
/// `ftData` +0x2C's list after the one its count has (`ftCo_8009DC54`).
fn ribbons(costume: u8) -> std::ops::Range<u32> {
    match costume {
        2 => 1..3,
        3 => 3..5,
        _ => 0..0,
    }
}

/// The public name of the accessory fighter `code` wears in costume `costume`, if it has one.
fn public_name(code: &str, costume: u8) -> Option<String> {
    if code != JIGGLYPUFF {
        return None;
    }
    match costume_code(code, costume) {
        "Nr" => None,
        colour => Some(format!("PlyPurin{colour}Hat_TopN_joint")),
    }
}

impl Accessory {
    /// The accessory of fighter `code` in costume `costume`, from that costume's model file;
    /// `None` when it has none (or a modded file leaves it out).
    pub fn load(
        model: &FighterModel,
        data: &FighterData,
        code: &str,
        costume: u8,
        textures: &mut Textures,
    ) -> Result<Option<Accessory>> {
        let Some(name) = public_name(code, costume) else {
            return Ok(None);
        };
        let a = &model.archive;
        let Some(&(_, root)) = a.publics.iter().find(|(n, _)| *n == name) else {
            return Ok(None);
        };
        let tree = load_joint(a, root)?;
        let hidden = data
            .accessory_visibility(usize::from(costume))?
            .map(|v| v.never_shown())
            .unwrap_or_default();
        let mut out = Accessory::new(a, tree, &hidden, textures)?;
        if let Some(at) = data.archive.ptr(data.root() + 0x2c)? {
            let own = |j| Some(j);
            out.chains = Chains::worn(&data.archive, at, ribbons(costume), &out.tree, &own);
        }
        Ok(Some(out))
    }

    /// The model `tree` of `a` as an accessory, without the DObjs `hidden`.
    pub(crate) fn new(
        a: &Archive,
        tree: JointTree,
        hidden: &HashSet<usize>,
        textures: &mut Textures,
    ) -> Result<Accessory> {
        let prepared = PreparedModel::new(a, &tree, textures, &|d| !hidden.contains(&d))?;
        let mut srt = rest_pose(&tree);
        if let Some(root) = srt.first_mut() {
            *root = Srt {
                scale: [1.0; 3],
                rot: [0.0; 3],
                trans: [0.0; 3],
            };
        }
        Ok(Accessory {
            tree,
            prepared,
            srt,
            chains: Chains::default(),
        })
    }

    /// How it is on a fighter whose joints are posed as `joints` (`None` when the fighter's
    /// model doesn't have the joint it sits on).
    pub fn worn(&self, joints: &[Mat4]) -> Option<Worn<'_>> {
        Some(Worn {
            tree: &self.tree,
            chains: &self.chains,
            joints: self.srt.clone(),
            world: pose(&self.tree, &self.srt, *joints.get(ATTACH_JOINT)?),
        })
    }

    /// The accessory's meshes on a fighter whose joints are posed as `joints`, its chains
    /// swinging as `sway` says; none when the fighter's model doesn't have the joint.
    pub fn pose(&self, joints: &[Mat4], sway: Option<&Sway>) -> Vec<WorldMesh> {
        let at = joints.get(ATTACH_JOINT);
        at.map_or_else(Vec::new, |at| self.pose_at(*at, sway))
    }

    /// Its meshes with its root at `at`.
    pub(crate) fn pose_at(&self, at: Mat4, sway: Option<&Sway>) -> Vec<WorldMesh> {
        let mut srt = self.srt.clone();
        if let Some(s) = sway {
            self.chains.dress(s, &self.tree, &mut srt);
        }
        self.prepared.pose(&self.tree, &pose(&self.tree, &srt, at))
    }

    /// Its meshes with nothing in them, to keep the place of those that aren't shown.
    pub(crate) fn none(&self) -> Vec<WorldMesh> {
        self.prepared.meshes.iter().map(WorldMesh::empty).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fighter::FighterAssets;
    use crate::fighter::Visibility;
    use crate::iso::GameFiles;
    use crate::model::tflag;
    use glam::Vec3;

    #[test]
    fn only_coloured_jigglypuffs_have_one() {
        assert_eq!(public_name("Pr", 0), None);
        assert_eq!(public_name("Pr", 1).as_deref(), Some("PlyPurinReHat_TopN_joint"));
        assert_eq!(public_name("Pr", 4).as_deref(), Some("PlyPurinYeHat_TopN_joint"));
        // past the last costume: drawn as the default
        assert_eq!(public_name("Pr", 9), None);
        assert_eq!(public_name("Fx", 1), None);
    }

    #[test]
    fn hides_what_only_the_other_models_show() {
        let v = Visibility {
            high: vec![vec![vec![0], vec![1, 2]]],
            low: vec![vec![vec![2, 3]]],
            metal: vec![vec![vec![4]]],
        };
        assert_eq!(v.never_shown(), HashSet::from([3, 4]));
    }

    /// Jigglypuff's costumes from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn jigglypuffs_wear_theirs_when_available() {
        let Some(mut files) = GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        for c in 0..5u8 {
            let f = FighterAssets::load_costume(&mut files, "Pr", c).unwrap();
            assert_eq!(f.accessory.is_some(), c != 0, "costume {c}");
            let p = f.pose(14, 0.0, false, Mat4::IDENTITY);
            let worn = &p.meshes[p.body..];
            assert_eq!(worn.is_empty(), c == 0, "costume {c}");
            // the metal cap and headband (shown by reflection textures) stay hidden
            if c == 2 || c == 3 {
                let shiny = |t: &crate::model::TexUse| t.flags & tflag::COORD_MASK == tflag::COORD_REFLECTION;
                assert!(
                    !worn
                        .iter()
                        .any(|m| m.material.textures.iter().flatten().any(shiny))
                );
            }
            // it stays with the body when the fighter is moved
            let to = Vec3::new(30.0, -12.0, 0.0);
            let q = f.pose(14, 0.0, false, Mat4::from_translation(to));
            for (m, n) in worn.iter().zip(&q.meshes[q.body..]) {
                for (a, b) in m.pos.as_chunks::<3>().0.iter().zip(n.pos.as_chunks::<3>().0) {
                    assert!((Vec3::from(*a) + to).distance(Vec3::from(*b)) < 1e-3);
                }
            }
            eprintln!("costume {c}: {} accessory meshes", worn.len());
        }
    }
}
