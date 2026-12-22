//! Items and projectiles: their models and per-state animations, read from the user's disc.
//!
//! An item's description is an *article* (HSDLib's `SBM_Article`, MIT, Ploaj): +0 its common
//! attributes (`SBM_ItemCommonAttr`: +0x60 the model scale), +4 its own attributes, +0xC its
//! states (`SBM_ItemState`, 0x10 each: +0 an animation-joint tree, +4 a material animation,
//! +0xC a script), +0x10 its model (`SBM_ItemModel`: +0 the root joint, +8 the joint it is held by). The common items'
//! articles are a list in `ItCo.dat`'s `itPublicData` (+4); a fighter's projectiles and props are
//! a list in its data file (`ftData` +0x48, HSDLib's `SBM_FighterData.Articles`). Both lists are
//! arrays of pointers without a stored length, sized as HSDLib sizes them (up to the next thing in
//! the file).
//!
//! Which item type (the replay's item id) is which article is [`source`]; how an item's state
//! picks its animation is [`ItemModel::pose`].

use crate::LoadError;
use crate::anim::{Srt, rest_pose};
use crate::animjoint::JointAnimation;
use crate::fighter::FighterData;
use crate::hsd::aobj::jtrack;
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::{JointTree, load_joint};
use crate::iso::GameFiles;
use crate::material::hidden_joints;
use crate::model::{PreparedModel, Textures, WorldMesh};
use crate::motion;
use crate::pose::pose;
use crate::script::{self, Script};
use glam::{Mat4, Vec3};
use std::collections::HashMap;

const ARTICLE_SIZE: usize = 0x18;
const ATTRIBUTES_SIZE: usize = 0x84;
const STATE_SIZE: u32 = 0x10;
const MODEL_SIZE: usize = 0x10;
/// More articles or states than this in one list is a damaged file.
const MAX_LIST: usize = 256;

/// One state of an article: its joint animation, if it has one (a state without one leaves the
/// model in its rest pose), and its script (the state's +0xC: hitboxes and values its code reads).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StateAnimation {
    pub joints: Option<JointAnimation>,
    pub script: Script,
}

/// A particle generator an item's animation starts on a joint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ItemEmit {
    pub joint: usize,
    /// Frames into the state.
    pub at: u32,
    pub id: u32,
}

/// The track type starting particles (`HSD_A_J_PTCL`; see [`crate::effects::Emit`]).
const TRACK_PTCL: u8 = 0x28;

impl StateAnimation {
    /// The generators its animation starts up to `age` frames into the state (again each time it
    /// loops).
    pub fn emits(&self, age: u32) -> Vec<ItemEmit> {
        let Some(a) = &self.joints else {
            return Vec::new();
        };
        let mut keys = Vec::new();
        for (joint, tracks) in a.tree.nodes.iter().enumerate() {
            for t in tracks.iter().filter(|t| t.kind == TRACK_PTCL) {
                keys.extend(
                    t.keys
                        .iter()
                        .map(|k| (joint, k.frame - t.start, k.value.to_bits() >> 6)),
                );
            }
        }
        if keys.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for f in 0..=age.min(MAX_EMIT_AGE) {
            // the frame it plays, and the one before it (another round: before its start)
            let now = a.frame_at(f as f32);
            let before = if f == 0 { -1.0 } else { a.frame_at(f as f32 - 1.0) };
            let before = if before > now { -1.0 } else { before };
            for &(joint, frame, id) in &keys {
                let k = frame.max(0.0);
                if k > before && k <= now {
                    out.push(ItemEmit { joint, at: f, id });
                }
            }
        }
        out
    }
}

/// How long an item's state is searched for the particles it starts (frames).
const MAX_EMIT_AGE: u32 = 1200;

/// An article: an item's model, scale and states.
#[derive(Clone, Debug)]
pub struct Article {
    pub tree: JointTree,
    /// The common attributes' model scale (+0x60), 1 when absent or absurd.
    pub scale: f32,
    /// The common attributes' second byte has 0x20: the item is turned to face the way it faces
    /// (as melee-3d-viewer, MIT, reads it). Items without attributes turn.
    pub turns: bool,
    /// One per state of the replay's item (see [`StateEntries`]); as parsed, the article's list.
    pub states: Vec<StateAnimation>,
    /// The joint the item is held by (`SBM_ItemModel` +8), 0 when out of range.
    pub held_by: usize,
    /// How a hand holds it.
    pub in_hand: crate::wardrobe::InHand,
}

