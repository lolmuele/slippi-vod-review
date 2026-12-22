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
use crate::chain::{self, Animated};
use crate::effects::hits::Hurtbox;
use crate::fighter::FighterData;
use crate::gamecam::SubjectBox;
use crate::hsd::aobj::{MatAnim, jtrack, load_mat_anim_joint};
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::{JObj, JointTree, jflag, load_joint};
use crate::iso::GameFiles;
use crate::look::{Change, FIRST_SPIN_AT, Look, Play, SPIN_AT, Tables, original};
use crate::material::{TexTable, animate, hidden_joints, tex_table};
use crate::model::{PreparedModel, Textures, WorldMesh};
use crate::motion;
use crate::pose::pose;
use crate::script::{self, Script};
use glam::Mat4;
use std::collections::{HashMap, HashSet};

const ARTICLE_SIZE: usize = 0x18;
const ATTRIBUTES_SIZE: usize = 0x84;
const STATE_SIZE: u32 = 0x10;
const MODEL_SIZE: usize = 0x10;
/// More articles or states than this in one list is a damaged file.
const MAX_LIST: usize = 256;
/// As many words of an article's own attributes are kept (more than any item's code reads).
const MAX_OWN: usize = 64;

/// One state of an article: its joint animation, if it has one (a state without one leaves the
/// model in its rest pose), and its script (the state's +0xC: hitboxes and values its code reads).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StateAnimation {
    pub joints: Option<JointAnimation>,
    /// Its materials' animations: per joint one for each DObj (empty: none).
    pub materials: Vec<Vec<MatAnim>>,
    pub script: Script,
}

/// How an item turns in the air by itself (the common attributes +0xC and +1, the model's
/// +0xC; `it_80274658`, `it_80274A64`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spin {
    /// How fast, in hundredths of the speed the game's code asks for.
    pub speed: f32,
    /// The axis of its joint it turns about.
    pub axis: usize,
    /// The joint that turns.
    pub joint: usize,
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

/// The camera's box around an item in `itPublicData`'s first structure: left, right, up, down.
const FRAME_BOX_AT: u32 = 0x14c;
/// The most articles one of Kirby's copy files has.
const COPY_ARTICLES: u32 = 8;
/// How long an item's state is searched for the particles it starts (frames).
const MAX_EMIT_AGE: u32 = 1200;

/// Whether the match camera keeps an item in its picture (the common attributes' second byte,
/// bits 1 and 2).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Framed {
    #[default]
    Never,
    /// Like a fighter (PK Thunder's ball).
    Always,
    /// While it is near the middle of the camera's limits (PK Flash).
    Inside,
}

