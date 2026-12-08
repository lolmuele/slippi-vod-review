//! A fighter's model file (`PlXxNr.dat` and its colour variants): one joint tree, the root
//! named `Ply<Name>5K_Share_joint`. Only the file layout is read here; which of its meshes the
//! game shows (high/low detail, hand and face variants) is in the fighter's data file and is not
//! read yet, so every mesh is drawn.

use crate::LoadError;
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::{JointTree, load_joint};
use crate::iso::GameFiles;
use crate::model::{Textures, WorldMesh, world_meshes};
use crate::pose::bind_pose;
use glam::Mat4;

#[derive(Clone, Debug)]
pub struct FighterModel {
    pub archive: Archive,
    /// The root's public name.
    pub root_name: String,
    pub tree: JointTree,
}

impl FighterModel {
    /// Read a model file (`"PlFxNr.dat"`); a missing file or one without a model root is an
    /// error naming it.
    pub fn load(files: &mut GameFiles, name: &str) -> std::result::Result<FighterModel, LoadError> {
        let bytes = files.read(name).map_err(|e| LoadError::read(name, e))?;
        FighterModel::parse(&bytes).map_err(|source| LoadError::Damaged {
            file: name.to_owned(),
            source,
        })
    }

    pub fn parse(file: &[u8]) -> Result<FighterModel> {
        let archive = Archive::parse(file)?;
        let (root_name, root) = archive
            .publics
            .iter()
            .find(|(n, _)| n.ends_with("_Share_joint"))
            .cloned()
            .ok_or_else(|| HsdError::NotAnArchive("not a fighter model (no *_Share_joint)".into()))?;
        let tree = load_joint(&archive, root)?;
        Ok(FighterModel {
            archive,
            root_name,
            tree,
        })
    }

    /// Every mesh in the bind pose, placed by `place`, and the textures they use.
    pub fn bind_meshes(&self, place: Mat4) -> Result<(Vec<WorldMesh>, Textures)> {
        let mut textures = Textures::default();
        let world = bind_pose(&self.tree, place);
        let meshes = world_meshes(&self.archive, &self.tree, &world, &mut textures)?;
        Ok((meshes, textures))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::Builder;

    #[test]
    fn finds_the_model_root() {
        let mut b = Builder::default();
        let j = b.alloc(0x40);
        b.public("PlyTest5K_Share_matanim_joint", j);
        assert!(FighterModel::parse(&b.build()).is_err());
        b.public("PlyTest5K_Share_joint", j);
        let m = FighterModel::parse(&b.build()).unwrap();
        assert_eq!(m.root_name, "PlyTest5K_Share_joint");
        assert_eq!(m.tree.joints.len(), 1);
    }

    /// Real fighter models from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn real_fighters_when_available() {
        let Some(mut files) = GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        for name in ["PlFxNr.dat", "PlMrNr.dat", "PlPpNr.dat", "PlKbNr.dat"] {
            let m = FighterModel::load(&mut files, name).unwrap();
            let (meshes, tex) = m.bind_meshes(Mat4::IDENTITY).unwrap();
            let skinned = m
                .tree
                .dobjs
                .iter()
                .flat_map(|d| &d.pobjs)
                .filter(|p| !p.envelopes.is_empty())
                .count();
            assert!(meshes.iter().all(|w| w.pos.iter().all(|v| v.is_finite())));
            eprintln!(
                "{name}: {} joints, {} meshes ({skinned} skinned PObjs), {} textures",
                m.tree.joints.len(),
                meshes.len(),
                tex.images.len()
            );
            assert!(m.tree.joints.len() > 20 && !meshes.is_empty());
        }
    }
}
