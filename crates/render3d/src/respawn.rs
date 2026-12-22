//! The platform a fighter comes back on: a model with an animation of its own in the fighters'
//! common file, `ftLoadCommonData` +0x20 (from the Melee decompilation, `ft_0D4D.c`; our own
//! code). It is as big as the fighter's attributes say and stays under its feet.

use crate::LoadError;
use crate::effects::{EffectModel, PosedEffect, PreparedEffect};
use crate::fighter::FighterAssets;
use crate::hsd::aobj::load_anim_joint;
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::load_joint;
use crate::iso::GameFiles;
use crate::model::{Textures, WorldMesh};
use crate::thrown::COMMON_FILE;
use glam::{Mat4, Vec3};

/// Where the common data names it, and the fighter's attribute of its size.
const PLATFORM: u32 = 0x20;
const SIZE: u16 = 0x160;

/// The platform's model, decoded once.
#[derive(Debug)]
pub struct Platform {
    model: PreparedEffect,
    pub textures: Textures,
}

impl Platform {
    pub fn load(files: &mut GameFiles) -> std::result::Result<Platform, LoadError> {
        let bytes = files
            .read(COMMON_FILE)
            .map_err(|e| LoadError::read(COMMON_FILE, e))?;
        Platform::parse(&bytes).map_err(|source| LoadError::Damaged {
            file: COMMON_FILE.to_owned(),
            source,
        })
    }

    fn parse(file: &[u8]) -> Result<Platform> {
        let a = Archive::parse(file)?;
        let missing = || HsdError::Malformed("no respawn platform".into());
        let root = a.public("ftLoadCommonData").ok_or_else(missing)?;
        let at = a.ptr(root.saturating_add(PLATFORM))?.ok_or_else(missing)?;
        let tree = load_joint(&a, a.ptr(at)?.ok_or_else(missing)?)?;
        let anims = match a.ptr(at.saturating_add(4))? {
            Some(anim) => load_anim_joint(&a, anim)?,
            None => Vec::new(),
        };
        let model = EffectModel {
            index: 0,
            // (until the fighter leaves it)
            frames: 0.0,
            tree,
            anims,
            mat_anims: Vec::new(),
            emits: Vec::new(),
        };
        let mut textures = Textures::default();
        let model = PreparedEffect::new(&a, model, &mut textures)?;
        Ok(Platform { model, textures })
    }

    /// The platform under fighter `f` at `feet`, `age` frames after it came back.
    pub fn pose(&self, f: &FighterAssets, feet: Vec3, age: f32) -> PosedEffect {
        let size = f.attribute(SIZE).filter(|s| *s > 0.0).unwrap_or(1.0);
        let to = Mat4::from_translation(feet) * Mat4::from_scale(Vec3::splat(size));
        self.model.pose(age, to)
    }

    /// Its meshes, for a renderer to set up.
    pub fn meshes(&self) -> Vec<WorldMesh> {
        self.model.pose(0.0, Mat4::IDENTITY).meshes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_one_is_an_error() {
        assert!(Platform::parse(&[]).is_err());
        let mut b = crate::hsd::archive::tests::Builder::default();
        let root = b.alloc(0x60);
        b.public("ftLoadCommonData", root);
        assert!(Platform::parse(&b.build()).is_err());
    }

    /// The real one from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn it_is_under_the_feet_when_available() {
        let Some(mut files) = GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let p = Platform::load(&mut files).unwrap();
        let fox = FighterAssets::load_costume(&mut files, "Fx", 0).unwrap();
        let feet = Vec3::new(10.0, 50.0, 0.0);
        let shown = p.pose(&fox, feet, 25.0);
        let points = shown.meshes.iter().flat_map(|m| m.pos.as_chunks::<3>().0);
        let points: Vec<Vec3> = points.map(|p| Vec3::from_array(*p)).collect();
        let low = points.iter().copied().reduce(Vec3::min).unwrap();
        let high = points.iter().copied().reduce(Vec3::max).unwrap();
        assert!(
            low.x < 5.0 && high.x > 15.0 && low.x > -10.0 && high.x < 30.0,
            "{low} {high}"
        );
        assert!(low.y < 50.0 && high.y < 60.0, "{low} {high}");
        // it moves
        let later = p.pose(&fox, feet, 40.0);
        assert!(
            shown
                .meshes
                .iter()
                .zip(&later.meshes)
                .any(|(a, b)| a.pos != b.pos)
        );
    }
}
