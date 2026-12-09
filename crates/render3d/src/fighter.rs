//! A fighter's files: the model (`PlXxNr.dat` and its colour variants: one joint tree, the root
//! named `Ply<Name>5K_Share_joint`) and the data file (`PlXx.dat`, root `ftData<Name>`), whose
//! model lookup tables say which of the model's meshes are shown by default.
//!
//! The data file's layout and the meaning of its visibility tables follow HSDLib (MIT, Ploaj):
//! `SBM_FighterData` (+0x08 the model lookup tables), `SBM_PlayerModelLookupTables`,
//! `SBM_CostumeLookupTable`, `SBM_LookupTable`/`SBM_LookupEntry`, and the default state its viewer
//! sets in `ScriptRenderer.ResetModelState` (each high-detail group shows its first option and
//! hides the others; every low-detail mesh is hidden). melee-3d-viewer's handling is not used.

use crate::LoadError;
use crate::anim::{AnimationFile, Srt};
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::{JointTree, load_joint};
use crate::iso::GameFiles;
use crate::model::{PreparedModel, Textures, WorldMesh, world_meshes};
use crate::pose::{bind_pose, pose};
use glam::Mat4;
use std::collections::HashSet;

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

    /// Every mesh in the bind pose, placed by `place`, and the textures they use. Meshes whose
    /// DObj index is in `hidden` (see [`Visibility::hidden`]) are left out.
    pub fn bind_meshes(&self, place: Mat4, hidden: &HashSet<usize>) -> Result<(Vec<WorldMesh>, Textures)> {
        let mut textures = Textures::default();
        let world = bind_pose(&self.tree, place);
        let meshes = world_meshes(&self.archive, &self.tree, &world, &mut textures, &|d| {
            !hidden.contains(&d)
        })?;
        Ok((meshes, textures))
    }
}

impl FighterModel {
    /// The meshes not in `hidden`, decoded once for posing (textures into `textures`).
    pub fn prepare(&self, hidden: &HashSet<usize>, textures: &mut Textures) -> Result<PreparedModel> {
        PreparedModel::new(&self.archive, &self.tree, textures, &|d| !hidden.contains(&d))
    }

    /// The prepared meshes in the pose `srt` (from [`crate::anim::FigaTree::pose`]), placed by
    /// `place`.
    pub fn posed(&self, prepared: &PreparedModel, srt: &[Srt], place: Mat4) -> Vec<WorldMesh> {
        prepared.pose(&self.tree, &pose(&self.tree, srt, place))
    }
}

/// A fighter's data file (`PlFx.dat`), as far as the 3D view reads it.
#[derive(Clone, Debug)]
pub struct FighterData {
    pub archive: Archive,
    /// The root's public name (`ftDataFox`).
    pub root_name: String,
    root: u32,
}

/// One costume's mesh visibility tables (HSDLib's `SBM_CostumeLookupTable`). Each group is a
/// list of options, each option the DObj indices (preorder over the model's joints, each joint's
/// DObj list in order) it shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Visibility {
    /// High-detail groups (`HighPoly`): by default each shows its first option only.
    pub high: Vec<Vec<Vec<u8>>>,
    /// Low-detail groups (`LowPoly`): hidden by default.
    pub low: Vec<Vec<Vec<u8>>>,
}

impl Visibility {
    /// The DObjs hidden by default: HSDLib's `ResetModelState`, applied in the same order (a
    /// DObj named by more than one option ends up as the last one set it).
    pub fn hidden(&self) -> HashSet<usize> {
        let mut state: std::collections::HashMap<usize, bool> = std::collections::HashMap::new();
        for group in &self.high {
            for (i, option) in group.iter().enumerate() {
                for &d in option {
                    state.insert(usize::from(d), i == 0);
                }
            }
        }
        for group in &self.low {
            for option in group {
                for &d in option {
                    state.insert(usize::from(d), false);
                }
            }
        }
        state
            .into_iter()
            .filter(|&(_, shown)| !shown)
            .map(|(d, _)| d)
            .collect()
    }
}