/// The pointers of a pointer list at `list` (an `SBM_ArticlePointer`): as many words as fit before
/// the next structure, `None` where a word isn't a pointer.
pub fn pointer_list(a: &Archive, list: u32) -> Vec<Option<u32>> {
    let n = (a.extent(list) / 4).min(MAX_LIST);
    (0..n as u32)
        .map(|i| list.checked_add(i * 4).and_then(|at| a.ptr(at).ok().flatten()))
        .collect()
}

impl Article {
    /// Read the article at `at`; `Ok(None)` when it has no model (some articles are only data).
    pub fn parse(a: &Archive, at: u32) -> Result<Option<Article>> {
        a.bytes(at, ARTICLE_SIZE)?;
        let Some(model) = a.ptr(at + 0x10)? else {
            return Ok(None);
        };
        a.bytes(model, MODEL_SIZE)?;
        let Some(root) = a.ptr(model)? else {
            return Ok(None);
        };
        let tree = load_joint(a, root)?;
        let (scale, turns, in_hand) = match a.ptr(at)? {
            Some(attrs) => {
                a.bytes(attrs, ATTRIBUTES_SIZE)?;
                let s = a.f32(attrs + 0x60)?;
                let s = if s.is_finite() && s > 0.01 && s < 20.0 {
                    s
                } else {
                    1.0
                };
                let first = a.u8(attrs)?;
                let in_hand = crate::wardrobe::InHand {
                    hold: first & 7,
                    heavy: first & 0x80 != 0,
                };
                (s, a.u8(attrs + 1)? & 0x20 != 0, in_hand)
            }
            None => (1.0, true, Default::default()),
        };
        let held_by = usize::try_from(a.i32(model + 0x08)?)
            .ok()
            .filter(|&j| j < tree.joints.len())
            .unwrap_or(0);
        let mut states = Vec::new();
        if let Some(list) = a.ptr(at + 0x0c)? {
            let n = (a.extent(list) / STATE_SIZE as usize).min(MAX_LIST);
            for i in 0..n as u32 {
                let s = list + i * STATE_SIZE;
                // an animation that doesn't parse is left out, not the whole item
                let joints = match a.ptr(s)? {
                    Some(j) => JointAnimation::parse(a, j).ok(),
                    None => None,
                };
                let script = match a.ptr(s + 0x0c)? {
                    Some(at) => script::parse_item(a, at),
                    None => Script::default(),
                };
                states.push(StateAnimation { joints, script });
            }
        }
        Ok(Some(Article {
            tree,
            scale,
            turns,
            states,
            held_by,
            in_hand,
        }))
    }
}

/// Which entry of its article's state list each state of an item uses.
///
/// The replay's item state is a place in a table of the game's program (the item's logic table
/// starts with a pointer to it: 0x10 bytes per state, the entry first); -1: none, no animation
/// and no script. Read from the user's own executable.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StateEntries {
    by_kind: HashMap<u16, Vec<Option<usize>>>,
}

/// The items' logic tables in Melee NTSC 1.02: load address, first item type, how many.
const LOGIC_TABLES: [(u32, u16, u16); 2] = [(0x803F_14C4, 0, 0x2B), (0x803F_3100, 0x2B, 118)];
const LOGIC_SIZE: u32 = 0x3C;
/// More states than this in one table is another table read past the end.
const MAX_STATES: u32 = 40;

impl StateEntries {
    /// Read the tables; empty when the executable isn't Melee NTSC 1.02's. A table's length
    /// isn't stored: it ends where an entry can't be one, and may run on into the next (no
    /// replay has such a state).
    pub fn from_dol(dol: &[u8]) -> StateEntries {
        let mut out = StateEntries::default();
        let Ok(secs) = motion::sections(dol) else {
            return out;
        };
        let word = |va: u32| motion::read(dol, &secs, va, 4).and_then(|b| motion::be32(b, 0));
        for (table, first, n) in LOGIC_TABLES {
            for i in 0..n {
                let Some(states) = word(table + u32::from(i) * LOGIC_SIZE).filter(|&p| p != 0) else {
                    continue;
                };
                let entry = |k: u32| {
                    let id = word(states.checked_add(k * STATE_SIZE)?)? as i32;
                    (-1..MAX_LIST as i32)
                        .contains(&id)
                        .then(|| usize::try_from(id).ok())
                };
                let entries: Vec<_> = (0..MAX_STATES).map_while(entry).collect();
                if !entries.is_empty() {
                    out.by_kind.insert(first + i, entries);
                }
            }
        }
        out
    }

