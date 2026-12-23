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
use crate::actions::{ActionMap, ActionTable, Source};
use crate::anim::{AnimationFile, Srt};
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::{JointTree, load_joint};
use crate::iso::GameFiles;
use crate::model::{PreparedModel, Textures, WorldMesh, world_meshes};
use crate::motion::MotionTables;
use crate::pose::{bind_pose, pose};
use glam::Mat4;
use std::collections::HashSet;

mod gamewatch;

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
    /// The metal model's groups (`MetalMainModel`, the fourth table): hidden by default, as
    /// melee-3d-viewer's `fighter.ts` hides its lookup 3 (MIT, see `THIRD_PARTY_NOTICES`).
    pub metal: Vec<Vec<Vec<u8>>>,
}

impl Visibility {
    /// The DObjs hidden by default: HSDLib's `ResetModelState`, applied in the same order (a
    /// DObj named by more than one option ends up as the last one set it).
    pub fn hidden(&self) -> HashSet<usize> {
        self.hidden_from(&[])
    }

    /// The DObjs no option of a high-detail group shows: the low-detail and metal models'.
    pub fn never_shown(&self) -> HashSet<usize> {
        let set = |groups: &[Vec<Vec<u8>>]| -> HashSet<usize> {
            groups
                .iter()
                .flatten()
                .flatten()
                .map(|&d| usize::from(d))
                .collect()
        };
        let other = &set(&self.low) | &set(&self.metal);
        other.difference(&set(&self.high)).copied().collect()
    }