/// Bytes per `SBM_CostumeLookupTable`, `SBM_LookupTable` and `SBM_LookupEntry`.
const COSTUME_SIZE: u32 = 0x10;
const TABLE_SIZE: u32 = 0x08;
/// More groups, options or DObjs a table than this is a damaged file.
const MAX_TABLES: usize = 256;

impl FighterData {
    /// Read a fighter data file (`"PlFx.dat"`); a missing file or one without an `ftData` root
    /// is an error naming it.
    pub fn load(files: &mut GameFiles, name: &str) -> std::result::Result<FighterData, LoadError> {
        let bytes = files.read(name).map_err(|e| LoadError::read(name, e))?;
        FighterData::parse(&bytes).map_err(|source| LoadError::Damaged {
            file: name.to_owned(),
            source,
        })
    }

    pub fn parse(file: &[u8]) -> Result<FighterData> {
        let archive = Archive::parse(file)?;
        let (root_name, root) = archive
            .publics
            .iter()
            .find(|(n, _)| n.starts_with("ftData"))
            .cloned()
            .ok_or_else(|| HsdError::NotAnArchive("not a fighter data file (no ftData root)".into()))?;
        archive.bytes(root, 0x60)?;
        Ok(FighterData {
            archive,
            root_name,
            root,
        })
    }

    /// The model scale from the common attributes (`SBM_FighterData` +0 →
    /// `SBM_CommonFighterAttributes` +0x8C, as HSDLib describes them); `None` when absent or absurd.
    pub fn model_scale(&self) -> Option<f32> {
        let a = &self.archive;
        let attrs = a.ptr(self.root).ok()??;
        let s = a.f32(attrs.checked_add(0x8c)?).ok()?;
        (s.is_finite() && s > 0.0 && s < 100.0).then_some(s)
    }

    /// The shield size from the common attributes (`SBM_CommonFighterAttributes` +0x90,
    /// HSDLib's `ShieldSize`); `None` when absent or absurd.
    pub fn shield_size(&self) -> Option<f32> {
        let a = &self.archive;
        let attrs = a.ptr(self.root).ok()??;
        let s = a.f32(attrs.checked_add(0x90)?).ok()?;
        (s.is_finite() && s > 0.0 && s < 1000.0).then_some(s)
    }

    /// The joint the shield sits on (`SBM_PlayerModelLookupTables` +0x11, HSDLib's `ShieldBone`;
    /// a joint index, preorder over the model's joints); `None` when the file has no tables.
    pub fn shield_joint(&self) -> Option<usize> {
        let a = &self.archive;
        let tables = a.ptr(self.root + 0x08).ok()??;
        a.bytes(tables, 0x18).ok()?;
        a.u8(tables + 0x11).ok().map(usize::from)
    }

    /// The mesh visibility tables of costume `costume` (0 is the `Nr` model), `None` when the
    /// file has none for it.
    pub fn visibility(&self, costume: usize) -> Result<Option<Visibility>> {
        let a = &self.archive;
        let Some(tables) = a.ptr(self.root + 0x08)? else {
            return Ok(None);
        };
        a.bytes(tables, 0x18)?;
        let groups = a.i32(tables)?;
        let Ok(groups) = usize::try_from(groups) else {
            return Ok(None);
        };
        if groups > MAX_TABLES {
            return Err(HsdError::Malformed(format!("{groups} mesh visibility groups")));
        }
        let Some(costumes) = a.ptr(tables + 0x04)? else {
            return Ok(None);
        };
        let Ok(costume) = u32::try_from(costume) else {
            return Ok(None);
        };
        let Some(entry) = costume
            .checked_mul(COSTUME_SIZE)
            .filter(|&o| {
                o.checked_add(COSTUME_SIZE)
                    .is_some_and(|e| e as usize <= a.extent(costumes))
            })
            .map(|o| costumes + o)
        else {
            return Ok(None);
        };
        let high = match a.ptr(entry)? {
            Some(at) => self.groups(at, Some(groups))?,
            None => Vec::new(),
        };
        let low = match a.ptr(entry + 0x04)? {
            Some(at) => self.groups(at, None)?,
            None => Vec::new(),
        };
        Ok(Some(Visibility { high, low }))
    }