    /// The states of item type `kind` in the replay's order, from its article's list `list`
    /// (unchanged when the type isn't in the table).
    fn arrange(&self, kind: u16, list: Vec<StateAnimation>) -> Vec<StateAnimation> {
        let Some(entries) = self.by_kind.get(&kind) else {
            return list;
        };
        let entry = |e: &Option<usize>| e.and_then(|i| list.get(i).cloned()).unwrap_or_default();
        entries.iter().map(entry).collect()
    }
}

/// Where an item type's model is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// Index into `ItCo.dat`'s common item list.
    Common(usize),
    /// Article `index` of the fighter with file code `code` (`PlFx.dat`). Kirby's copies' files
    /// (`PlKbCpFx.dat`) are named by their whole code (`KbCpFx`).
    Article { code: &'static str, index: usize },
}

impl Source {
    /// The game file the model is in.
    pub fn file(&self) -> String {
        match self {
            Source::Common(_) => COMMON_FILE.to_owned(),
            Source::Article { code, .. } => format!("Pl{code}.dat"),
        }
    }
}

/// The common items' file.
pub const COMMON_FILE: &str = "ItCo.dat";
/// The last common item id whose article is in `ItCo.dat`'s list.
const LAST_COMMON: u16 = 0x2a;

/// Which model draws item type `kind` (the replay's item id, as the Slippi spec's list and Slippi
/// Lab's MIT transcription of it name them), `None` for the ones not drawn yet.
///
/// The common items (0x00–0x2A) are their position in `ItCo.dat`'s list (HSDLib's script editor
/// loads items by that index too). For fighters' projectiles the article index is our own
/// matching: each article's model and state count were checked against the item's name and the
/// states replays show (see the plan's notes); melee-3d-viewer (MIT) has the same indices.
pub fn source(kind: u16) -> Option<Source> {
    let art = |code, index| Some(Source::Article { code, index });
    match kind {
        0..=LAST_COMMON => Some(Source::Common(usize::from(kind))),
        0x30 => art("Mr", 0), // Mario's fireball
        0x31 => art("Dr", 1), // Dr. Mario's pill
        0x32 => art("Kb", 0), // Kirby's Final Cutter wave
        0x33 => art("Kb", 1), // Kirby's hammer
        0x36 => art("Fx", 0), // Fox's laser
        0x37 => art("Fc", 0), // Falco's laser
        0x38 => art("Fx", 2), // Fox's Illusion and Falco's Phantasm: the afterimage
        0x39 => art("Fc", 3),
        0x3a => art("Lk", 0), // Link's bomb
        0x3b => art("Cl", 0), // Young Link's bomb
        0x3c => art("Lk", 1), // boomerangs
        0x3d => art("Cl", 1),
        0x3e => art("Lk", 2), // hookshots
        0x3f => art("Cl", 2),
        0x40 => art("Lk", 3), // arrows
        0x41 => art("Cl", 3),
        0x42 => art("Ns", 0), // PK Fire
        0x43 => art("Ns", 1), // PK Fire's pillar
        0x44 => art("Ns", 2), // PK Flash
        0x45 => art("Ns", 3), // PK Thunder
        0x46 => art("Ns", 4), // PK Thunder's trail
        0x47 => art("Ns", 5),
        0x48 => art("Ns", 6),
        0x49 => art("Ns", 7),
        0x4a => art("Fx", 1), // blasters
        0x4b => art("Fc", 1),
        0x4c => art("Lk", 4), // bows
        0x4d => art("Cl", 4),
        0x4e => art("Ns", 8), // PK Flash's explosion
        0x4f => art("Sk", 0), // Sheik's needles, thrown
        0x50 => art("Sk", 1), // and held
        0x51 => art("Pk", 0), // Pikachu's Thunder
        0x52 => art("Pc", 0), // Pichu's
        0x53 => art("Mr", 2), // Mario's cape
        0x54 => art("Dr", 3), // Dr. Mario's sheet
        0x56 => art("Ys", 0), // Yoshi's egg, thrown
        0x59 => art("Pk", 1), // Thunder Jolt
        0x5a => art("Pk", 2),
        0x5b => art("Pc", 1),
        0x5c => art("Pc", 2),
        0x5d => art("Ss", 0),  // Samus's bomb
        0x5e => art("Ss", 1),  // charge shot
        0x5f => art("Ss", 2),  // missile
        0x63 => art("Pe", 1),  // Peach's turnip
        0x65 => art("Ns", 9),  // Ness's bat
        0x66 => art("Ns", 10), // yo-yo
        0x67 => art("Pe", 2),  // Peach's parasol
        0x68 => art("Pe", 3),  // Toad
        0x69 => art("Lg", 0),  // Luigi's fireball
        0x6a => art("Pp", 0),  // the Ice Climbers' ice
        0x6f => art("Pe", 4),  // Toad's spores
        0x70 => art("Mt", 1),  // Mewtwo's Shadow Ball
        0x6e => art("Mt", 0),  // Disable
        0x72 => art("Gw", 0),  // Mr. Game & Watch's props
        0x73 => art("Gw", 1),
        0x74 => art("Gw", 2),
        0x75 => art("Gw", 3),
        0x76 => art("Gw", 4),
        0x77 => art("Gw", 5),
        0x78 => art("Gw", 6),
        0x79 => art("Gw", 7),
        0x7a => art("Gw", 8),
        0x7c => art("Gw", 9),
        0x7b => art("Cl", 5), // Young Link's milk
        _ => None,
    }
}