/// An article: an item's model, scale and states.
#[derive(Clone, Debug)]
pub struct Article {
    pub tree: JointTree,
    /// The common attributes' model scale (+0x60), 1 when absent or absurd.
    pub scale: f32,
    /// The common attributes' second byte has 0x20: the item is turned to face the way it faces
    /// (as melee-3d-viewer, MIT, reads it). Items without attributes turn.
    pub turns: bool,
    /// Whether the camera keeps it in the picture.
    pub framed: Framed,
    pub spin: Spin,
    /// One per state of the replay's item (see [`StateEntries`]); as parsed, the article's list.
    pub states: Vec<StateAnimation>,
    /// The article's own list, whatever the states use of it.
    pub entries: Vec<StateAnimation>,
    /// Which of them each state uses.
    pub entry_of: Vec<Option<usize>>,
    /// Its own attributes (+4), word by word: numbers its code reads.
    pub own: Vec<u32>,
    /// The joint the item is held by (`SBM_ItemModel` +8), 0 when out of range.
    pub held_by: usize,
    /// Where it can be hit.
    pub hurtboxes: Vec<Hurtbox>,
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
    /// Read the article at `at`; `Ok(None)` when it has no model. Items that are only an effect
    /// have a model without a joint: the game gives them an empty one.
    pub fn parse(a: &Archive, at: u32) -> Result<Option<Article>> {
        a.bytes(at, ARTICLE_SIZE)?;
        let Some(model) = a.ptr(at + 0x10)? else {
            return Ok(None);
        };
        a.bytes(model, MODEL_SIZE)?;
        let tree = match a.ptr(model)? {
            Some(root) => load_joint(a, root)?,
            None => JointTree {
                joints: vec![JObj::default()],
                dobjs: Vec::new(),
            },
        };
        let (scale, turns, framed, in_hand, mut spin) = match a.ptr(at)? {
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
                let speed = a.f32(attrs + 0x0c)?;
                let spin = Spin {
                    speed: if speed.is_finite() {
                        speed.clamp(-1e4, 1e4)
                    } else {
                        0.0
                    },
                    axis: match a.u8(attrs + 1)? >> 6 {
                        0 => 2,
                        1 => 0,
                        _ => 1,
                    },
                    joint: 0,
                };
                let second = a.u8(attrs + 1)?;
                let framed = match (second >> 1) & 3 {
                    0 => Framed::Never,
                    1 => Framed::Always,
                    _ => Framed::Inside,
                };
                (s, second & 0x20 != 0, framed, in_hand, spin)
            }
            None => (1.0, true, Framed::Never, Default::default(), Spin::default()),
        };
        // (so many first children down from the root)
        for _ in 0..(a.u32(model + 0x0c)? >> 6) & 3 {
            let child = tree.joints.iter().position(|j| j.parent == Some(spin.joint));
            spin.joint = child.unwrap_or(spin.joint);
        }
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
                let materials = match a.ptr(s + 0x04)? {
                    Some(at) => load_mat_anim_joint(a, at).unwrap_or_default(),
                    None => Vec::new(),
                };
                states.push(StateAnimation {
                    joints,
                    materials,
                    script,
                });
            }
        }
        let own = match a.ptr(at + 0x04)? {
            Some(o) => (0..(a.extent(o) / 4).min(MAX_OWN) as u32)
                .map_while(|i| a.u32(o + i * 4).ok())
                .collect(),
            None => Vec::new(),
        };
        let hurtboxes = match a.ptr(at + 0x08)? {
            Some(list) => Hurtbox::read_list(a, list, false).unwrap_or_default(),
            None => Vec::new(),
        };
        Ok(Some(Article {
            hurtboxes,
            tree,
            scale,
            turns,
            framed,
            spin,
            entries: states.clone(),
            entry_of: (0..states.len()).map(Some).collect(),
            own,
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
/// The state tables of the stages' own items, by type: Yoshi's Story's Shy Guys.
const STAGE_TABLES: [(u16, u32); 1] = [(0xd2, 0x803F_83F0)];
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
        let tables = LOGIC_TABLES.iter().flat_map(|&(table, first, n)| {
            (0..n).filter_map(move |i| Some((first + i, word(table + u32::from(i) * LOGIC_SIZE)?)))
        });
        for (kind, states) in tables.chain(STAGE_TABLES).filter(|t| t.1 != 0) {
            let entry = |k: u32| {
                let id = word(states.checked_add(k * STATE_SIZE)?)? as i32;
                (-1..MAX_LIST as i32)
                    .contains(&id)
                    .then(|| usize::try_from(id).ok())
            };
            let entries: Vec<_> = (0..MAX_STATES).map_while(entry).collect();
            if !entries.is_empty() {
                out.by_kind.insert(kind, entries);
            }
        }
        out
    }

    /// Put the states of an article of item type `kind` in the replay's order, from its list
    /// (unchanged when the type isn't in the table).
    fn arrange(&self, kind: u16, article: &mut Article) {
        let Some(entries) = self.by_kind.get(&kind) else {
            return;
        };
        let list = &article.entries;
        let entry = |e: &Option<usize>| e.and_then(|i| list.get(i).cloned()).unwrap_or_default();
        article.states = entries.iter().map(entry).collect();
        article.entry_of = entries.clone();
    }
}

/// Where an item type's model is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// Index into `ItCo.dat`'s common item list.
    Common(usize),
    /// Article `index` of the fighter with file code `code` (`PlFx.dat`).
    Article { code: &'static str, index: usize },
    /// Article `index` of what Kirby copies from the fighter with file code `code`
    /// (`PlKbCpFx.dat`).
    Copy { code: &'static str, index: usize },
    /// Item type `kind` of the stage in `file` (its `itemdata`).
    Stage { file: &'static str, kind: u16 },
}

impl Source {
    /// The game file the model is in.
    pub fn file(&self) -> String {
        match self {
            Source::Common(_) => COMMON_FILE.to_owned(),
            Source::Article { code, .. } => format!("Pl{code}.dat"),
            Source::Copy { code, .. } => format!("PlKbCp{code}.dat"),
            Source::Stage { file, .. } => (*file).to_owned(),
        }
    }

    /// Its place in the list its file gives ([`list_file`]).
    fn index(&self) -> usize {
        match *self {
            Source::Common(i) => i,
            Source::Article { index, .. } | Source::Copy { index, .. } => index,
            Source::Stage { kind, .. } => usize::from(kind.saturating_sub(FIRST_OF_STAGES)),
        }
    }
}

/// The first of the stages' own item types (0xD2: the first in the replays' stages).
pub const FIRST_OF_STAGES: u16 = 0xd0;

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
    let copy = |code, index| Some(Source::Copy { code, index });
    match kind {
        0..=LAST_COMMON => Some(Source::Common(usize::from(kind))),
        0x30 => art("Mr", 0), // Mario's fireball
        0x31 => art("Dr", 1), // Dr. Mario's pill
        0x32 => art("Kb", 0), // Kirby's Final Cutter wave
        0x33 => art("Kb", 1), // Kirby's hammer
        0x34 => art("Kb", 2), // the star his ability leaves as
        0x35 => art("Kb", 3), // and one from his mouth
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
        0x55 => art("Sk", 2), // Sheik's vanishing
        0x56 => art("Ys", 0), // Yoshi's egg, thrown
        0x57 => art("Ys", 2), // the one he lays with a fighter in it
        0x58 => art("Ys", 1), // the star of his bomb
        0x59 => art("Pk", 1), // Thunder Jolt
        0x5a => art("Pk", 2),
        0x5b => art("Pc", 1),
        0x5c => art("Pc", 2),
        0x5d => art("Ss", 0),  // Samus's bomb
        0x5e => art("Ss", 1),  // charge shot
        0x5f => art("Ss", 2),  // missile
        0x60 => art("Ss", 3),  // Grapple Beam
        0x61 => art("Sk", 3),  // Sheik's Chain
        0x62 => art("Pe", 0),  // Peach Bomber's blast
        0x63 => art("Pe", 1),  // Peach's turnip
        0x64 => art("Kp", 0),  // Bowser's fire
        0x65 => art("Ns", 9),  // Ness's bat
        0x66 => art("Ns", 10), // yo-yo
        0x67 => art("Pe", 2),  // Peach's parasol
        0x68 => art("Pe", 3),  // Toad
        0x69 => art("Lg", 0),  // Luigi's fireball
        0x6a => art("Pp", 0),  // the Ice Climbers' ice
        0x6b => art("Pp", 1),  // their blizzard
        0x71 => art("Pp", 2),  // the rope between them
        0x6c => art("Zd", 0),  // Zelda's Din's Fire
        0x6d => art("Zd", 1),  // and its explosion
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
        // what Kirby copies
        0x82 => copy("Mr", 0),
        0x83 => copy("Dr", 0),
        0x84 => copy("Lg", 0),
        0x85 => copy("Pp", 0),
        0x86 => copy("Pe", 0),
        0x87 => copy("Pe", 1),
        0x88 => copy("Fx", 0),
        0x89 => copy("Fc", 3),
        0x8a => copy("Fx", 1),
        0x8b => copy("Fc", 4),
        0x8c => copy("Lk", 0),
        0x8d => copy("Cl", 0),
        0x8e => copy("Lk", 1),
        0x8f => copy("Cl", 1),
        0x90 => copy("Mt", 3),
        0x91 => copy("Ns", 0),
        0x92 => copy("Ns", 1),
        0x93 => copy("Pk", 0),
        0x94 => copy("Pk", 1),
        0x95 => copy("Pc", 0),
        0x96 => copy("Pc", 1),
        0x97 => copy("Ss", 0),
        0x98 => copy("Sk", 0),
        0x99 => copy("Sk", 1),
        0x9a => copy("Kp", 0),
        0x9b => copy("Gw", 5),
        0x9c => copy("Gw", 6),
        0x9d => copy("Ys", 5),
        // Yoshi's Story's Shy Guys
        0xd2 => Some(Source::Stage {
            file: "GrSt.dat",
            kind,
        }),
        _ => None,
    }
}

/// An article ready to pose: the model's visible meshes decoded once.
#[derive(Clone, Debug)]
pub struct ItemModel {
    pub article: Article,
    pub prepared: PreparedModel,
    pub textures: Textures,
    /// Per mesh: its joint and its DObj's place in the joint's list (to find its animation).
    mesh_mat: Vec<Option<(usize, usize)>>,
    /// The pictures of the texture animations, by list entry, joint and DObj.
    pictures: HashMap<(usize, usize, usize), Vec<TexTable>>,
    /// Numbers of the items' code (see [`crate::look`]).
    pub tables: Tables,
    /// The spin falling items ask for (degrees a frame).
    pub falling_spin: f32,
    /// The spin items are made with, in degrees a frame.
    pub first_spin: f32,
    /// Models that go with it: a boomerang's and an arrow's trail, a chain's links.
    pub ghosts: Vec<ItemModel>,
}

/// How an item was posed for one frame.
#[derive(Clone, Debug)]
pub struct PosedItem {
    pub meshes: Vec<WorldMesh>,
    /// The state's animation was used (else the rest pose: a state without one, or a state past
    /// the end of the article's list).
    pub animated: bool,
}

/// The joints of a prop of Mr. Game & Watch's that its outline is drawn with: the second list of
/// the structure its article's attributes start with (a count of 16 bits, then one byte a joint;
/// the first list is the joints of the body).
fn outline_joints(a: &Archive, article: u32) -> Option<HashSet<usize>> {
    let lists = a.ptr(a.ptr(article.checked_add(0x04)?).ok()??).ok()??;
    let n = usize::from(a.u16(lists.checked_add(0x08)?).ok()?);
    let list = a.ptr(lists.checked_add(0x0c)?).ok()??;
    Some(a.bytes(list, n).ok()?.iter().map(|&j| usize::from(j)).collect())
}

impl ItemModel {
    pub fn new(a: &Archive, article: Article) -> Result<ItemModel> {
        ItemModel::outlined(a, article, &HashSet::new())
    }

    /// As [`ItemModel::new`], with what hangs off the joints `shells` as its outline.
    fn outlined(a: &Archive, article: Article, shells: &HashSet<usize>) -> Result<ItemModel> {
        let mut textures = Textures::default();
        let mut prepared = PreparedModel::with_hidden(a, &article.tree, &mut textures, &|_| true)?;
        prepared.outline(&|m| shells.contains(&m.joint));
        let mesh_mat = prepared
            .meshes
            .iter()
            .map(|m| {
                let j = article.tree.joints.get(m.joint)?;
                let k = j.dobjs.iter().position(|&d| d == m.dobj)?;
                Some((m.joint, k))
            })
            .collect();
        let mut pictures = HashMap::new();
        for (e, entry) in article.entries.iter().enumerate() {
            for (j, list) in entry.materials.iter().enumerate() {
                for (k, ma) in list.iter().enumerate().filter(|(_, ma)| !ma.tex.is_empty()) {
                    let t = ma.tex.iter().map(|t| tex_table(a, t, &mut textures)).collect();
                    pictures.insert((e, j, k), t);
                }
            }
        }
        Ok(ItemModel {
            article,
            prepared,
            textures,
            mesh_mat,
            pictures,
            tables: Tables::default(),
            falling_spin: 0.0,
            first_spin: 0.0,
            ghosts: Vec::new(),
        })
    }

    /// The entry of the article's list that plays in state `state` looking like `look`.
    fn entry(&self, state: u8, look: &Look) -> Option<(usize, &StateAnimation)> {
        let i = match look.play {
            Play::State => self.article.entry_of.get(usize::from(state)).copied().flatten()?,
            Play::Entry(i) => i,
        };
        Some((i, self.article.entries.get(i)?))
    }

    /// The joint values of the item in state `state` looking like `look` (its root with the item's
    /// size), and whether they are animated.
    ///
    /// The animation plays from its first frame (looping when the animation says so); a state
    /// without one shows the rest pose.
    pub fn srt(&self, state: u8, look: &Look) -> (Vec<Srt>, bool) {
        let tree = &self.article.tree;
        let anim = self.entry(state, look).and_then(|(_, s)| s.joints.as_ref());
        let mut srt = match anim {
            Some(j) => j.tree.pose(tree, j.frame_at(look.clock)),
            None => rest_pose(tree),
        };
        // the item's size is its root's, and so is its place, whatever the model says
        if let Some(root) = srt.first_mut() {
            let size = self.article.scale;
            root.trans = [0.0; 3];
            root.scale = look.size.map_or(root.scale.map(|x| x * size), |s| s.to_array());
        }
        for &(j, change) in &look.changes {
            let Some(s) = srt.get_mut(j) else { continue };
            match change {
                Change::Turn(a, v) => s.rot[a] += v,
                Change::TurnTo(a, v) => s.rot[a] = v,
                Change::Move(a, v) => s.trans[a] += v,
                Change::MoveTo(a, v) => s.trans[a] = v,
                Change::Mirror(v) => s.trans = s.trans.map(|x| x * v),
                Change::Size(a, v) => s.scale[a] = v,
                Change::SizeAll(v) => s.scale = [v; 3],
            }
        }
        (srt, anim.is_some())
    }

    /// Per joint, whether its meshes are drawn in state `state` looking like `look`: as
    /// [`hidden_joints`] says with the animation's visibility tracks, less the ones the look
    /// hides. Items such as Mr. Game & Watch's props switch their pictures this way.
    pub fn visible(&self, state: u8, look: &Look) -> Vec<bool> {
        let tree = &self.article.tree;
        let n = tree.joints.len();
        let (mut node, mut branch) = (vec![None; n], vec![None; n]);
        if let Some(j) = self.entry(state, look).and_then(|(_, s)| s.joints.as_ref()) {
            let f = j.frame_at(look.clock);
            for (k, tracks) in j.tree.nodes.iter().enumerate().take(n) {
                let value = |kind: u8| {
                    let t = tracks.iter().rev().find(|t| t.kind == kind)?;
                    Some(t.sample(f)).filter(|x| x.is_finite()).map(|x| x > 0.5)
                };
                (node[k], branch[k]) = (value(jtrack::NODE), value(jtrack::BRANCH));
            }
        }
        let mut shown: Vec<bool> = hidden_joints(tree, &node, &branch).iter().map(|h| !h).collect();
        // (a joint comes after its parent)
        let mut gone = vec![false; n];
        for (k, j) in tree.joints.iter().enumerate() {
            gone[k] = look.hidden.contains(&k) || j.parent.is_some_and(|p| gone.get(p) == Some(&true));
            shown[k] &= !gone[k];
        }
        shown
    }

    /// Every joint's world matrix for the item in state `state` looking like `look`, at `place`
    /// (as [`ItemModel::pose`] takes it).
    pub fn joints(&self, state: u8, look: &Look, place: Mat4) -> Vec<Mat4> {
        let (srt, _) = self.srt(state, look);
        pose(&self.article.tree, &srt, place)
    }

    /// The item in state `state` looking like `look`, at `place` (its position and facing; the
    /// article's scale is applied here). Meshes of joints not shown (see [`ItemModel::visible`])
    /// keep their place in the list but are collapsed to a point, so the list's layout stays the
    /// same from frame to frame.
    pub fn pose(&self, state: u8, look: &Look, place: Mat4) -> PosedItem {
        let (srt, animated) = self.srt(state, look);
        let tree = &self.article.tree;
        let visible = self.visible(state, look);
        let entry = self.entry(state, look);
        let world = pose(tree, &srt, place);
        let mut meshes = self.prepared.pose_with(tree, &srt, &world);
        for (i, m) in meshes.iter_mut().enumerate() {
            if !visible.get(m.joint).copied().unwrap_or(true) {
                m.pos.fill(0.0);
                continue;
            }
            if let Some(paint) = look.paint {
                m.material.paint(paint);
            }
            if let (Some((e, entry)), Some(Some((j, k)))) = (entry, self.mesh_mat.get(i))
                && let Some(ma) = entry.materials.get(*j).and_then(|l| l.get(*k))
            {
                let pictures = self.pictures.get(&(e, *j, *k)).map_or(&[][..], Vec::as_slice);
                m.material = animate(&m.material, ma, pictures, look.clock, false);
            }
        }
        PosedItem { meshes, animated }
    }
}

/// A model of an item's besides its main one: a joint tree with (maybe) an animation.
fn another(a: &Archive, tree: JointTree, entry: StateAnimation) -> Option<ItemModel> {
    let article = Article {
        hurtboxes: Vec::new(),
        tree,
        scale: 1.0,
        turns: false,
        framed: Framed::Never,
        spin: Spin::default(),
        states: vec![entry.clone()],
        entries: vec![entry],
        entry_of: vec![Some(0)],
        own: Vec::new(),
        held_by: 0,
        in_hand: Default::default(),
    };
    ItemModel::new(a, article).ok()
}

/// The animation of one of a chain's models, from the article's own attributes at `own`.
fn chain_animation(a: &Archive, own: u32, how: Animated) -> StateAnimation {
    let at = |o: u32| a.ptr(own + o).ok()?;
    let mut out = StateAnimation::default();
    match how {
        Animated::No => {}
        Animated::Below([joints, materials]) => {
            let first = |o: u32| a.ptr(at(o)?).ok()?;
            out.joints = first(joints).and_then(|j| JointAnimation::parse(a, j).ok());
            if let Some(j) = &mut out.joints {
                j.tree.nodes.insert(0, Vec::new());
            }
            if let Some(mut m) = first(materials).and_then(|m| load_mat_anim_joint(a, m).ok()) {
                m.insert(0, Vec::new());
                out.materials = m;
            }
        }
        Animated::Materials(o) => {
            let m = at(o).and_then(|m| load_mat_anim_joint(a, m).ok());
            out.materials = m.unwrap_or_default();
        }
    }
    out
}

/// The models of the links of chain `kind` (empty when one doesn't load).
fn links(a: &Archive, kind: chain::Kind, at: u32) -> Vec<ItemModel> {
    let Some(own) = a.ptr(at + 0x04).ok().flatten() else {
        return Vec::new();
    };
    let one = |&(joint, how): &(u32, Animated)| {
        let tree = load_joint(a, a.ptr(own + joint).ok()??).ok()?;
        another(a, tree, chain_animation(a, own, how))
    };
    let all: Option<Vec<_>> = kind.models().iter().map(one).collect();
    all.unwrap_or_default()
}

/// The models that follow an item of type `kind` whose article is at `at`: two of a boomerang's,
/// two of an arrow's, each a joint tree in its own attributes and maybe its animation; the links
/// of a chain.
fn ghosts(a: &Archive, kind: u16, at: u32) -> Vec<ItemModel> {
    if let Some(k) = chain::of(kind) {
        return links(a, k, at);
    }
    let places: [(u32, Option<u32>); 2] = match original(kind) {
        0x3c | 0x3d => [(0x44, Some(0x4c)), (0x48, Some(0x58))],
        0x40 | 0x41 => [(0x24, None), (0x28, None)],
        _ => return Vec::new(),
    };
    let one = |(joint, anim): (u32, Option<u32>)| -> Option<ItemModel> {
        let own = a.ptr(at + 0x04).ok()??;
        let tree = load_joint(a, a.ptr(own + joint).ok()??).ok()?;
        let part = |o: u32| a.ptr(own + anim? + o).ok()?;
        let entry = StateAnimation {
            joints: part(0).and_then(|j| JointAnimation::parse(a, j).ok()),
            materials: part(4)
                .and_then(|m| load_mat_anim_joint(a, m).ok())
                .unwrap_or_default(),
            script: Script::default(),
        };
        another(a, tree, entry)
    };
    places.into_iter().filter_map(one).collect()
}

/// The item models a replay needs, by item type. Each game file is read once.
#[derive(Debug, Default)]
pub struct ItemLibrary {
    pub models: HashMap<u16, ItemModel>,
    /// The box the camera keeps around an item it frames.
    pub frame_box: SubjectBox,
    /// The ground of the stage, for chains to lie on and catch.
    pub ground: chain::Ground,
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
        // what a hat brings along (`KirbyHatStruct`: its articles from +0xC)
        Source::Copy { .. } => {
            let bytes = files.read(&name).map_err(|e| LoadError::read(&name, e))?;
            let archive = Archive::parse(&bytes).map_err(damaged)?;
            let root = archive
                .publics
                .iter()
                .find(|(n, _)| n.starts_with("ftDataKirbyCopy"))
                .map(|&(_, at)| at)
                .ok_or_else(|| damaged(HsdError::NotAnArchive("no ftDataKirbyCopy".into())))?;
            let list = (0..COPY_ARTICLES)
                .map(|i| archive.ptr(root + 0x0c + 4 * i).ok().flatten())
                .collect();
            Ok(ListFile { archive, list })
        }
        // a list of pairs: the type, its article
        Source::Stage { .. } => {
            let bytes = files.read(&name).map_err(|e| LoadError::read(&name, e))?;
            let archive = Archive::parse(&bytes).map_err(damaged)?;
            let root = archive
                .public("itemdata")
                .ok_or_else(|| damaged(HsdError::NotAnArchive("no itemdata".into())))?;
            let mut list = Vec::new();
            for pair in pointer_list(&archive, root).into_iter().map_while(|p| p) {
                let kind = archive.u32(pair).map_err(damaged)?;
                let at = kind.checked_sub(u32::from(FIRST_OF_STAGES));
                if let Some(at) = at.filter(|&i| i < 0x40).map(|i| i as usize) {
                    list.resize(list.len().max(at + 1), None);
                    if let Some(slot) = list.get_mut(at) {
                        *slot = archive.ptr(pair + 4).map_err(damaged)?;
                    }
                }
            }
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
        let dol = files.read_dol().unwrap_or_default();
        let entries = StateEntries::from_dol(&dol);
        let tables = Tables::from_dol(&dol);
        let common = common_values(files);
        let [falling_spin, first_spin] = common.map_or([0.0; 2], |c| c.0);
        out.frame_box = common.map(|c| c.1).unwrap_or_default();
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
            let article = file.list.get(s.index()).copied().flatten();
            let model = article.and_then(|at| match Article::parse(&file.archive, at) {
                Ok(Some(mut art)) => {
                    entries.arrange(kind, &mut art);
                    if let Some(k) = chain::of(kind)
                        && let Ok(Some(own)) = file.archive.ptr(at + 0x04)
                    {
                        // (its states have none; the code gives it one)
                        art.entries = vec![chain_animation(&file.archive, own, k.in_hand())];
                        art.entry_of = vec![Some(0); art.entry_of.len().max(9)];
                        art.states = vec![art.entries[0].clone(); art.entry_of.len()];
                    }
                    let shells = crate::look::is_prop(kind)
                        .then(|| outline_joints(&file.archive, at))
                        .flatten()
                        .unwrap_or_default();
                    // (their joints are hidden in the file; only the outline's passes show them)
                    for &j in &shells {
                        if let Some(j) = art.tree.joints.get_mut(j) {
                            j.flags &= !jflag::HIDDEN;
                        }
                    }
                    let mut m = ItemModel::outlined(&file.archive, art, &shells).ok()?;
                    m.tables = tables.clone();
                    m.falling_spin = falling_spin;
                    m.first_spin = first_spin;
                    m.ghosts = ghosts(&file.archive, kind, at);
                    Some(m)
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

/// The spins the items' code asks for in a fall and as they are made, and the camera's box around
/// an item, from the common items' file.
fn common_values(files: &mut GameFiles) -> Option<([f32; 2], SubjectBox)> {
    let a = Archive::parse(&files.read(COMMON_FILE).ok()?).ok()?;
    let common = a.ptr(a.public("itPublicData")?).ok()??;
    let spins = [SPIN_AT, FIRST_SPIN_AT].map(|at| {
        let spin = a.f32(common + at).ok();
        spin.filter(|v| v.is_finite() && v.abs() < 360.0).unwrap_or(0.0)
    });
    let side = |i: u32| a.f32(common + FRAME_BOX_AT + 4 * i).ok();
    let frame_box = SubjectBox {
        y_offset: 0.0,
        back: side(0)?,
        front: side(1)?,
        up: side(2)?,
        down: side(3)?,
    };
    Some((spins, frame_box.checked().unwrap_or_default()))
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
            materials: Vec::new(),
            script: Script {
                events: vec![(3.0, script::Event::HitboxesOff)],
                ..Script::default()
            },
        };
        let mut article = one_joint_model().article;
        article.entries = vec![one.clone()];
        t.arrange(0, &mut article);
        let used = [StateAnimation::default(), one.clone(), one.clone()];
        assert_eq!(article.states, used);
        assert_eq!(article.entry_of, [None, Some(0), Some(0)]);
        // a type the table doesn't have keeps its list
        t.arrange(5, &mut article);
        assert_eq!(article.states, used);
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
        let (srt, animated) = m.srt(0, &Look::plain(5.0));
        assert!(animated);
        // (its place is the item's, so the root's own way isn't taken)
        assert_eq!(srt[0].trans[0], 0.0);
        let (srt, animated) = m.srt(1, &Look::plain(5.0));
        assert!(!animated);
        assert_eq!(srt[0].trans[0], 0.0);
        assert!(!m.srt(200, &Look::plain(0.0)).1);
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
            materials: Vec::new(),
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
        assert_eq!(
            m.visible(0, &Look::plain(0.0)),
            [false],
            "no branch track: the flag decides"
        );
        assert_eq!(m.visible(1, &Look::plain(0.0)), [false]);
        assert_eq!(m.visible(1, &Look::plain(5.0)), [true]);
    }

    #[test]
    fn a_look_moves_sizes_and_hides_joints() {
        let m = one_joint_model();
        let look = Look {
            size: Some(glam::Vec3::splat(3.0)),
            changes: vec![
                (0, Change::Turn(1, 0.5)),
                (0, Change::Turn(1, 0.25)),
                (9, Change::SizeAll(0.0)),
            ],
            hidden: vec![0],
            ..Look::plain(0.0)
        };
        let (srt, _) = m.srt(1, &look);
        assert_eq!((srt[0].scale, srt[0].rot[1]), ([3.0; 3], 0.75));
        assert_eq!(m.srt(1, &Look::plain(0.0)).0[0].scale, [2.0; 3]);
        assert_eq!(m.visible(1, &look), [false]);
        assert_eq!(m.visible(1, &Look::plain(0.0)), [true]);
        // an entry of the article's own list, whatever the state's is
        let first = Look {
            play: Play::Entry(0),
            ..Look::plain(0.0)
        };
        assert!(m.srt(1, &first).1 && !m.srt(1, &Look::plain(0.0)).1);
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
        // what Kirby copies has files of its own
        assert_eq!(source(0x88), Some(Source::Copy { code: "Fx", index: 0 }));
        assert_eq!(source(0x88).unwrap().file(), "PlKbCpFx.dat");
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
                    m.pose(s, &Look::plain(4.0), Mat4::IDENTITY);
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
            let p = m.pose(0, &Look::plain(3.0), Mat4::IDENTITY);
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
                m.visible(0, &Look::plain(3.0)).iter().filter(|v| **v).count(),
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

    #[test]
    fn a_props_second_list_is_its_outline() {
        let mut b = crate::hsd::archive::tests::Builder::default();
        let [article, own, lists, body, shell] = [0x20; 5].map(|n| b.alloc(n));
        b.put_ptr(article + 4, own);
        b.put_ptr(own, lists);
        b.put_u16(lists, 1);
        b.put_ptr(lists + 4, body);
        b.put_u16(lists + 8, 2);
        b.put_ptr(lists + 0xc, shell);
        b.put_bytes(body, &[1]);
        b.put_bytes(shell, &[3, 4, 9]);
        let a = Archive::parse(&b.build()).unwrap();
        assert_eq!(outline_joints(&a, article), Some(HashSet::from([3, 4])));
        assert_eq!(outline_joints(&a, shell), None);
    }
}