    /// An array of `SBM_LookupTable`s: `count` of them, or (no count stored) as many as fit before
    /// the next structure and look like tables.
    fn groups(&self, at: u32, count: Option<usize>) -> Result<Vec<Vec<Vec<u8>>>> {
        let a = &self.archive;
        let fits = a.extent(at) / TABLE_SIZE as usize;
        let n = count.unwrap_or(fits).min(MAX_TABLES);
        let mut out = Vec::with_capacity(n);
        for i in 0..n as u32 {
            let t = at + i * TABLE_SIZE;
            a.bytes(t, TABLE_SIZE as usize)?;
            let options = a.i32(t)?;
            let list = a.ptr(t + 4)?;
            let options = match (usize::try_from(options), list) {
                (Ok(0), None) => {
                    out.push(Vec::new());
                    continue;
                }
                (Ok(k), Some(list)) if k <= MAX_TABLES => (k, list),
                // not a table: the end of an unsized array, or damage in a sized one
                _ if count.is_none() => break,
                _ => return Err(HsdError::Malformed("bad mesh visibility table".into())),
            };
            out.push(self.options(options.1, options.0)?);
        }
        Ok(out)
    }

    /// `n` `SBM_LookupEntry`s at `at`: each a count and a pointer to that many DObj indices.
    fn options(&self, at: u32, n: usize) -> Result<Vec<Vec<u8>>> {
        let a = &self.archive;
        a.bytes(at, n * TABLE_SIZE as usize)?;
        let mut out = Vec::with_capacity(n);
        for i in 0..n as u32 {
            let e = at + i * TABLE_SIZE;
            let count = usize::try_from(a.i32(e)?).unwrap_or(0).min(MAX_TABLES);
            let dobjs = match a.ptr(e + 4)? {
                Some(list) => a.bytes(list, count)?.to_vec(),
                None => Vec::new(),
            };
            out.push(dobjs);
        }
        Ok(out)
    }
}

/// A fighter's file code (`Fx` in `PlFxNr.dat`) by external character id (the replay's
/// character ids, in the Slippi spec's order). The Ice Climbers' follower (Nana) is [`NANA`].
pub fn character_code(external: u8) -> Option<&'static str> {
    const CODES: [&str; 26] = [
        "Ca", "Dk", "Fx", "Gw", "Kb", "Kp", "Lk", "Lg", "Mr", "Ms", "Mt", "Ns", "Pe", "Pk", "Pp", "Pr", "Ss",
        "Ys", "Zd", "Sk", "Fc", "Cl", "Dr", "Fe", "Pc", "Gn",
    ];
    CODES.get(usize::from(external)).copied()
}

/// Nana's file code.
pub const NANA: &str = "Nn";

/// One fighter ready to pose: model (default colours), visible meshes decoded once, animations.
#[derive(Clone, Debug)]
pub struct FighterAssets {
    pub code: String,
    pub model: FighterModel,
    pub prepared: PreparedModel,
    pub textures: Textures,
    pub anims: AnimationFile,
    /// The data file's model scale (`SBM_CommonFighterAttributes` +0x8C, as HSDLib names it).
    pub scale: f32,
    /// The costume index the model file was picked by (see [`crate::costume`]).
    pub costume: u8,
    /// The joint the shield sits on ([`FighterData::shield_joint`]); `None` when the file
    /// doesn't say or names a joint the model doesn't have (Kirby).
    pub shield_joint: Option<usize>,
    /// The full-health shield size ([`FighterData::shield_size`]; [`DEFAULT_SHIELD_SIZE`] when
    /// the file doesn't say).
    pub shield_size: f32,
}