/// An article ready to pose: the model's visible meshes decoded once.
#[derive(Clone, Debug)]
pub struct ItemModel {
    pub article: Article,
    pub prepared: PreparedModel,
    pub textures: Textures,
}

/// How an item was posed for one frame.
#[derive(Clone, Debug)]
pub struct PosedItem {
    pub meshes: Vec<WorldMesh>,
    /// The state's animation was used (else the rest pose: a state without one, or a state past
    /// the end of the article's list).
    pub animated: bool,
}

impl ItemModel {
    pub fn new(a: &Archive, article: Article) -> Result<ItemModel> {
        let mut textures = Textures::default();
        let prepared = PreparedModel::with_hidden(a, &article.tree, &mut textures, &|_| true)?;
        Ok(ItemModel {
            article,
            prepared,
            textures,
        })
    }

    /// The joint values of the item in state `state`, `age` frames into it.
    ///
    /// The state's animation plays from its first frame (looping when the animation says so);
    /// a state without one shows the rest pose.
    pub fn srt(&self, state: u8, age: f32) -> (Vec<Srt>, bool) {
        let tree = &self.article.tree;
        match self
            .article
            .states
            .get(usize::from(state))
            .and_then(|s| s.joints.as_ref())
        {
            Some(j) => (j.tree.pose(tree, j.frame_at(age)), true),
            None => (rest_pose(tree), false),
        }
    }

    /// Per joint, whether its meshes are drawn in state `state`, `age` frames into it: as
    /// [`hidden_joints`] says with the state's visibility tracks. Items such as Mr. Game &
    /// Watch's props switch their pictures this way.
    pub fn visible(&self, state: u8, age: f32) -> Vec<bool> {
        let tree = &self.article.tree;
        let n = tree.joints.len();
        let (mut node, mut branch) = (vec![None; n], vec![None; n]);
        let anim = self
            .article
            .states
            .get(usize::from(state))
            .and_then(|s| s.joints.as_ref());
        if let Some(j) = anim {
            let f = j.frame_at(age);
            for (k, tracks) in j.tree.nodes.iter().enumerate().take(n) {
                let value = |kind: u8| {
                    let t = tracks.iter().rev().find(|t| t.kind == kind)?;
                    Some(t.sample(f)).filter(|x| x.is_finite()).map(|x| x > 0.5)
                };
                (node[k], branch[k]) = (value(jtrack::NODE), value(jtrack::BRANCH));
            }
        }
        hidden_joints(tree, &node, &branch).iter().map(|h| !h).collect()
    }

    /// Every joint's world matrix for the item in state `state`, `age` frames into it, at
    /// `place` (as [`ItemModel::pose`] takes it).
    pub fn joints(&self, state: u8, age: f32, place: Mat4) -> Vec<Mat4> {
        let (srt, _) = self.srt(state, age);
        let place = place * Mat4::from_scale(Vec3::splat(self.article.scale));
        pose(&self.article.tree, &srt, place)
    }

