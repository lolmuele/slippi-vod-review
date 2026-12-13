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
use crate::fighter::{FighterData, FighterModel, Visibility};
use crate::hsd::archive::Result;
use crate::hsd::scene::{JointTree, load_joint};
use crate::model::{PreparedModel, Textures, WorldMesh};
use crate::pose::pose;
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
            .map(|v| low_detail(&v))
            .unwrap_or_default();
        let prepared = PreparedModel::new(a, &tree, textures, &|d| !hidden.contains(&d))?;
        let mut srt = rest_pose(&tree);
        if let Some(root) = srt.first_mut() {
            *root = Srt {
                scale: [1.0; 3],
                rot: [0.0; 3],
                trans: [0.0; 3],
            };
        }
        Ok(Some(Accessory { tree, prepared, srt }))
    }

    /// The accessory's meshes on a fighter whose joints are posed as `joints` (none when the
    /// fighter's model doesn't have the joint it sits on).
    pub fn pose(&self, joints: &[Mat4]) -> Vec<WorldMesh> {
        let Some(&at) = joints.get(ATTACH_JOINT) else {
            return Vec::new();
        };
        self.prepared.pose(&self.tree, &pose(&self.tree, &self.srt, at))
    }
}

/// The meshes only the low-detail and metal models show. An accessory shows every option of its
/// high-detail groups: it has no parts that moves swap.
fn low_detail(v: &Visibility) -> HashSet<usize> {
    let set = |groups: &[Vec<Vec<u8>>]| -> HashSet<usize> {
        groups
            .iter()
            .flatten()
            .flatten()
            .map(|&d| usize::from(d))
            .collect()
    };
    let high = set(&v.high);
    (&set(&v.low) | &set(&v.metal))
        .difference(&high)
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fighter::FighterAssets;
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
        assert_eq!(low_detail(&v), HashSet::from([3, 4]));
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