/// The shield size used when a data file has none (about the cast's middle; our own number).
pub const DEFAULT_SHIELD_SIZE: f32 = 14.0;

/// How a fighter was posed for one frame.
#[derive(Clone, Debug)]
pub struct Posed {
    pub meshes: Vec<WorldMesh>,
    /// The animation used and the frame of it, `None` for the bind pose.
    pub animation: Option<(String, f32)>,
    /// False when the action state had no animation and a fallback was used.
    pub matched: bool,
    /// Every joint's world matrix in this pose (preorder, as [`crate::pose::pose`] gives them).
    pub joints: Vec<Mat4>,
}

impl FighterAssets {
    /// Load `PlXxNr.dat`, `PlXx.dat` and `PlXxAJ.dat` for file code `code` (Nana also takes
    /// Popo's animations, after her own).
    pub fn load(files: &mut GameFiles, code: &str) -> std::result::Result<FighterAssets, LoadError> {
        FighterAssets::load_costume(files, code, 0)
    }

    /// [`FighterAssets::load`] in costume `costume` (the replay's costume index): the model from
    /// that costume's file ([`crate::costume::model_file`]) with that costume's mesh visibility.
    pub fn load_costume(
        files: &mut GameFiles,
        code: &str,
        costume: u8,
    ) -> std::result::Result<FighterAssets, LoadError> {
        let model_name = crate::costume::model_file(code, costume);
        let data_name = format!("Pl{code}.dat");
        let aj_name = format!("Pl{code}AJ.dat");
        let model = FighterModel::load(files, &model_name)?;
        let data = FighterData::load(files, &data_name)?;
        let damaged = |file: &str| {
            let file = file.to_owned();
            move |source| LoadError::Damaged { file, source }
        };
        let visibility = match data
            .visibility(usize::from(costume))
            .map_err(damaged(&data_name))?
        {
            Some(v) => Some(v),
            None => data.visibility(0).map_err(damaged(&data_name))?,
        };
        let hidden = visibility.map(|v| v.hidden()).unwrap_or_default();
        let scale = data.model_scale().unwrap_or(1.0);
        let shield_joint = data.shield_joint().filter(|&j| j < model.tree.joints.len());
        let shield_size = data.shield_size().unwrap_or(DEFAULT_SHIELD_SIZE);
        let aj = files.read(&aj_name).map_err(|e| LoadError::read(&aj_name, e))?;
        let mut anims = AnimationFile::parse(&aj);
        if code == NANA {
            // Nana's own file has only her special moves; the rest are Popo's
            let popo = "PlPpAJ.dat";
            let more = files.read(popo).map_err(|e| LoadError::read(popo, e))?;
            let more = AnimationFile::parse(&more);
            anims.animations.extend(more.animations);
            anims.damaged += more.damaged;
        }
        if anims.animations.is_empty() {
            return Err(LoadError::Damaged {
                file: aj_name,
                source: HsdError::NotAnArchive("no animations in it".into()),
            });
        }
        let mut textures = Textures::default();
        let prepared = model
            .prepare(&hidden, &mut textures)
            .map_err(damaged(&model_name))?;
        Ok(FighterAssets {
            code: code.to_owned(),
            model,
            prepared,
            textures,
            anims,
            scale,
            costume,
            shield_joint,
            shield_size,
        })
    }