    /// The item in state `state`, `age` frames into it, at `place` (its position and facing; the
    /// article's scale is applied here). Meshes of joints not shown (see [`ItemModel::visible`])
    /// keep their place in the list but are collapsed to a point, so the list's layout stays the
    /// same from frame to frame.
    pub fn pose(&self, state: u8, age: f32, place: Mat4) -> PosedItem {
        let (srt, animated) = self.srt(state, age);
        let place = place * Mat4::from_scale(Vec3::splat(self.article.scale));
        let tree = &self.article.tree;
        let visible = self.visible(state, age);
        let mut meshes = self.prepared.pose_with(tree, &srt, &pose(tree, &srt, place));
        for m in &mut meshes {
            if !visible.get(m.joint).copied().unwrap_or(true) {
                m.pos.fill(0.0);
            }
        }
        PosedItem { meshes, animated }
    }
}

/// The item models a replay needs, by item type. Each game file is read once.
#[derive(Debug, Default)]
pub struct ItemLibrary {
    pub models: HashMap<u16, ItemModel>,
}

/// Why an item type isn't drawn.
#[derive(Debug)]
pub enum Skipped {
    /// Not in [`source`]'s table.
    Unknown(u16),
    /// Its file is missing or damaged.
    File(u16, LoadError),
    /// The file has no model for it.
    NoModel(u16, Source),
}

impl std::fmt::Display for Skipped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Skipped::Unknown(k) => write!(f, "item {k:#04x}: no model known for it"),
            Skipped::File(k, e) => write!(f, "item {k:#04x}: {e}"),
            Skipped::NoModel(k, s) => write!(f, "item {k:#04x}: {} has no model for it ({s:?})", s.file()),
        }
    }
}

/// An archive and the article list in it, read once per file.
struct ListFile {
    archive: Archive,
    list: Vec<Option<u32>>,
}

fn list_file(files: &mut GameFiles, s: &Source) -> std::result::Result<ListFile, LoadError> {
    let name = s.file();
    let damaged = |source| LoadError::Damaged {
        file: name.clone(),
        source,
    };
    match s {
        Source::Common(_) => {
            let bytes = files.read(&name).map_err(|e| LoadError::read(&name, e))?;
            let archive = Archive::parse(&bytes).map_err(damaged)?;
            let root = archive
                .public("itPublicData")
                .ok_or_else(|| damaged(HsdError::NotAnArchive("no itPublicData".into())))?;
            let list = archive.ptr(root + 0x04).map_err(damaged)?;
            let list = list.map(|l| pointer_list(&archive, l)).unwrap_or_default();
            Ok(ListFile { archive, list })
        }
        Source::Article { .. } => {
            let data = FighterData::load(files, &name)?;
            let list = data.article_list().map_err(damaged)?;
            Ok(ListFile {
                archive: data.archive,
                list,
            })
        }
    }
}