    /// The DObjs hidden when high-detail group `g` shows option `start[g]` (none when `-1`; the
    /// first when `start` doesn't say): a fighter's starting parts, see [`starting_parts`].
    pub fn hidden_from(&self, start: &[i8]) -> HashSet<usize> {
        let mut state: std::collections::HashMap<usize, bool> = std::collections::HashMap::new();
        // the metal model's meshes first, so that a high-detail option showing one wins
        for &d in self.metal.iter().flatten().flatten() {
            state.insert(usize::from(d), false);
        }
        for (g, group) in self.high.iter().enumerate() {
            let shown = start.get(g).copied().unwrap_or(0);
            for (i, option) in group.iter().enumerate() {
                for &d in option {
                    state.insert(usize::from(d), usize::try_from(shown).ok() == Some(i));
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

/// Which option of each high-detail mesh group a fighter starts with in a match, where it isn't
/// the first (`-1`: none), in costume `costume`: Ganondorf's sword and Sheik's second part only
/// show in moves that bring them out, and so on. melee-3d-viewer's `fighter.ts`
/// (`DEFAULT_PART`, `PEACH_PARTS`, `PICHU_PARTS`; MIT, see `THIRD_PARTY_NOTICES`). Two fighters'
/// depend on the costume (the game's `ftPc_Init_OnDeath` and `ftPe_Init_OnDeath`): each of Pichu's
/// colours has its own accessory, and Peach's second costume is Daisy's dress.
pub fn starting_parts(code: &str, costume: u8) -> &'static [i8] {
    match (code, costume) {
        ("Pc", 1) => return &[0, 0, -1, -1],
        ("Pc", 2) => return &[0, -1, 0, -1],
        ("Pc", 3) => return &[0, -1, -1, 0],
        ("Pe", 1) => return &[0, -1, 0, -1, 0, 0, -1],
        _ => {}
    }
    match code {
        "Gw" => &[0, -1, 0, 0, -1, -1, -1, -1, -1, -1, -1],
        "Sk" | "Gn" => &[0, -1],
        "Fe" => &[0, 0, -1],
        "Pe" => &[0, 0, 0, -1, 0, -1, 0],
        "Pc" => &[0, -1, -1, -1],
        _ => &[],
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

    /// Where the `ftData` root is in [`FighterData::archive`].
    pub fn root(&self) -> u32 {
        self.root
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

    /// The common attributes as numbers, by offset / 4 (`SBM_CommonFighterAttributes`, 0x184
    /// bytes; fewer where the file ends sooner).
    pub fn common_attributes(&self) -> Vec<f32> {
        let a = &self.archive;
        let Some(attrs) = a.ptr(self.root).ok().flatten() else {
            return Vec::new();
        };
        (0..COMMON_ATTRIBUTES_SIZE / 4)
            .map_while(|i| a.f32(attrs.checked_add(i * 4)?).ok())
            .collect()
    }

    /// The fighter's own attributes as numbers, by offset / 4 (`SBM_FighterData` +4, the
    /// game's `ext_attr`; up to [`SPECIAL_ATTRIBUTES_SIZE`] bytes, fewer where the file ends).
    pub fn special_attributes(&self) -> Vec<f32> {
        let a = &self.archive;
        let Some(attrs) = self.root.checked_add(4).and_then(|p| a.ptr(p).ok().flatten()) else {
            return Vec::new();
        };
        (0..SPECIAL_ATTRIBUTES_SIZE / 4)
            .map_while(|i| a.f32(attrs.checked_add(i * 4)?).ok())
            .collect()
    }

    /// The shield size from the common attributes (`SBM_CommonFighterAttributes` +0x90,
    /// HSDLib's `ShieldSize`); `None` when absent or absurd.
    pub fn shield_size(&self) -> Option<f32> {
        let a = &self.archive;
        let attrs = a.ptr(self.root).ok()??;
        let s = a.f32(attrs.checked_add(0x90)?).ok()?;
        (s.is_finite() && s > 0.0 && s < 1000.0).then_some(s)
    }

    /// The fighter's camera box (`ftData` +0x3C → six floats: the point's height, the box's
    /// front, back, top and bottom; the sixth isn't used by the camera); `None` when absent or
    /// absurd.
    pub fn camera_box(&self) -> Option<crate::gamecam::SubjectBox> {
        let a = &self.archive;
        let p = a.ptr(self.root.checked_add(0x3c)?).ok()??;
        let f = |k: u32| a.f32(p.checked_add(k * 4)?).ok();
        crate::gamecam::SubjectBox {
            y_offset: f(0)?,
            front: f(1)?,
            back: f(2)?,
            up: f(3)?,
            down: f(4)?,
        }
        .checked()
    }

    /// How far around the fighter its shadow's picture reaches: 1.2 times the camera box's sixth
    /// float.
    pub fn shadow_reach(&self) -> Option<f32> {
        let a = &self.archive;
        let p = a.ptr(self.root.checked_add(0x3c)?).ok()??;
        let v = a.f32(p.checked_add(5 * 4)?).ok()?;
        (v.is_finite() && v > 0.0 && v < 1000.0).then_some(1.2 * v)
    }

    /// The shield pose's joint tree (`ftData` +0x20 → its first pointer), each joint's values.
    pub fn shield_pose(&self) -> Option<Vec<Srt>> {
        let a = &self.archive;
        let p = a.ptr(self.root.checked_add(0x20)?).ok()??;
        let tree = load_joint(a, a.ptr(p).ok()??).ok()?;
        Some(crate::anim::rest_pose(&tree))
    }

    /// The poses Sheik holds her chain out in, on the ground and in the air (the fifth and sixth
    /// of `ftData` +0x48).
    fn chain_poses(&self) -> Option<[Vec<Srt>; 2]> {
        let a = &self.archive;
        let list = a.ptr(self.root.checked_add(0x48)?).ok()??;
        let one = |i: u32| {
            let tree = load_joint(a, a.ptr(list.checked_add(4 * i)?).ok()??).ok()?;
            Some(crate::anim::rest_pose(&tree))
        };
        Some([one(4)?, one(5)?])
    }

    /// The joint the shield sits on (`SBM_PlayerModelLookupTables` +0x11, HSDLib's `ShieldBone`);
    /// `None` when the file has no tables. It is a part number: the joint's index in the model's
    /// preorder list once the parts the model leaves out are taken out
    /// ([`crate::thrown::PartMap::joint_of_part`]).
    pub fn shield_joint(&self) -> Option<usize> {
        let a = &self.archive;
        let tables = a.ptr(self.root + 0x08).ok()??;
        a.bytes(tables, 0x18).ok()?;
        a.u8(tables + 0x11).ok().map(usize::from)
    }

    /// The part numbers held items are pinned to (`ftData` +8: +0x10 and +0x11, the latter also
    /// the shield's); `None` when the file has no tables.
    pub fn grips(&self) -> Option<crate::held::Grips> {
        let a = &self.archive;
        let tables = a.ptr(self.root + 0x08).ok()??;
        a.bytes(tables, 0x18).ok()?;
        Some(crate::held::Grips {
            hand: a.u8(tables + 0x10).ok()?,
            heavy: a.u8(tables + 0x11).ok()?,
        })
    }

    /// The mesh visibility tables of costume `costume` (0 is the `Nr` model), `None` when the
    /// file has none for it.
    pub fn visibility(&self, costume: usize) -> Result<Option<Visibility>> {
        let a = &self.archive;
        let Some(tables) = a.ptr(self.root + 0x08)? else {
            return Ok(None);
        };
        a.bytes(tables, 0x18)?;
        self.visibility_at(tables, costume, 0x0c)
    }

    /// The same tables for the accessory Jigglypuff's costumes wear ([`crate::accessory`]): in
    /// the second entry of the fighter's list at `ftData` +0x48, four bytes in. Its metal meshes are
    /// in the third table (a fighter's own third table is about the metal model all fighters share).
    pub(crate) fn accessory_visibility(&self, costume: usize) -> Result<Option<Visibility>> {
        let a = &self.archive;
        let Some(list) = a.ptr(self.root + 0x48)? else {
            return Ok(None);
        };
        a.bytes(list, 8)?;
        let Some(entry) = a.ptr(list + 4)? else {
            return Ok(None);
        };
        a.bytes(entry, 0x0c)?;
        self.visibility_at(entry + 4, costume, 0x08)
    }

    /// Costume `costume`'s tables from the group count and costume list at `tables`; the metal
    /// meshes' table is the one at `metal` in a costume's entry.
    pub(crate) fn visibility_at(
        &self,
        tables: u32,
        costume: usize,
        metal: u32,
    ) -> Result<Option<Visibility>> {
        let a = &self.archive;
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
        // a costume without a table of its own uses the first costume's (melee-3d-viewer's
        // `fighter.ts` does the same; most fighters fill in only the first costume's tables)
        let table = |off: u32| -> Result<Option<u32>> { Ok(a.ptr(entry + off)?.or(a.ptr(costumes + off)?)) };
        let high = match table(0)? {
            Some(at) => self.groups(at, Some(groups))?,
            None => Vec::new(),
        };
        let low = match table(0x04)? {
            Some(at) => self.groups(at, None)?,
            None => Vec::new(),
        };
        let metal = match table(metal)? {
            Some(at) => self.groups(at, None)?,
            None => Vec::new(),
        };
        Ok(Some(Visibility { high, low, metal }))
    }

    /// An array of `SBM_LookupTable`s: `count` of them, or (no count stored) as many as fit before
    /// the next structure and look like tables.
    pub(crate) fn groups(&self, at: u32, count: Option<usize>) -> Result<Vec<Vec<Vec<u8>>>> {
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

/// Mr. Game & Watch's file code.
pub const GAME_WATCH: &str = "Gw";

/// One fighter ready to pose: model (default colours), visible meshes decoded once, animations.
#[derive(Clone, Debug)]
pub struct FighterAssets {
    pub code: String,
    pub model: FighterModel,
    pub prepared: PreparedModel,
    pub textures: Textures,
    /// What the costume wears on top ([`crate::accessory`]).
    pub accessory: Option<crate::accessory::Accessory>,
    /// What Kirby can copy here ([`FighterAssets::add_copies`]).
    pub copies: Vec<crate::copies::Copy>,
    pub anims: AnimationFile,
    /// Which animation each action state plays (empty without the executable: matched by name).
    pub actions: ActionMap,
    /// The data file's model scale (`SBM_CommonFighterAttributes` +0x8C, as HSDLib names it).
    pub scale: f32,
    /// The costume index the model file was picked by (see [`crate::costume`]).
    pub costume: u8,
    /// The full-health shield size ([`FighterData::shield_size`]; [`DEFAULT_SHIELD_SIZE`] when
    /// the file doesn't say).
    pub shield_size: f32,
    /// [`FighterData::shield_joint`], `None` when it isn't one of the model's joints.
    pub shield_joint: Option<usize>,
    /// [`FighterData::grips`].
    pub grips: crate::held::Grips,
    /// Throwing and being thrown ([`crate::thrown`]); empty without `PlCo.dat` or the tables.
    pub throws: crate::thrown::Throws,
    /// Each action-table entry's script ([`crate::script`]).
    pub scripts: Vec<crate::script::Script>,
    /// Each action state's action-table entry (empty without the executable's motion tables).
    pub state_entries: Vec<Option<usize>>,
    /// The sword trail's look, for the fighters that have one ([`crate::trail`]).
    pub trail: Option<crate::trail::TrailDesc>,
    /// The fighter's camera box ([`FighterData::camera_box`]; the common box when the file
    /// doesn't have one).
    pub camera_box: crate::gamecam::SubjectBox,
    /// [`FighterData::shadow_reach`].
    pub shadow_reach: f32,
    /// [`FighterData::common_attributes`].
    pub attributes: Vec<f32>,
    /// [`FighterData::special_attributes`].
    pub special_attributes: Vec<f32>,
    /// Where the fighter can be hit ([`crate::effects::hits::Hurtbox`]; empty when the file
    /// has none).
    pub hurtboxes: Vec<crate::effects::hits::Hurtbox>,
    /// What it says.
    pub voices: crate::sound::cues::Voices,
    /// The frames each action-table entry's animation takes to take over
    /// ([`crate::puppet::entry_bytes`]).
    pub blends: Vec<u8>,
    /// The joints of the shield pose (`ftData` +0x20).
    pub shield_pose: Option<Vec<Srt>>,
    /// Sheik's poses with her chain held out, on the ground and in the air.
    pub chain_poses: Option<[Vec<Srt>; 2]>,
    /// The joints its footsteps splash at (`ftData` +8: +0x13, +0x14).
    pub soles: [u8; 2],
    /// The parts effects that burn, shock or freeze the whole body start at.
    pub spread: Spread,
    /// Its legs, for standing on floors that lean.
    pub legs: Option<crate::stand::Legs>,
    /// The frames the shield takes to go up.
    pub shield_raise: f32,
    /// How the common data says bodies are posed.
    pub posing: crate::puppet::Posing,
    /// What its model shows, and what scripts change of it.
    pub wardrobe: crate::wardrobe::Wardrobe,
    /// Its hair, cape, skirt or tail.
    pub chains: crate::sway::Chains,
    /// Mr. Game & Watch's colour and his outline's, which his props have too.
    pub paint: Option<([f32; 4], [f32; 4])>,
    /// How thick a fighter is that is thinner than its model.
    pub thickness: Option<f32>,
}

/// The size of the common attribute block (the game's `ftCo_DatAttrs`).
const COMMON_ATTRIBUTES_SIZE: u32 = 0x184;

/// How much of a fighter's own attribute block is read (more than any fighter's).
pub const SPECIAL_ATTRIBUTES_SIZE: u32 = 0x480;

/// The shadow's reach when a data file has none (our own number: it holds any fighter).
const DEFAULT_SHADOW_REACH: f32 = 30.0;

/// The shield size used when a data file has none (about the cast's middle; our own number).
pub const DEFAULT_SHIELD_SIZE: f32 = 14.0;

/// The joint whose translation an animation with [`ROOT_MOTION`] doesn't move (`TransN`): joint 1,
/// 2 for Mewtwo and Game & Watch (melee-3d-viewer `fighter.ts`).
fn trans_n(code: &str) -> usize {
    if matches!(code, "Mt" | "Gw") { 2 } else { 1 }
}

/// How a fighter was posed for one frame.
#[derive(Clone, Debug)]
pub struct Posed {
    /// The body's meshes, then the accessory's.
    pub meshes: Vec<WorldMesh>,
    /// How many of `meshes` are the body's.
    pub body: usize,
    /// Whether each of `meshes` is shown ([`crate::wardrobe`]).
    pub visible: Vec<bool>,
    /// The animation used and the frame of it, `None` for the bind pose.
    pub animation: Option<(String, f32)>,
    /// False when the action state had no animation and a fallback was used.
    pub matched: bool,
    /// Every joint's world matrix in this pose (preorder, as [`crate::pose::pose`] gives them).
    pub joints: Vec<Mat4>,
}

impl FighterAssets {
    /// Load `PlXxNr.dat`, `PlXx.dat` and `PlXxAJ.dat` for file code `code` (Nana also takes
    /// Popo's animations, after her own), and the executable's motion tables.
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
        let motion = MotionTables::load(files).ok();
        FighterAssets::load_costume_with(files, code, costume, motion.as_ref())
    }

    /// [`FighterAssets::load`] with the motion tables already read (`None`: match states by name).
    pub fn load_with(
        files: &mut GameFiles,
        code: &str,
        motion: Option<&MotionTables>,
    ) -> std::result::Result<FighterAssets, LoadError> {
        FighterAssets::load_costume_with(files, code, 0, motion)
    }

    /// [`FighterAssets::load_costume`] with the motion tables already read.
    pub fn load_costume_with(
        files: &mut GameFiles,
        code: &str,
        costume: u8,
        motion: Option<&MotionTables>,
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
        let mut visibility = visibility.unwrap_or_default();
        let shells = if code == GAME_WATCH {
            data.outline_meshes().map_err(damaged(&data_name))?
        } else {
            Vec::new()
        };
        visibility.add_outline(&shells);
        // (what any option shows is kept: the wardrobe picks among it)
        let hidden = visibility.never_shown();
        let scale = data.model_scale().unwrap_or(1.0);
        let shield_size = data.shield_size().unwrap_or(DEFAULT_SHIELD_SIZE);
        let aj = files.read(&aj_name).map_err(|e| LoadError::read(&aj_name, e))?;
        let mut anims = AnimationFile::parse(&aj);
        let own = anims.animations.len();
        // Nana's animations and what goes with them are Popo's
        let mut blends = crate::puppet::entry_bytes(&data.archive, data.root(), 4096, 0);
        let mut shield_pose = data.shield_pose();
        let mut tables = vec![ActionTable::parse(&data.archive, data.root()).unwrap_or_default()];
        if code == NANA {
            // Nana's own file has only her special moves; the rest are Popo's
            let popo = "PlPpAJ.dat";
            let more = files.read(popo).map_err(|e| LoadError::read(popo, e))?;
            let more = AnimationFile::parse(&more);
            anims.animations.extend(more.animations);
            anims.damaged += more.damaged;
            if let Ok(pp) = FighterData::load(files, "PlPp.dat") {
                tables.push(ActionTable::parse(&pp.archive, pp.root()).unwrap_or_default());
                blends = crate::puppet::entry_bytes(&pp.archive, pp.root(), 4096, 0);
                shield_pose = shield_pose.or_else(|| pp.shield_pose());
            }
        }
        let sources: Vec<Source> = tables
            .iter()
            .enumerate()
            .map(|(i, table)| Source {
                table,
                first: if i == 0 { 0 } else { own },
                count: if i == 0 { own } else { anims.animations.len() - own },
            })
            .collect();
        let actions = motion.map_or_else(ActionMap::default, |m| {
            ActionMap::build(code, m, &anims.animations, &sources)
        });
        let parts = crate::thrown::PartMap::load(files, code).ok().flatten();
        if let (crate::copies::KIRBY, Some(parts), Some(table)) = (code, &parts, tables.first()) {
            crate::copies::set_apart(&mut anims.animations, table, parts);
        }
        // the data file gives the shield's part number: our joint leaves out the parts the
        // model leaves out
        let shield_joint = data
            .shield_joint()
            .and_then(|p| parts.as_ref().map_or(Some(p), |m| m.joint_of_part(p)))
            .filter(|j| *j < model.tree.joints.len());
        let grips = data.grips().unwrap_or_default();
        let throws = match motion {
            Some(m) => crate::thrown::Throws::build(code, parts, m, &anims.animations, &sources),
            None => crate::thrown::Throws {
                parts,
                victim: Vec::new(),
            },
        };
        if anims.animations.is_empty() {
            return Err(LoadError::Damaged {
                file: aj_name,
                source: HsdError::NotAnArchive("no animations in it".into()),
            });
        }
        let scripts = crate::script::action_scripts(&data.archive, data.root());
        let voices = crate::sound::cues::Voices::parse(&data.archive, data.root()).unwrap_or_default();
        let trail = crate::trail::TrailDesc::read(&data.archive, data.root(), code);
        let camera_box = data.camera_box().unwrap_or_default();
        let shadow_reach = data.shadow_reach().unwrap_or(DEFAULT_SHADOW_REACH);
        let attributes = data.common_attributes();
        let special_attributes = data.special_attributes();
        // their bones are part numbers (`fp->parts[bone_idx]`)
        let mut hurtboxes =
            crate::effects::hits::Hurtbox::read_all(&data.archive, data.root()).unwrap_or_default();
        if let Some(p) = &throws.parts {
            for h in &mut hurtboxes {
                h.bone = p.joint_of_part(h.bone).unwrap_or(h.bone);
            }
        }
        let state_entries = motion.map_or_else(Vec::new, |m| {
            let n = usize::from(crate::motion::COMMON_STATES) + m.own_states(code);
            (0..n)
                .map(|s| m.animation_index(code, u16::try_from(s).ok()?))
                .collect()
        });
        let mut textures = Textures::default();
        let mut prepared = model
            .prepare(&hidden, &mut textures)
            .map_err(damaged(&model_name))?;
        // (a fighter whose accessory can't be read is drawn without it)
        let accessory = crate::accessory::Accessory::load(&model, &data, code, costume, &mut textures)
            .ok()
            .flatten();
        let mut paint = None;
        let mut thickness = None;
        if code == GAME_WATCH {
            let shells: HashSet<usize> = shells.iter().flatten().flatten().map(|&d| d.into()).collect();
            prepared.outline(&|m| shells.contains(&m.dobj));
            paint = data.flat_colour(costume).zip(data.outline_colour());
            thickness = data.thickness();
        }
        if let Some(paint) = paint {
            for m in &mut prepared.meshes {
                m.material.paint(paint);
            }
        }
        let wardrobe = crate::wardrobe::Wardrobe::read(
            &data.archive,
            data.root(),
            &model,
            costume,
            visibility,
            starting_parts(code, costume),
            throws.parts.as_ref(),
            &mut textures,
        );
        let chains = crate::sway::Chains::read(
            &data.archive,
            data.root(),
            code,
            &model.tree,
            &|p| throws.parts.as_ref().map_or(Some(p), |m| m.joint_of_part(p)),
            crate::puppet::entry_bytes(&data.archive, data.root(), 4096, 1),
        );
        // (another count of joints than the model's: not this fighter's pose)
        let shield_pose = shield_pose.filter(|p| p.len() == model.tree.joints.len());
        let chain_poses = (code == "Sk").then(|| data.chain_poses()).flatten();
        let whole = |p: &[Vec<Srt>; 2]| p.iter().all(|p| p.len() == model.tree.joints.len());
        let chain_poses = chain_poses.filter(whole);
        blends.truncate(tables.iter().map(|t| t.entries.len()).max().unwrap_or(0));
        let posing = files
            .read(crate::thrown::COMMON_FILE)
            .ok()
            .and_then(|f| crate::puppet::Posing::parse(&Archive::parse(&f).ok()?))
            .unwrap_or_default();
        let mut assets = FighterAssets {
            code: code.to_owned(),
            model,
            prepared,
            textures,
            accessory,
            copies: Vec::new(),
            anims,
            actions,
            scale,
            costume,
            shield_size,
            shield_joint,
            grips,
            throws,
            scripts,
            state_entries,
            trail,
            camera_box,
            shadow_reach,
            attributes,
            special_attributes,
            hurtboxes,
            voices,
            blends,
            shield_pose,
            chain_poses,
            soles: soles(&data.archive, data.root()).unwrap_or_default(),
            spread: Spread::read(&data.archive, data.root()).unwrap_or_default(),
            legs: crate::stand::Legs::parse(&data.archive, data.root()),
            shield_raise: 0.0,
            posing,
            wardrobe,
            chains,
            paint,
            thickness,
        };
        assets.shield_raise = assets.raise_frames();
        Ok(assets)
    }

    /// Every mesh that can show, in the order of [`Posed::meshes`], for a renderer to set up.
    pub fn every_mesh(&self) -> Vec<WorldMesh> {
        let (joints, animation, matched) = self.pose_joints(14, 0.0, false, Mat4::IDENTITY);
        let plain = self.wardrobe.plain();
        let mut meshes = self
            .posed(joints.clone(), animation, matched, &plain, None)
            .meshes;
        let all = crate::copies::Seen {
            faces: &[],
            animation: None,
            sway: None,
            look: true,
            tool: true,
        };
        let copies: Vec<_> = self.copies.iter().flat_map(|c| c.pose(&joints, all)).collect();
        meshes.truncate(meshes.len().saturating_sub(copies.len()));
        meshes.extend(copies);
        meshes
    }

    /// The animation of the name `playing` has, with its frame.
    fn playing<'a>(&'a self, (name, frame): &(String, f32)) -> Option<(&'a crate::anim::Animation, f32)> {
        let a = self.anims.animations.iter().find(|a| a.name == *name)?;
        Some((a, *frame))
    }

    /// What it wears with parts that swing ([`crate::sway`]), its joints at `joints` and
    /// `animation` playing: Jigglypuff's costume or the copy `copy` of Kirby's.
    pub fn swinging(
        &self,
        copy: Option<u8>,
        joints: &[Mat4],
        animation: Option<&(String, f32)>,
    ) -> Option<crate::accessory::Worn<'_>> {
        let worn = match copy.and_then(|c| self.copies.get(usize::from(c))) {
            Some(c) => c.worn(joints, animation.and_then(|a| self.playing(a)))?,
            None => self.accessory.as_ref()?.worn(joints)?,
        };
        (!worn.chains.is_empty()).then_some(worn)
    }

    /// For Kirby: load what he wears having swallowed each of the fighters `codes`; the failures.
    pub fn add_copies<'c>(
        &mut self,
        files: &mut GameFiles,
        codes: impl IntoIterator<Item = &'c str>,
    ) -> Vec<LoadError> {
        let mut failed = Vec::new();
        for code in codes {
            if self.code != crate::copies::KIRBY || self.copies.iter().any(|c| c.code == code) {
                continue;
            }
            let parts = self.throws.parts.as_ref();
            match crate::copies::Copy::load(files, code, self.costume, parts, &mut self.textures) {
                Ok(c) => self.copies.push(c),
                Err(e) => failed.push(e),
            }
        }
        failed
    }

    /// The common attribute at byte `offset` (`None` past the file's block or when not a
    /// usable number).
    pub fn attribute(&self, offset: u16) -> Option<f32> {
        self.attributes
            .get(usize::from(offset) / 4)
            .copied()
            .filter(|v| v.is_finite())
    }

    /// The fighter's own attribute at byte `offset` (`None` past the file's block or when not a
    /// usable number).
    pub fn special_attribute(&self, offset: u16) -> Option<f32> {
        self.special_attributes
            .get(usize::from(offset) / 4)
            .copied()
            .filter(|v| v.is_finite())
    }

    /// As [`FighterAssets::special_attribute`], read as a whole number.
    pub fn special_attribute_int(&self, offset: u16) -> Option<i32> {
        self.special_attributes
            .get(usize::from(offset) / 4)
            .map(|v| v.to_bits() as i32)
    }

    /// How far state `state`'s animation has moved the fighter from its place `frame` frames
    /// into it, sized as the fighter (the game's `x68C_transNPos`: z is the way it faces); `None`
    /// for a state without an animation.
    pub fn trans_offset(&self, state: u16, frame: f32) -> Option<glam::Vec3> {
        let (a, _) = self.actions.animation(&self.anims, state)?;
        let f = if frame.is_finite() { frame.max(0.0) } else { 0.0 };
        let srt = a.tree.pose(&self.model.tree, f.min(a.tree.frame_count.max(0.0)));
        let t = glam::Vec3::from(srt.get(self.trans_n())?.trans) * self.scale;
        t.is_finite().then_some(t)
    }

    /// The common attribute at byte `offset` read as a whole number (`None` past the block).
    pub fn attribute_int(&self, offset: u16) -> Option<i32> {
        self.attributes
            .get(usize::from(offset) / 4)
            .map(|v| v.to_bits() as i32)
    }

    /// Where the camera sees the fighter with its joints at `joints`: a point (common
    /// attribute +0x170) on one of its parts (+0x16C).
    pub fn camera_point(&self, joints: &[Mat4]) -> Option<glam::Vec3> {
        let part = usize::try_from(self.attribute_int(0x16c)?).ok()?;
        let joint = match &self.throws.parts {
            Some(p) => p.joint_of_part(part)?,
            None => part,
        };
        let at = |k: u16| self.attribute(0x170 + 4 * k).unwrap_or(0.0);
        let p = glam::Vec3::new(at(0), at(1), at(2));
        Some(joints.get(joint)?.transform_point3(p))
    }

    /// The `TransN` joint (see [`trans_n`]).
    pub fn trans_n(&self) -> usize {
        trans_n(&self.code)
    }

    /// The script action state `state` runs.
    pub fn script(&self, state: u16) -> Option<&crate::script::Script> {
        let e = (*self.state_entries.get(usize::from(state))?)?;
        self.scripts.get(e)
    }

    /// The fighter in action state `state`, `frame` frames into it (the replay's state age, which
    /// is the animation frame: the game scales it by the animation's rate and restarts it when a
    /// looping animation loops), placed by `place`. Past the end the last frame is held
    /// (melee-3d-viewer `animtime.ts`). A state without an animation takes a stand-in
    /// ([`crate::actions::stand_in`] while thrown or held), else the Fall state's in the air and
    /// the Wait state's on the ground (looping), else the bind pose.
    pub fn pose(&self, state: u16, frame: f32, airborne: bool, place: Mat4) -> Posed {
        self.pose_turned(state, frame, airborne, place, None)
    }

    /// As [`FighterAssets::pose`], with one joint's rotation about its x axis set to `turn`
    /// (joint, radians) over what the animation gives, as a move's code turns the fighter
    /// (Firefox's `ftPartSetRotX`).
    pub fn pose_turned(
        &self,
        state: u16,
        frame: f32,
        airborne: bool,
        place: Mat4,
        turn: Option<(usize, f32)>,
    ) -> Posed {
        let (joints, animation, matched) = self.pose_joints_turned(state, frame, airborne, place, turn);
        self.posed(joints, animation, matched, &self.wardrobe.plain(), None)
    }

    /// The `joints` as they are drawn, and as what hangs from them is: a fighter that is thinner
    /// than its model is squashed (its first joint's depth scaled down). What it hits with, and is
    /// hit on, is where the joints were.
    pub fn flattened(&self, joints: Vec<Mat4>) -> Vec<Mat4> {
        match self.thickness {
            Some(thickness) => squashed(joints, thickness / self.scale),
            None => joints,
        }
    }

    /// The fighter's meshes (its accessory's too) with its joints at `joints`, showing what it
    /// has `worn`.
    pub fn posed(
        &self,
        joints: Vec<Mat4>,
        animation: Option<(String, f32)>,
        matched: bool,
        worn: &crate::wardrobe::Worn,
        sway: Option<&crate::sway::Sway>,
    ) -> Posed {
        let mut meshes = self
            .prepared
            .pose(&self.model.tree, &self.flattened(joints.clone()));
        let body = meshes.len();
        for m in &mut meshes {
            m.material = self.wardrobe.material(m.dobj, m.material, worn);
        }
        let copy = worn.copy.map(usize::from);
        let shows = |c: &usize| {
            let c = self.copies.get(*c);
            c.is_some_and(|c| c.shows(worn.groups.first().copied(), worn.bare))
        };
        let copy = copy.filter(shows);
        let instead = copy.and_then(|c| self.copies.get(c)).is_some_and(|c| c.is_body());
        let mut visible = if instead {
            self.wardrobe.shown_always(&self.prepared)
        } else {
            self.wardrobe.shown(&self.prepared, worn)
        };
        if let Some(a) = &self.accessory {
            meshes.extend(a.pose(&joints, sway));
        }
        visible.resize(meshes.len(), true);
        let playing = animation.as_ref().filter(|_| copy.is_some());
        let playing = playing.and_then(|p| self.playing(p));
        for (i, c) in self.copies.iter().enumerate() {
            let has = worn.copy.map(usize::from) == Some(i);
            let seen = crate::copies::Seen {
                faces: &worn.faces,
                animation: playing,
                sway,
                look: copy == Some(i),
                tool: has && worn.tool,
            };
            meshes.extend(c.pose(&joints, seen));
            visible.resize(meshes.len(), seen.look || seen.tool);
        }
        Posed {
            meshes,
            body,
            visible,
            animation,
            matched,
            joints,
        }
    }

    /// Every joint's world matrix as [`FighterAssets::pose`] poses them (no meshes: cheap enough
    /// to ask for many frames), the animation and frame used, and whether the state had its own.
    pub fn pose_joints(
        &self,
        state: u16,
        frame: f32,
        airborne: bool,
        place: Mat4,
    ) -> (Vec<Mat4>, Option<(String, f32)>, bool) {
        self.pose_joints_turned(state, frame, airborne, place, None)
    }

    /// As [`FighterAssets::pose_joints`], with one joint turned as
    /// [`FighterAssets::pose_turned`] says.
    pub fn pose_joints_turned(
        &self,
        state: u16,
        frame: f32,
        airborne: bool,
        place: Mat4,
        turn: Option<(usize, f32)>,
    ) -> (Vec<Mat4>, Option<(String, f32)>, bool) {
        let mut p = self.animated(state, frame, airborne, None);
        if let Some((j, x)) = turn
            && let Some(j) = p.joints.get_mut(j)
        {
            j.rot[0] = x;
        }
        (self.placed(&p, place), p.animation, p.matched)
    }

    /// The joint a held item is pinned to ([`crate::held`]).
    pub fn grip_joint(&self, grip: crate::held::Grip) -> usize {
        use crate::held::Grip;
        match grip {
            Grip::Part(p) => self.script_bone(p, false),
            Grip::Common(p) => self.script_bone(p, true),
            Grip::Hand => self.script_bone(self.grips.hand, false),
            Grip::Heavy => self.script_bone(self.grips.heavy, false),
        }
    }

    /// The joint an action script's bone id names: the fighter's parts in order (bone 0 is
    /// the root, `TopN`), or, when the script says it is a common part id, the joint the fighter's
    /// part table gives it (the game's `ftParts_GetBoneIndex`).
    pub fn script_bone(&self, bone: u8, common: bool) -> usize {
        let Some(parts) = self.throws.parts.as_ref() else {
            return usize::from(bone);
        };
        if common && let Some(Some(j)) = parts.joints.get(usize::from(bone)) {
            return usize::from(*j);
        }
        self.script_joint(usize::from(bone))
    }

    /// The joint of part number `part` (the game's `fp->parts[n]`): the parts the model leaves
    /// out (some of Kirby's and Link's) have no joint, so later joints are that many earlier.
    pub fn script_joint(&self, part: usize) -> usize {
        let parts = self.throws.parts.as_ref();
        parts.and_then(|p| p.joint_of_part(part)).unwrap_or(part)
    }
}

/// `joints` with everything as thick as `thin` of it, along the first joint's own depth.
fn squashed(mut joints: Vec<Mat4>, thin: f32) -> Vec<Mat4> {
    if let Some(&root) = joints.first() {
        let flat = root * Mat4::from_scale(glam::Vec3::new(thin, 1.0, 1.0)) * root.inverse();
        if flat.is_finite() {
            for j in &mut joints {
                *j = flat * *j;
            }
        }
    }
    joints
}

/// The joints a fighter's footsteps start effects at (`ftData` +8: +0x13, and +0x14 for the
/// other foot).
fn soles(a: &Archive, root: u32) -> Option<[u8; 2]> {
    let at = a.ptr(root.checked_add(8)?).ok()??;
    Some([a.u8(at + 0x13).ok()?, a.u8(at + 0x14).ok()?])
}

/// The parts of the body that scripts' effects take when they name none of their own
/// (`ftCo_8009F834`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spread {
    /// Five all over the body, taken one after the other (`ftData` +0x54).
    pub turns: [u8; 5],
    /// The hand that holds items (`ftData` +8: +0x10).
    pub hand: u8,
}

impl Spread {
    /// The bones a script names for them.
    pub const TURNS: u8 = 0x8D;
    pub const HAND: u8 = 0x8E;

    fn read(a: &Archive, root: u32) -> Option<Spread> {
        let part = |at: u32| u8::try_from(a.u32(at).ok()?).ok();
        let list = a.ptr(root.checked_add(0x54)?).ok()??;
        let mut turns = [0; 5];
        for (i, t) in (0u32..).zip(&mut turns) {
            *t = part(list.checked_add(4 * i)?)?;
        }
        let at = a.ptr(root.checked_add(8)?).ok()??;
        Some(Spread {
            turns,
            hand: a.u8(at.checked_add(0x10)?).ok()?,
        })
    }

    /// The part a script's `bone` is, when it is one of these: `turn` counts how many of the five
    /// were taken.
    pub fn part(&self, bone: u8, turn: &mut u32) -> Option<u8> {
        match bone {
            Spread::TURNS => {
                let part = self.turns[*turn as usize % self.turns.len()];
                *turn = turn.wrapping_add(1);
                Some(part)
            }
            Spread::HAND => Some(self.hand),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::{Builder, fuzz};

    #[test]
    fn effects_spread_over_the_body_in_turn() {
        let s = Spread {
            turns: [4, 9, 13, 20, 27],
            hand: 6,
        };
        let mut turn = 3;
        let parts: Vec<_> = (0..4).map(|_| s.part(Spread::TURNS, &mut turn)).collect();
        assert_eq!(parts, [Some(20), Some(27), Some(4), Some(9)]);
        assert_eq!(
            (s.part(Spread::HAND, &mut turn), s.part(12, &mut turn)),
            (Some(6), None)
        );
        assert_eq!(turn, 7);
    }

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
    fn a_costume_without_tables_takes_the_first_costumes() {
        let mut b = Builder::default();
        let root = b.alloc(0x60);
        b.public("ftDataTest", root);
        let tables = b.alloc(0x18);
        b.put_ptr(root + 0x08, tables);
        b.put_u32(tables, 1);
        // two costumes: the second has no tables
        let costumes = b.alloc(0x20);
        b.put_ptr(tables + 4, costumes);
        let high = b.alloc(8);
        b.put_ptr(costumes, high);
        let options = b.alloc(16);
        b.put_u32(high, 2);
        b.put_ptr(high + 4, options);
        for (i, d) in [3u8, 4].iter().enumerate() {
            let bytes = b.alloc(1);
            b.put_bytes(bytes, &[*d]);
            b.put_u32(options + i as u32 * 8, 1);
            b.put_ptr(options + i as u32 * 8 + 4, bytes);
        }
        let d = FighterData::parse(&b.build()).unwrap();
        let first = d.visibility(0).unwrap().unwrap();
        assert_eq!(first.high, vec![vec![vec![3], vec![4]]]);
        assert_eq!(d.visibility(1).unwrap(), Some(first));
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
        // starting parts: group 0 shows its second option, group 1 none
        let mut hidden: Vec<usize> = v.hidden_from(&[1, -1]).into_iter().collect();
        hidden.sort_unstable();
        assert_eq!(hidden, vec![0, 1, 3, 4, 5, 6]);
        assert_eq!(starting_parts("Gn", 0), &[0, -1]);
        // Pichu's colours each show one accessory, the default none; Daisy's dress swaps Peach's
        assert_eq!(starting_parts("Pc", 0), &[0, -1, -1, -1]);
        for c in 1..4u8 {
            let p = starting_parts("Pc", c);
            assert_eq!(
                (1..4).filter(|&g| p[g] == 0).collect::<Vec<_>>(),
                [usize::from(c)]
            );
        }
        assert_ne!(starting_parts("Pe", 1), starting_parts("Pe", 0));
        assert_eq!(starting_parts("Pe", 2), starting_parts("Pe", 0));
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
                let _ = d.accessory_visibility(1);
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
            let p = f.pose(1000, 5.0, true, Mat4::IDENTITY);
            assert!(!p.matched);
        }
    }

    /// Every character loads in every costume; skipped (passes)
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
                if c == 0 {
                    eprintln!(
                        "{code}: {n} costumes, scale {}, shield size {}",
                        f.scale, f.shield_size
                    );
                }
            }
        }
    }

    #[test]
    fn a_flat_fighter_is_flat_across_its_own_plane() {
        use glam::Vec3;
        // facing right, its x axis points into the screen
        let root = Mat4::from_translation(Vec3::new(10.0, 2.0, 0.0))
            * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let hand = root * Mat4::from_translation(Vec3::new(4.0, 5.0, 3.0));
        let out = squashed(vec![root, hand], 0.0);
        let was = hand.transform_point3(Vec3::ZERO);
        let is = out[1].transform_point3(Vec3::ZERO);
        assert!((is - Vec3::new(was.x, was.y, 0.0)).length() < 1e-4);
        assert!(squashed(Vec::new(), 0.5).is_empty());
    }
}