    /// The fighter in action state `state`, `frame` frames into it (the replay's state age),
    /// placed by `place`. A state without a matching animation takes the Fall state's animation
    /// in the air and the Wait state's on the ground (looping), else the bind pose.
    pub fn pose(&self, state: u16, frame: f32, airborne: bool, place: Mat4) -> Posed {
        let matched = crate::actions::animation_for(&self.anims, state);
        let anim = matched.or_else(|| {
            // the animation of the Fall (29) or Wait (14) state, as matched by name
            let air = airborne
                .then(|| crate::actions::animation_for(&self.anims, 29))
                .flatten();
            air.or_else(|| crate::actions::animation_for(&self.anims, 14))
        });
        let place = place * Mat4::from_scale(glam::Vec3::splat(self.scale));
        match anim {
            Some(a) => {
                let len = a.tree.frame_count;
                let f = if frame.is_finite() { frame.max(0.0) } else { 0.0 };
                // past the end: loop (wait, run and other looping states keep counting)
                let f = if len > 0.0 && f > len { f % len } else { f };
                let srt = a.tree.pose(&self.model.tree, f);
                let joints = pose(&self.model.tree, &srt, place);
                Posed {
                    meshes: self.prepared.pose(&self.model.tree, &joints),
                    animation: Some((a.name.clone(), f)),
                    matched: matched.is_some(),
                    joints,
                }
            }
            None => {
                let joints = bind_pose(&self.model.tree, place);
                Posed {
                    meshes: self.prepared.pose(&self.model.tree, &joints),
                    animation: None,
                    matched: false,
                    joints,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::{Builder, fuzz};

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

    /// A data file whose costume 0 has two high-detail groups (two options each, the second
    /// group's second option naming DObj 1 again) and one low-detail group.
    fn data_file() -> Builder {
        let mut b = Builder::default();
        let root = b.alloc(0x60);
        b.public("ftDataTest", root);
        let tables = b.alloc(0x18);
        b.put_ptr(root + 0x08, tables);
        b.put_u32(tables, 2);
        let costumes = b.alloc(0x10);
        b.put_ptr(tables + 4, costumes);
        let high = b.alloc(16);
        let low = b.alloc(8);
        b.put_ptr(costumes, high);
        b.put_ptr(costumes + 4, low);
        let options = |b: &mut Builder, table: u32, lists: &[&[u8]]| {
            let at = b.alloc(8 * lists.len());
            b.put_u32(table, lists.len() as u32);
            b.put_ptr(table + 4, at);
            for (i, l) in lists.iter().enumerate() {
                let bytes = b.alloc(l.len().max(1));
                b.put_bytes(bytes, l);
                b.put_u32(at + i as u32 * 8, l.len() as u32);
                b.put_ptr(at + i as u32 * 8 + 4, bytes);
            }
        };
        options(&mut b, high, &[&[0, 1], &[2]]);
        options(&mut b, high + 8, &[&[3], &[4, 1]]);
        options(&mut b, low, &[&[5], &[6]]);
        // something else pointed at right after the low-detail array, so it is one table long
        let after = b.alloc(4);
        b.put_ptr(root + 0x0c, after);
        // common attributes: model scale 0.9, shield size 13.5; shield bone 7
        let attrs = b.alloc(0x100);
        b.put_ptr(root, attrs);
        b.put_f32(attrs + 0x8c, 0.9);
        b.put_f32(attrs + 0x90, 13.5);
        b.put_bytes(tables + 0x11, &[7]);
        b
    }

    #[test]
    fn reads_shield_fields_as_hsdlib_names_them() {
        let d = FighterData::parse(&data_file().build()).unwrap();
        assert_eq!(d.model_scale(), Some(0.9));
        assert_eq!(d.shield_size(), Some(13.5));
        assert_eq!(d.shield_joint(), Some(7));
    }

    #[test]
    fn reads_visibility_tables_as_hsdlib_describes_them() {
        let d = FighterData::parse(&data_file().build()).unwrap();
        assert_eq!(d.root_name, "ftDataTest");
        let v = d.visibility(0).unwrap().unwrap();
        assert_eq!(v.high, vec![vec![vec![0, 1], vec![2]], vec![vec![3], vec![4, 1]]]);
        assert_eq!(v.low, vec![vec![vec![5], vec![6]]]);
        // first options shown, the rest hidden, the later group winning for DObj 1; low hidden
        let mut hidden: Vec<usize> = v.hidden().into_iter().collect();
        hidden.sort_unstable();
        assert_eq!(hidden, vec![1, 2, 4, 5, 6]);
        // costume 1 isn't in the file
        assert_eq!(d.visibility(1).unwrap(), None);
        assert_eq!(d.visibility(usize::MAX).unwrap(), None);
        assert!(FighterData::parse(&Builder::default().build()).is_err());
    }

    #[test]
    fn damaged_data_files_never_panic() {
        fuzz(&data_file(), |a| {
            if let Some(root) = a.publics.first().map(|p| p.1)
                && a.bytes(root, 0x60).is_ok()
            {
                let d = FighterData {
                    archive: a.clone(),
                    root_name: String::new(),
                    root,
                };
                for c in 0..3 {
                    if let Ok(Some(v)) = d.visibility(c) {
                        v.hidden();
                    }
                }
                d.model_scale();
                d.shield_size();
                d.shield_joint();
            }
        });
    }

    /// Real fighter models from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn real_fighters_when_available() {
        let Some(mut files) = GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        for (name, data) in [
            ("PlFxNr.dat", "PlFx.dat"),
            ("PlMrNr.dat", "PlMr.dat"),
            ("PlPpNr.dat", "PlPp.dat"),
            ("PlKbNr.dat", "PlKb.dat"),
        ] {
            let m = FighterModel::load(&mut files, name).unwrap();
            let d = FighterData::load(&mut files, data).unwrap();
            let v = d.visibility(0).unwrap().unwrap_or_default();
            let hidden = v.hidden();
            eprintln!(
                "{data}: {} high groups {:?}, {} low groups, {} of {} DObjs hidden",
                v.high.len(),
                v.high.iter().map(Vec::len).collect::<Vec<_>>(),
                v.low.len(),
                hidden.len(),
                m.tree.dobjs.len()
            );
            assert!(hidden.iter().all(|&i| i < m.tree.dobjs.len()));
            let (meshes, tex) = m.bind_meshes(Mat4::IDENTITY, &hidden).unwrap();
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
        for code in ["Fx", "Pr", "Pp", NANA, "Kb", "Sk"] {
            let f = FighterAssets::load(&mut files, code).unwrap();
            let p = f.pose(20, 5.0, false, Mat4::IDENTITY);
            assert!(p.meshes.iter().all(|w| w.pos.iter().all(|v| v.is_finite())));
            eprintln!(
                "{code}: scale {}, Dash -> {:?}, matched {}",
                f.scale, p.animation, p.matched
            );
            let p = f.pose(400, 5.0, true, Mat4::IDENTITY);
            assert!(!p.matched);
        }
    }

    /// Every character loads in every costume, with a shield joint and size; skipped (passes)
    /// without `SVR_MELEE_ISO`.
    #[test]
    fn every_costume_loads_when_available() {
        let Some(mut files) = GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let codes = (0..26).filter_map(character_code).chain([NANA]);
        for code in codes {
            let n = crate::costume::costumes(code).len();
            for c in 0..n as u8 {
                let f = FighterAssets::load_costume(&mut files, code, c).unwrap();
                assert_eq!(f.costume, c);
                let p = f.pose(14, 0.0, false, Mat4::IDENTITY);
                assert_eq!(p.joints.len(), f.model.tree.joints.len());
                let size = f.shield_size;
                // Kirby's table names joint 57 of a 46-joint model: no shield joint for him
                let Some(joint) = f.shield_joint else {
                    eprintln!("{code}: no shield joint in range, size {size}");
                    continue;
                };
                if c == 0 {
                    let at = p.joints[joint].w_axis;
                    eprintln!(
                        "{code}: {n} costumes, scale {}, shield joint {joint} size {size} at ({:.1}, {:.1})",
                        f.scale, at.x, at.y
                    );
                }
            }
        }
    }
}