impl ItemLibrary {
    /// The effect files the items' animations take their particles from, as places in the
    /// game's list.
    pub fn particle_files(&self) -> Vec<usize> {
        let mut out: Vec<usize> = self
            .models
            .values()
            .flat_map(|m| &m.article.states)
            .filter_map(|s| s.joints.as_ref())
            .flat_map(|a| a.tree.nodes.iter().flatten())
            .filter(|t| t.kind == TRACK_PTCL)
            .flat_map(|t| &t.keys)
            .map(|k| (k.value.to_bits() >> 6) as usize / 1000)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Load the models of the item types `kinds`. Types without a model (unknown, a missing or
    /// damaged file, an article without one) are skipped and returned, never an error.
    pub fn load(files: &mut GameFiles, kinds: impl IntoIterator<Item = u16>) -> (ItemLibrary, Vec<Skipped>) {
        let mut out = ItemLibrary::default();
        let mut skipped = Vec::new();
        let mut opened: HashMap<String, std::result::Result<ListFile, String>> = HashMap::new();
        let entries = files
            .read_dol()
            .map(|d| StateEntries::from_dol(&d))
            .unwrap_or_default();
        let mut kinds: Vec<u16> = kinds.into_iter().collect();
        kinds.sort_unstable();
        kinds.dedup();
        for kind in kinds {
            let Some(s) = source(kind) else {
                skipped.push(Skipped::Unknown(kind));
                continue;
            };
            let name = s.file();
            let file = match opened.get(&name) {
                Some(f) => f,
                None => {
                    let f = list_file(files, &s);
                    if let Err(e) = &f {
                        let msg = e.to_string();
                        skipped.push(Skipped::File(kind, rebuild(e, &name)));
                        opened.insert(name.clone(), Err(msg));
                        continue;
                    }
                    opened.entry(name.clone()).or_insert(f.map_err(|e| e.to_string()))
                }
            };
            let file = match file {
                Ok(f) => f,
                Err(e) => {
                    skipped.push(Skipped::File(
                        kind,
                        LoadError::Damaged {
                            file: name.clone(),
                            source: HsdError::Malformed(e.clone()),
                        },
                    ));
                    continue;
                }
            };
            let index = match s {
                Source::Common(i) | Source::Article { index: i, .. } => i,
            };
            let article = file.list.get(index).copied().flatten();
            let model = article.and_then(|at| match Article::parse(&file.archive, at) {
                Ok(Some(mut art)) => {
                    art.states = entries.arrange(kind, art.states);
                    ItemModel::new(&file.archive, art).ok()
                }
                _ => None,
            });
            match model {
                Some(m) => {
                    out.models.insert(kind, m);
                }
                None => skipped.push(Skipped::NoModel(kind, s)),
            }
        }
        (out, skipped)
    }
}

/// A copy of a load error for the first item that hit it (`LoadError` isn't `Clone`).
fn rebuild(e: &LoadError, name: &str) -> LoadError {
    match e {
        LoadError::Missing(n) => LoadError::Missing(n.clone()),
        LoadError::Read { .. } => LoadError::Damaged {
            file: name.to_owned(),
            source: HsdError::Malformed(e.to_string()),
        },
        LoadError::Damaged { file, source } => LoadError::Damaged {
            file: file.clone(),
            source: source.clone(),
        },
    }
}

impl FighterData {
    /// The fighter's article list (`ftData` +0x48, HSDLib's `SBM_FighterData.Articles`): each
    /// article's offset, `None` for an empty slot. Empty when the file has none.
    pub fn article_list(&self) -> Result<Vec<Option<u32>>> {
        let a = &self.archive;
        let Some(root) = a.public(&self.root_name) else {
            return Ok(Vec::new());
        };
        Ok(match a.ptr(root + 0x48)? {
            Some(list) => pointer_list(a, list),
            None => Vec::new(),
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::hsd::scene::jflag;

    #[test]
    fn states_use_the_entries_of_the_games_table() {
        // one data section over the first logic table, whose item 0 has the states -1, 0, 0
        let base = LOGIC_TABLES[0].0;
        let mut data = vec![0u8; 0x1000];
        let states = 0x800u32;
        data[..4].copy_from_slice(&(base + states).to_be_bytes());
        for (k, id) in [-1i32, 0, 0, 9999].into_iter().enumerate() {
            let at = states as usize + k * STATE_SIZE as usize;
            data[at..at + 4].copy_from_slice(&id.to_be_bytes());
        }
        let mut dol = vec![0u8; 0x100];
        dol[0x1C..0x20].copy_from_slice(&0x100u32.to_be_bytes());
        dol[0x48 + 0x1C..0x48 + 0x20].copy_from_slice(&base.to_be_bytes());
        dol[0x90 + 0x1C..0x90 + 0x20].copy_from_slice(&0x1000u32.to_be_bytes());
        dol.extend(data);
        let t = StateEntries::from_dol(&dol);
        assert_eq!(t.by_kind.get(&0), Some(&vec![None, Some(0), Some(0)]));
        let one = StateAnimation {
            joints: None,
            script: Script {
                events: vec![(3.0, script::Event::HitboxesOff)],
                ..Script::default()
            },
        };
        let got = t.arrange(0, vec![one.clone()]);
        assert_eq!(got, vec![StateAnimation::default(), one.clone(), one.clone()]);
        // a type the table doesn't have keeps its list
        assert_eq!(t.arrange(5, vec![one.clone()]), vec![one]);
        assert_eq!(StateEntries::from_dol(&[]), StateEntries::default());
    }

    use crate::animjoint::tests::anim_tree;
    use crate::hsd::archive::tests::{Builder, fuzz};

    /// A joint with no meshes.
    fn joint(b: &mut Builder) -> u32 {
        let j = b.alloc(0x40);
        b.put_f32(j + 0x20, 1.0);
        b.put_f32(j + 0x24, 1.0);
        b.put_f32(j + 0x28, 1.0);
        j
    }

    /// An article with a one-joint model, scale 2, turning, and two states: the first animated.
    fn article(b: &mut Builder) -> u32 {
        article_parts(b).0
    }

    /// [`article`], its root joint and its state list.
    fn article_parts(b: &mut Builder) -> (u32, u32, u32) {
        let art = b.alloc(ARTICLE_SIZE);
        let attrs = b.alloc(ATTRIBUTES_SIZE);
        b.put_bytes(attrs, &[0, 0x20]);
        b.put_f32(attrs + 0x60, 2.0);
        b.put_ptr(art, attrs);
        let model = b.alloc(MODEL_SIZE);
        let root = joint(b);
        b.put_ptr(model, root);
        b.put_u32(model + 8, 7);
        b.put_ptr(art + 0x10, model);
        let states = b.alloc(2 * STATE_SIZE as usize);
        let anim = anim_tree(b);
        b.put_ptr(states, anim);
        b.put_ptr(art + 0x0c, states);
        // something after the state list, so it is two long
        let after = b.alloc(4);
        b.put_ptr(art + 0x14, after);
        (art, root, states)
    }

    /// The model of [`article`].
    pub(crate) fn one_joint_model() -> ItemModel {
        let mut b = Builder::default();
        let art = article(&mut b);
        let built = b.build();
        let a = Archive::parse(&built).unwrap();
        ItemModel::new(&a, Article::parse(&a, art).unwrap().unwrap()).unwrap()
    }

    #[test]
    fn reads_an_article_as_hsdlib_describes_it() {
        let mut b = Builder::default();
        let art = article(&mut b);
        let built = b.build();
        let a = Archive::parse(&built).unwrap();
        let art = Article::parse(&a, art).unwrap().unwrap();
        assert_eq!(art.scale, 2.0);
        assert!(art.turns);
        assert_eq!(art.held_by, 0, "joint 7 isn't in a one-joint model");
        assert_eq!(art.states.len(), 2);
        assert!(art.states[0].joints.is_some());
        assert!(art.states[1].joints.is_none());
        let m = ItemModel::new(&a, art).unwrap();
        // state 0 moves joint 0 along x (the test tree's root track), state 1 is the rest pose
        let (srt, animated) = m.srt(0, 5.0);
        assert!(animated);
        assert_eq!(srt[0].trans[0], 5.0);
        let (srt, animated) = m.srt(1, 5.0);
        assert!(!animated);
        assert_eq!(srt[0].trans[0], 0.0);
        assert!(!m.srt(200, 0.0).1);
    }

    #[test]
    fn an_animation_starts_particles_each_time_round() {
        let mut b = Builder::default();
        let anim = anim_tree(&mut b);
        let built = b.build();
        let a = Archive::parse(&built).unwrap();
        let mut joints = JointAnimation::parse(&a, anim).unwrap();
        let t = joints.tree.nodes[0][0].clone();
        let len = joints.tree.frame_count as u32;
        assert!(len > 1);
        let first = crate::anim::Key {
            frame: 0.0,
            value: f32::from_bits(0x3EA << 6 | 1),
            ..t.keys[0]
        };
        joints.tree.nodes[0] = vec![crate::anim::Track {
            kind: TRACK_PTCL,
            start: 0.0,
            keys: vec![first],
        }];
        let s = StateAnimation {
            joints: Some(joints),
            script: Script::default(),
        };
        let e = s.emits(0);
        assert_eq!(
            e,
            [ItemEmit {
                joint: 0,
                at: 0,
                id: 0x3EA
            }]
        );
        assert!(!s.emits(len * 3).is_empty());
        assert!(s.emits(len * 3).iter().all(|e| e.id == 0x3EA));
    }

    #[test]
    fn branch_tracks_show_hidden_joints() {
        let mut b = Builder::default();
        let (art, root, states) = article_parts(&mut b);
        // hide the root joint (JOBJ flags at +4) and give state 1 a branch track on it that
        // goes from 0 (hidden) at frame 0 to 10 at frame 10
        b.put_u32(root + 4, jflag::HIDDEN);
        let anim = b.alloc(0x14);
        let aobj = b.alloc(0x10);
        b.put_f32(aobj + 4, 10.0);
        let t = crate::animjoint::tests::tracks(&mut b, jtrack::BRANCH);
        b.put_ptr(aobj + 8, t);
        b.put_ptr(anim + 8, aobj);
        b.put_ptr(states + STATE_SIZE, anim);
        let built = b.build();
        let a = Archive::parse(&built).unwrap();
        let m = ItemModel::new(&a, Article::parse(&a, art).unwrap().unwrap()).unwrap();
        assert_eq!(m.visible(0, 0.0), [false], "no branch track: the flag decides");
        assert_eq!(m.visible(1, 0.0), [false]);
        assert_eq!(m.visible(1, 5.0), [true]);
    }

    #[test]
    fn an_article_without_a_model_is_none() {
        let mut b = Builder::default();
        let art = b.alloc(ARTICLE_SIZE);
        let built = b.build();
        let a = Archive::parse(&built).unwrap();
        assert!(Article::parse(&a, art).unwrap().is_none());
    }

    #[test]
    fn pointer_lists_stop_at_the_next_structure() {
        let mut b = Builder::default();
        let list = b.alloc(12);
        let x = b.alloc(4);
        b.put_ptr(list, x);
        b.put_ptr(list + 8, x);
        let built = b.build();
        let a = Archive::parse(&built).unwrap();
        assert_eq!(pointer_list(&a, list), vec![Some(x), None, Some(x)]);
    }

    #[test]
    fn item_ids_map_to_sources() {
        assert_eq!(source(0x00), Some(Source::Common(0)));
        assert_eq!(source(0x2a), Some(Source::Common(0x2a)));
        assert_eq!(source(0x36), Some(Source::Article { code: "Fx", index: 0 }));
        assert_eq!(source(0x36).unwrap().file(), "PlFx.dat");
        assert_eq!(source(0).unwrap().file(), COMMON_FILE);
        assert_eq!(source(0xa0), None, "Pokémon aren't drawn yet");
        assert_eq!(source(0xffff), None);
    }

    #[test]
    fn damaged_articles_never_panic() {
        let mut b = Builder::default();
        let art = article(&mut b);
        b.public("item_data", art);
        fuzz(&b, |a| {
            if let Some(&(_, at)) = a.publics.first()
                && let Ok(Some(art)) = Article::parse(a, at)
                && let Ok(m) = ItemModel::new(a, art)
            {
                for s in 0..3 {
                    m.pose(s, 4.0, Mat4::IDENTITY);
                }
            }
            if let Some(&(_, at)) = a.publics.first() {
                pointer_list(a, at);
            }
        });
    }

    /// Every item model the table names, from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn real_items_when_available() {
        let Some(mut files) = GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let kinds: Vec<u16> = (0..=0xff).filter(|&k| source(k).is_some()).collect();
        let (lib, skipped) = ItemLibrary::load(&mut files, kinds.iter().copied());
        for s in &skipped {
            eprintln!("skipped: {s}");
        }
        for (k, m) in {
            let mut v: Vec<_> = lib.models.iter().collect();
            v.sort_by_key(|(k, _)| **k);
            v
        } {
            let animated = m.article.states.iter().filter(|s| s.joints.is_some()).count();
            let p = m.pose(0, 3.0, Mat4::IDENTITY);
            assert!(
                p.meshes.iter().all(|w| w.pos.iter().all(|v| v.is_finite())),
                "{k:#x}"
            );
            eprintln!(
                "{k:#04x} {:?}: {} joints ({} hidden, {} shown in state 0), {} dobjs, {} meshes, scale {}, {} states ({animated} animated)",
                source(*k),
                m.article.tree.joints.len(),
                m.article
                    .tree
                    .joints
                    .iter()
                    .filter(|j| j.flags & jflag::HIDDEN != 0)
                    .count(),
                m.visible(0, 3.0).iter().filter(|v| **v).count(),
                m.article.tree.dobjs.len(),
                m.prepared.meshes.len(),
                m.article.scale,
                m.article.states.len()
            );
        }
        // the lasers, Peach's turnip and the common items' capsule are there on every disc
        for k in [0x00, 0x36, 0x37, 0x63] {
            assert!(lib.models.contains_key(&k), "{k:#x}");
        }
    }
}
