//! What a fighter's model shows besides its pose: which of its swappable meshes (Ganondorf's
//! sword, Marth's shielding arm, Yoshi in his egg), the pictures on its face (blinking, wincing),
//! the joints a script poses over the animation (eyelids, hands) and whether it is drawn at all.
//!
//! The action scripts change them (codes 31 to 33, 35, 37, 40 and 41 of [`crate::script`]) and a
//! change of action puts them back; some actions' code changes them too. [`Wardrobe`] is what the
//! user's files offer to change, [`Wardrobe::wear`] runs an action's frames to what is worn.
//!
//! Own code after the public decompilation's description (`ftParts_80074B0C`, `ftAnim_800704F0`,
//! `ftAnim_ApplyPartAnim`, `Fighter_ChangeMotionState`).

use crate::anim::{Srt, track};
use crate::fighter::{FighterModel, Visibility};
use crate::hsd::aobj::{MatAnim, load_anim_joint, load_mat_anim_joint};
use crate::hsd::archive::Archive;
use crate::material::{TexTable, animate, tex_table};
use crate::model::{Material, PreparedModel, Textures};
use crate::puppet::toward;
use crate::script::Event;
use crate::thrown::PartMap;

/// Script-posed groups of joints a fighter can have.
pub const SLOTS: usize = 5;
/// The poses read of a slot (the files don't say how many there are; scripts use at most these).
const POSES: u32 = 4;
/// More face pictures than this is a damaged file (the game stops at five).
const MAX_FACES: u32 = 8;

/// `DamageHi1` to `DamageFlyRoll`, and `DamageIce`.
fn hurt(state: u16) -> bool {
    (75..=91).contains(&state) || state == 325
}

/// A picture on the model the scripts change, by its place in the data file's list.
#[derive(Clone, Debug)]
struct Face {
    dobj: usize,
    anim: MatAnim,
    tables: Vec<TexTable>,
}

/// The pictures on a model the scripts change, in the data file's order.
#[derive(Clone, Debug, Default)]
pub struct Faces(Vec<Option<Face>>);

impl Faces {
    /// The pictures the scripts change: the data file's list (the count at +8 of `tables`,
    /// which is `ftData` +8; the costumes' lists at +0xC, the first costume's where one has
    /// none) numbers the model's textures through all its DObjs; the model file's material
    /// animation changes them.
    pub(crate) fn read(
        data: &Archive,
        tables: u32,
        model: &FighterModel,
        costume: u8,
        textures: &mut Textures,
    ) -> Option<Faces> {
        let count = data.u32(tables + 8).ok()?;
        let costumes = data.ptr(tables + 0x0c).ok()??;
        if count > MAX_FACES {
            return None;
        }
        let of = |c: u8| data.ptr(costumes + 4 * u32::from(c)).ok().flatten();
        let list = of(costume).or_else(|| of(0))?;
        let a = &model.archive;
        let (_, anim) = a.publics.iter().find(|(n, _)| n.ends_with("_matanim_joint"))?;
        let anims = load_mat_anim_joint(a, *anim).ok()?;
        let mut out = Vec::new();
        for i in 0..count {
            let mut left = usize::from(data.u16(list + 2 * i).ok()?);
            let mut found = None;
            for d in &model.tree.dobjs {
                let n = d.mobj.as_ref().map_or(0, |m| m.tobjs.len());
                if left < n {
                    found = Some((d, d.mobj.as_ref().map(|m| m.tobjs[left].id)));
                    break;
                }
                left -= n;
            }
            out.push(found.and_then(|(d, id)| {
                let joint = model.tree.joints.get(d.joint)?;
                let k = joint.dobjs.iter().position(|&x| x == d.index)?;
                let whole = anims.get(d.joint)?.get(k)?;
                let tex: Vec<_> = whole.tex.iter().filter(|t| Some(t.id) == id).cloned().collect();
                let tables = tex.iter().map(|t| tex_table(a, t, textures)).collect();
                Some(Face {
                    dobj: d.index,
                    anim: MatAnim { aobj: None, tex },
                    tables,
                })
            }));
        }
        Some(Faces(out))
    }

    /// The material of the mesh of DObj `dobj`, `base` as the model has it, with the pictures at
    /// `frames`.
    pub(crate) fn on(&self, dobj: usize, base: Material, frames: &[f32]) -> Material {
        let mut m = base;
        for (f, frame) in self.0.iter().zip(frames) {
            if let Some(f) = f.as_ref().filter(|f| f.dobj == dobj) {
                m = animate(&m, &f.anim, &f.tables, *frame, false);
            }
        }
        m
    }
}

/// One pose of a slot: the joints it sets and the length of its animation (only its first frame
/// is ever shown; the length only times the change to it).
#[derive(Clone, Debug, Default, PartialEq)]
struct SlotPose {
    joints: Vec<(usize, Srt)>,
    frames: f32,
}

/// What a fighter's files offer to change (see the module).
#[derive(Clone, Debug, Default)]
pub struct Wardrobe {
    visibility: Visibility,
    /// The option each group starts a stock with ([`crate::fighter::starting_parts`]).
    start: Vec<i8>,
    faces: Faces,
    slots: Vec<Vec<SlotPose>>,
}

/// An item in a fighter's hand, for how the hand holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InHand {
    /// The item's `x0_hold_kind`.
    pub hold: u8,
    pub heavy: bool,
}

/// One frame of an action, as [`Wardrobe::wear`] runs it.
#[derive(Clone, Debug, Default)]
pub struct Step {
    pub state: u16,
    /// The action started (or started over) on this frame.
    pub starts: bool,
    /// It carries the last one on ([`crate::effects::events::Begins::Carried`]).
    pub carried: bool,
    /// The script commands of the action before that ran on it, in that one's last step.
    pub parting: Vec<Event>,
    /// The script commands that ran on it.
    pub events: Vec<Event>,
    /// Still in hitstun (in the damage states).
    pub stunned: bool,
    pub hand: Option<InHand>,
    /// How many hits Mr. Game & Watch's bucket holds.
    pub bucket: u8,
}

/// A slot on its way to a pose.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub pose: usize,
    /// The pose it had before, if any (else the animation's).
    pub from: Option<usize>,
    /// Frames it takes, and frames since it started.
    pub whole: f32,
    pub done: f32,
}

/// What a fighter wears on a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Worn {
    /// Each mesh group's option shown (-1: none).
    pub groups: Vec<i8>,
    /// Each face picture's frame.
    pub faces: Vec<f32>,
    pub slots: [Option<Pose>; SLOTS],
    /// Not drawn.
    pub hidden: bool,
    /// What it holds isn't drawn.
    pub empty_handed: bool,
    /// Which of the fighters Kirby can copy he has ([`crate::copies`]).
    pub copy: Option<u8>,
    /// Its script took its hat off.
    pub bare: bool,
    /// He holds what goes with the copied move.
    pub tool: bool,
}

/// The actions of fighter `code` that pass on what is worn to each other (their changes keep the
/// model's parts): Yoshi's Egg Roll, Kirby's Stone, his bow and his mouth full, the Links' bows, Mr. Game &
/// Watch's Chef and Judge.
pub fn same_move(code: &str, a: u16, b: u16) -> bool {
    let both = |r: std::ops::RangeInclusive<u16>| r.contains(&a) && r.contains(&b);
    match code {
        "Ys" => both(356..=363),
        "Lk" | "Cl" => both(344..=349),
        // (landing, or going off an edge: Judge with the same number)
        "Gw" => both(353..=354) || both(355..=372) && a.abs_diff(b) == 9,
        "Kb" => {
            both(393..=398)
                || both(401..=406)
                // (breathing in, the ends of it, and swallowing begin afresh)
                || both(353..=382) && !matches!(b, 353 | 355 | 367 | 368 | 371 | 373 | 378 | 379)
        }
        _ => false,
    }
}

/// Whether the face goes back to the model's as a move of fighter `code` is carried on as `state`:
/// the end of a shine, Mario's and Luigi's fireballs, the end of a Peach Bomber.
fn drops_faces(code: &str, state: u16) -> bool {
    matches!(
        (code, state),
        ("Fx" | "Fc", 363 | 368) | ("Mr" | "Dr", 343 | 344) | ("Lg", 341 | 342) | ("Pe", 354 | 357)
    )
}

/// Whether action `state` of fighter `code` doesn't draw it (the actions whose code sets the
/// game's `invisible`): Sheik, Zelda and Mewtwo on their way in a teleport, whoever is in Yoshi's
/// egg, Kirby's mouth or star, or a barrel.
pub fn unseen(code: &str, state: u16) -> bool {
    match code {
        "Sk" if matches!(state, 356 | 359) => true,
        "Zd" if matches!(state, 350 | 353) => true,
        "Mt" if matches!(state, 354 | 357) => true,
        _ => matches!(state, 277 | 289 | 290 | 291 | 293 | 332 | 340),
    }
}

/// The blinking a move's code gives the meshes as a body curls up into an egg or stone, frame
/// by frame (`true`: the egg or stone).
const EGG_CURL: [bool; 14] = [
    false, true, false, false, false, true, true, false, false, true, true, true, false, true,
];
const STONE_CURL: [bool; 22] = [
    false, true, false, false, false, false, true, true, false, false, false, true, true, true, false, false,
    true, true, true, true, false, true,
];

/// The face pictures a hit changes besides the first, by fighter code (`None`: it has none).
fn hit_face(code: &str) -> Option<usize> {
    match code {
        "Ca" | "Ss" | "Gw" | "Gn" => None,
        "Mt" => Some(2),
        _ => Some(1),
    }
}

/// Which pose of which slot fighter `code`'s hand takes around an item held as `hold` says
/// (`Fighter_OnItemPickup` and Kirby's and Jigglypuff's own).
fn grip(code: &str, hold: u8) -> Option<(usize, usize)> {
    match code {
        "Kb" => match hold {
            1 => Some((1, 0)),
            3 => Some((1, 1)),
            4 => Some((1, 2)),
            _ => None,
        },
        "Pr" => match hold {
            3 => Some((0, 0)),
            4 => Some((0, 1)),
            _ => None,
        },
        _ => {
            let slot = usize::from(!matches!(code, "Ss" | "Pk" | "Pc" | "Ms" | "Fe"));
            match hold {
                1 => Some((slot, 1)),
                2 => Some((slot, 0)),
                3 => Some((slot, 2)),
                4 => Some((slot, 3)),
                _ => None,
            }
        }
    }
}

impl Wardrobe {
    /// What the files of a fighter offer: `data` its data file with `ftData` at `root`, `model`
    /// its costume `costume`, whose pictures go into `textures`.
    #[allow(clippy::too_many_arguments)]
    pub fn read(
        data: &Archive,
        root: u32,
        model: &FighterModel,
        costume: u8,
        visibility: Visibility,
        start: &[i8],
        parts: Option<&PartMap>,
        textures: &mut Textures,
    ) -> Wardrobe {
        let start = (0..visibility.high.len())
            .map(|g| start.get(g).copied().unwrap_or(0))
            .collect();
        Wardrobe {
            visibility,
            start,
            faces: root
                .checked_add(8)
                .and_then(|p| Faces::read(data, data.ptr(p).ok()??, model, costume, textures))
                .unwrap_or_default(),
            slots: slots(data, root, model, parts).unwrap_or_default(),
        }
    }

    /// What is worn with nothing changed.
    pub fn plain(&self) -> Worn {
        Worn {
            groups: self.start.clone(),
            faces: vec![0.0; self.faces.0.len()],
            ..Worn::default()
        }
    }

    /// Whether anything can change (else every frame is [`Wardrobe::plain`]).
    pub fn is_empty(&self) -> bool {
        self.faces.0.is_empty() && self.slots.is_empty() && self.start.is_empty()
    }

    /// What fighter `code` wears after the frames `steps`, the first of them the start of an
    /// action (of the first of a move's, see [`same_move`]).
    pub fn wear(&self, code: &str, steps: &[Step]) -> Worn {
        let mut run = Wearing::new(self, code);
        for s in steps {
            run.step(s);
        }
        run.worn
    }

    fn hold(&self, w: &mut Worn, code: &str, hand: InHand) {
        if !hand.heavy
            && let Some((slot, pose)) = grip(code, hand.hold)
        {
            self.pose(w, slot, pose, 0.0);
        }
    }

    /// The hand that held `hand` opens.
    fn release(&self, w: &mut Worn, code: &str, hand: Option<InHand>) {
        if let Some((slot, _)) = hand.filter(|h| !h.heavy).and_then(|h| grip(code, h.hold))
            && let Some(p) = w.slots.get_mut(slot)
        {
            *p = None;
        }
    }

    /// The face a hit makes (`on`), and the one after its hitstun.
    fn wince(&self, w: &mut Worn, code: &str, on: bool) {
        if let Some(second) = hit_face(code) {
            let frame = if on { 3.0 } else { 0.0 };
            for i in [0, second] {
                if let Some(f) = w.faces.get_mut(i) {
                    *f = frame;
                }
            }
        }
        if matches!(code, "Fx" | "Fc" | "Gn" | "Ys") {
            for slot in [3, 4] {
                self.pose(w, slot, if on { 3 } else { 2 }, 0.0);
            }
        }
    }

    fn pose(&self, w: &mut Worn, slot: usize, pose: usize, blend: f32) {
        let Some(p) = self.slots.get(slot).and_then(|s| s.get(pose)) else {
            return;
        };
        if p.joints.is_empty() {
            return;
        }
        // (it goes the animation's length over `blend` a frame until it is past `blend`)
        let whole = if blend > 0.0 && p.frames > 0.0 {
            blend * blend / p.frames
        } else {
            0.0
        };
        let from = w.slots.get(slot).copied().flatten().map(|p| p.pose);
        if let Some(s) = w.slots.get_mut(slot) {
            *s = Some(Pose {
                pose,
                from,
                whole,
                done: 1.0,
            });
        }
    }

    fn event(&self, w: &mut Worn, code: &str, s: &Step, e: &Event) {
        match *e {
            Event::Group { group, option } => w.group(usize::from(group), option),
            Event::GroupsOff => w.groups.iter_mut().for_each(|g| *g = -1),
            Event::HandShown { on } => {
                w.empty_handed = !on;
                // the hand opens and closes with it
                if let Some(h) = s.hand.filter(|h| !h.heavy)
                    && let Some((slot, _)) = grip(code, h.hold)
                {
                    if on {
                        self.hold(w, code, h);
                    } else if let Some(p) = w.slots.get_mut(slot) {
                        *p = None;
                    }
                }
            }
            Event::HatShown { on } => w.bare = !on,
            Event::BodyHidden { hidden } => w.hidden = hidden || unseen(code, s.state),
            Event::Face { which, also, frame } => {
                for i in std::iter::once(which).chain(also) {
                    if let Some(f) = w.faces.get_mut(usize::from(i)) {
                        *f = f32::from(frame);
                    }
                }
            }
            Event::PartPose { slot, pose, blend } => {
                self.pose(w, usize::from(slot), usize::from(pose), f32::from(blend));
            }
            _ => {}
        }
    }

    /// Which of `prepared`'s meshes (of this fighter's model) `worn` shows.
    pub fn shown(&self, prepared: &PreparedModel, worn: &Worn) -> Vec<bool> {
        let hidden = self.visibility.hidden_from(&worn.groups);
        prepared
            .meshes
            .iter()
            .map(|m| !hidden.contains(&m.dobj))
            .collect()
    }

    /// Which of `prepared`'s meshes are in no group: what stays when the body goes.
    pub(crate) fn shown_always(&self, prepared: &PreparedModel) -> Vec<bool> {
        let v = &self.visibility;
        let groups = [&v.high, &v.low, &v.metal];
        let listed = |d: usize| {
            let mut all = groups.iter().flat_map(|g| g.iter().flatten().flatten());
            all.any(|&x| usize::from(x) == d)
        };
        prepared.meshes.iter().map(|m| !listed(m.dobj)).collect()
    }

    /// The material of the mesh of DObj `dobj`, `base` as the model has it, with `worn`'s face.
    pub fn material(&self, dobj: usize, base: Material, worn: &Worn) -> Material {
        self.faces.on(dobj, base, &worn.faces)
    }

    /// Whether any mesh of DObj `dobj` has a picture that changes.
    pub fn has_face(&self, dobj: usize) -> bool {
        self.faces.0.iter().flatten().any(|f| f.dobj == dobj)
    }

    /// Pose the joints `worn`'s slots set, over the animation's `joints`.
    pub fn dress(&self, joints: &mut [Srt], worn: &Worn) {
        for (slot, p) in worn.slots.iter().enumerate() {
            let Some(p) = p else { continue };
            let of = |k: usize| self.slots.get(slot).and_then(|s| s.get(k));
            let Some(to) = of(p.pose) else { continue };
            let t = if p.whole > 0.0 {
                (p.done / p.whole).min(1.0)
            } else {
                1.0
            };
            let from = p.from.and_then(of);
            for (j, target) in &to.joints {
                let Some(now) = joints.get_mut(*j) else { continue };
                let start = from
                    .and_then(|f| f.joints.iter().find(|(k, _)| k == j))
                    .map_or(*now, |(_, s)| *s);
                *now = toward(&start, target, t);
            }
        }
    }
}

impl Worn {
    fn group(&mut self, group: usize, option: i8) {
        if let Some(g) = self.groups.get_mut(group) {
            *g = option;
        }
    }
}

/// A [`Wardrobe`] in use, run frame by frame.
pub struct Wearing<'a> {
    of: &'a Wardrobe,
    code: &'a str,
    pub worn: Worn,
    /// The values the script set for the action's code.
    vars: [u32; 4],
    /// How far the curling up into an egg or a stone is, and which way it goes.
    curl: i32,
    curling: i32,
    /// The last frame's action, and whether it was in hitstun.
    last: Option<(u16, bool)>,
    /// What the hand held then.
    held: Option<InHand>,
    /// Each mesh group's option as an action starts.
    base: Vec<i8>,
}

impl<'a> Wearing<'a> {
    pub fn new(of: &'a Wardrobe, code: &'a str) -> Wearing<'a> {
        Wearing {
            of,
            code,
            worn: of.plain(),
            vars: [0; 4],
            curl: -1,
            curling: 0,
            last: None,
            held: None,
            base: of.start.clone(),
        }
    }

    /// The next frame.
    /// Carry out script commands.
    fn run(&mut self, s: &Step, events: &[Event]) {
        for e in events {
            match e {
                Event::GroupsBack => self.worn.groups.clone_from(&self.base),
                _ => self.of.event(&mut self.worn, self.code, s, e),
            }
            if let Event::Var { idx, value } = e
                && let Some(v) = self.vars.get_mut(usize::from(*idx))
            {
                *v = *value;
            }
        }
    }

    pub fn step(&mut self, s: &Step) {
        let (of, code) = (self.of, self.code);
        let starts = s.starts || self.last.is_none();
        // the Links put their sword away for what they hold, and the shield too if it is heavy:
        // from the next action on (the scripts do it on the way)
        if matches!(code, "Lk" | "Cl") {
            for (group, away) in [(1, s.hand.is_some_and(|h| h.heavy)), (2, s.hand.is_some())] {
                if let Some(g) = self.base.get_mut(group) {
                    *g = i8::from(away);
                }
            }
        }
        if starts {
            let keeps = self.last.is_some_and(|(l, _)| same_move(code, l, s.state));
            if keeps {
                self.run(s, &s.parting);
            }
            let mut w = of.plain();
            w.groups.clone_from(&self.base);
            if keeps {
                w.groups = std::mem::take(&mut self.worn.groups);
            }
            if s.carried && !drops_faces(code, s.state) {
                w.faces = std::mem::take(&mut self.worn.faces);
            }
            if keeps || s.carried {
                w.empty_handed = self.worn.empty_handed;
                w.bare = self.worn.bare;
            } else {
                self.vars = [0; 4];
                (self.curl, self.curling) = (-1, 0);
            }
            w.hidden = unseen(code, s.state);
            w.tool = code == crate::copies::KIRBY && crate::copies::has_tool(s.state);
            if let Some(h) = s.hand.filter(|_| !w.empty_handed) {
                of.hold(&mut w, code, h);
            }
            self.worn = w;
        } else {
            for p in self.worn.slots.iter_mut().flatten() {
                // (still once it is there)
                p.done = (p.done + 1.0).min(p.whole.max(1.0));
            }
            // the hand closes around what it picks up during an action, and opens as it lets go
            if s.hand != self.held {
                of.release(&mut self.worn, code, self.held);
                if let Some(h) = s.hand.filter(|_| !self.worn.empty_handed) {
                    of.hold(&mut self.worn, code, h);
                }
            }
        }
        self.held = s.hand;
        self.run(s, &s.events);
        let (w, vars) = (&mut self.worn, &mut self.vars);
        if hurt(s.state) && (starts || self.last.is_some_and(|(_, stunned)| stunned) && !s.stunned) {
            of.wince(w, code, starts);
        }
        match code {
            "Ms" if matches!(s.state, 178 | 179 | 181 | 182) => w.group(1, 1),
            "Ys" if matches!(s.state, 233 | 234 | 342 | 344) => w.group(0, 1),
            "Ys" if (356..=363).contains(&s.state) => {
                match vars[0] {
                    1 => self.curl += 1,
                    2 => self.curl = 0,
                    _ => {}
                }
                match usize::try_from(self.curl).ok().and_then(|i| EGG_CURL.get(i)) {
                    Some(&egg) => {
                        w.group(0, i8::from(egg));
                        w.empty_handed = egg;
                        if vars[0] == 2 {
                            (self.curl, vars[0]) = (-1, 0);
                        }
                    }
                    None => vars[0] = 0,
                }
            }
            "Kb" if (393..=398).contains(&s.state) => {
                match std::mem::take(&mut vars[0]) {
                    1 if self.curling == 0 => (self.curl, self.curling) = (0, 1),
                    2 if self.curling == 0 => (self.curl, self.curling) = (STONE_CURL.len() as i32 - 1, -1),
                    _ => self.curl += self.curling,
                }
                match usize::try_from(self.curl).ok().and_then(|i| STONE_CURL.get(i)) {
                    // (which of the five shapes the stone has is the game's random choice)
                    Some(&stone) => {
                        w.group(0, if stone { 2 } else { 0 });
                        w.group(1, if stone { -1 } else { 0 });
                        (w.empty_handed, w.bare) = (stone, stone);
                    }
                    None => self.curling = 0,
                }
            }
            // in his shell
            "Kp" if matches!(s.state, 359 | 360) => {
                let shell = vars[if s.state == 359 { 2 } else { 1 }] & 1 != 0;
                w.group(0, i8::from(shell));
                w.empty_handed = shell;
            }
            // the bucket and what is in it
            "Gw" if (375..=380).contains(&s.state) => {
                w.group(5, 2);
                for k in 0..3u8 {
                    w.group(6 + usize::from(k), if s.bucket > k { 0 } else { -1 });
                }
            }
            _ => {}
        }
        self.last = Some((s.state, s.stunned));
    }
}

/// The slots of `ftData` +0x1C: each a first part, a count of parts and a list of joint
/// animations laid over the parts from the first on.
fn slots(
    data: &Archive,
    root: u32,
    model: &FighterModel,
    parts: Option<&PartMap>,
) -> Option<Vec<Vec<SlotPose>>> {
    let list = data.ptr(root.checked_add(0x1c)?).ok()??;
    let rest = crate::anim::rest_pose(&model.tree);
    let mut out = Vec::new();
    for i in 0..SLOTS as u32 {
        let slot = || -> Option<Vec<SlotPose>> {
            let at = data.ptr(list + 4 * i).ok()??;
            let first = usize::from(data.u16(at).ok()?);
            if data.u16(at + 2).ok()? == 0 {
                return None;
            }
            // (the first part may be one the model leaves out)
            let joint = (first..first + 4).find_map(|p| match parts {
                Some(m) => m.joint_of_part(p),
                None => Some(p),
            })?;
            let anims = data.ptr(at + 8).ok()??;
            let pose = |k: u32| -> Option<SlotPose> {
                let root = data.ptr(anims + 4 * k).ok()??;
                let list = load_anim_joint(data, root).ok()?;
                let mut p = SlotPose::default();
                for (n, a) in list.iter().enumerate() {
                    let Some(a) = a else { continue };
                    let mut s = *rest.get(joint + n)?;
                    p.frames = p.frames.max(a.end);
                    for (kind, v) in a.values(0.0) {
                        match kind {
                            track::ROT_X..=track::ROT_Z => s.rot[usize::from(kind - track::ROT_X)] = v,
                            track::TRA_X..=track::TRA_Z => s.trans[usize::from(kind - track::TRA_X)] = v,
                            track::SCA_X..=track::SCA_Z => s.scale[usize::from(kind - track::SCA_X)] = v,
                            _ => {}
                        }
                    }
                    p.joints.push((joint + n, s));
                }
                Some(p)
            };
            Some((0..POSES).map(|k| pose(k).unwrap_or_default()).collect())
        };
        out.push(slot().unwrap_or_default());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wardrobe() -> Wardrobe {
        let at = |x: f32| SlotPose {
            joints: vec![(
                1,
                Srt {
                    scale: [1.0; 3],
                    rot: [0.0; 3],
                    trans: [x, 0.0, 0.0],
                },
            )],
            frames: 10.0,
        };
        Wardrobe {
            visibility: Visibility {
                high: vec![vec![vec![0], vec![1]], vec![vec![2], vec![3]]],
                low: Vec::new(),
                metal: Vec::new(),
            },
            start: vec![0, -1],
            faces: Faces(vec![None, None]),
            slots: vec![Vec::new(), (0..4).map(|k| at(k as f32)).collect()],
        }
    }

    fn step(state: u16, starts: bool, events: Vec<Event>) -> Step {
        Step {
            state,
            starts,
            events,
            ..Step::default()
        }
    }

    #[test]
    fn a_script_changes_parts_and_faces_until_the_action_ends() {
        let w = wardrobe();
        let run = [
            step(
                62,
                true,
                vec![
                    Event::Group { group: 1, option: 1 },
                    Event::Face {
                        which: 0,
                        also: Some(1),
                        frame: 5,
                    },
                ],
            ),
            step(62, false, vec![Event::BodyHidden { hidden: true }]),
            step(14, true, Vec::new()),
        ];
        let one = w.wear("Gn", &run[..1]);
        assert_eq!(
            (one.groups.as_slice(), one.faces.as_slice()),
            (&[0, 1][..], &[5.0, 5.0][..])
        );
        assert!(!one.hidden);
        assert!(w.wear("Gn", &run[..2]).hidden);
        assert_eq!(w.wear("Gn", &run), w.plain());
    }

    #[test]
    fn a_carried_move_keeps_the_face_unless_its_code_drops_it() {
        let w = wardrobe();
        let faces = |code, state| {
            let face = Event::Face {
                which: 0,
                also: None,
                frame: 5,
            };
            let mut run = [step(347, true, vec![face]), step(state, true, Vec::new())];
            let anew = w.wear(code, &run).faces[0];
            run[1].carried = true;
            (anew, w.wear(code, &run).faces[0])
        };
        assert_eq!(faces("Ms", 343), (0.0, 5.0));
        // the end of a shine
        assert_eq!(faces("Fx", 363), (0.0, 0.0));
    }

    #[test]
    fn a_hit_winces_until_the_hitstun_ends() {
        let w = wardrobe();
        let mut run = vec![step(80, true, Vec::new()), step(80, false, Vec::new())];
        run[0].stunned = true;
        assert_eq!(w.wear("Ms", &run[..1]).faces, [3.0, 3.0]);
        assert_eq!(w.wear("Ms", &run).faces, [0.0, 0.0]);
        // Falcon has no such face
        assert_eq!(w.wear("Ca", &run[..1]).faces, [0.0, 0.0]);
    }

    #[test]
    fn a_hand_goes_to_its_pose_over_the_frames_asked_for() {
        let w = wardrobe();
        let pose = Event::PartPose {
            slot: 1,
            pose: 2,
            blend: 10,
        };
        let mut run = vec![step(239, true, vec![pose])];
        run.extend((0..9).map(|_| step(239, false, Vec::new())));
        let joints = |n: usize| {
            let mut j = [Srt {
                scale: [1.0; 3],
                rot: [0.0; 3],
                trans: [0.0; 3],
            }; 2];
            w.dress(&mut j, &w.wear("Fc", &run[..n]));
            j[1].trans[0]
        };
        assert!((joints(1) - 0.2).abs() < 1e-5);
        assert!((joints(5) - 1.0).abs() < 1e-5);
        assert!((joints(10) - 2.0).abs() < 1e-5);
    }

    #[test]
    fn the_hand_closes_around_an_item() {
        let w = wardrobe();
        let mut s = step(14, true, Vec::new());
        s.hand = Some(InHand {
            hold: 3,
            heavy: false,
        });
        let worn = w.wear("Mr", std::slice::from_ref(&s));
        assert_eq!(worn.slots[1].map(|p| p.pose), Some(2));
        s.events = vec![Event::HandShown { on: false }];
        let worn = w.wear("Mr", &[s]);
        assert!(worn.empty_handed && worn.slots[1].is_none());
    }

    #[test]
    fn the_hand_follows_what_it_holds_during_an_action() {
        let w = wardrobe();
        let hold = Some(InHand {
            hold: 3,
            heavy: false,
        });
        let mut run: Vec<Step> = (0..4).map(|i| step(14, i == 0, Vec::new())).collect();
        (run[1].hand, run[2].hand) = (hold, hold);
        let closed = |run: &[Step], n: usize| w.wear("Mr", &run[..n]).slots[1].is_some();
        assert_eq!([1, 2, 3, 4].map(|n| closed(&run, n)), [false, true, true, false]);
        // not around an item the script hid
        run[0].events = vec![Event::HandShown { on: false }];
        assert!(!closed(&run, 2));
    }

    #[test]
    fn a_links_sword_goes_away_with_the_next_action() {
        let mut w = wardrobe();
        w.visibility.high.push(vec![vec![4], vec![5]]);
        w.start = vec![0, 0, 0];
        let hold = |heavy| Some(InHand { hold: 9, heavy });
        let mut run = vec![
            step(14, true, Vec::new()),
            step(14, false, Vec::new()),
            step(20, true, vec![Event::Group { group: 2, option: 0 }]),
            step(20, false, vec![Event::GroupsBack]),
            step(14, true, Vec::new()),
        ];
        for s in &mut run[1..] {
            s.hand = hold(false);
        }
        let groups = |code, run: &[Step], n: usize| w.wear(code, &run[..n]).groups;
        // picked up: still shown, away from the next action on, unless its script takes it out
        assert_eq!(groups("Lk", &run, 2), [0, 0, 0]);
        assert_eq!(groups("Lk", &run, 3), [0, 0, 0]);
        assert_eq!(groups("Lk", &run, 4), [0, 0, 1]);
        assert_eq!(groups("Cl", &run, 5), [0, 0, 1]);
        assert_eq!(groups("Mr", &run, 5), [0, 0, 0]);
        // the shield too for a heavy one
        run[4].hand = hold(true);
        assert_eq!(groups("Lk", &run, 5), [0, 1, 1]);
    }

    #[test]
    fn some_moves_keep_what_is_worn() {
        // a Link's bow through its aiming and shot
        assert!(same_move("Lk", 344, 346) && !same_move("Lk", 349, 14));
        assert!(!same_move("Mr", 344, 346));
        // the Judge keeps its number between the ground and the air
        assert!(same_move("Gw", 357, 366) && same_move("Gw", 366, 357) && !same_move("Gw", 357, 358));
        // Kirby's full mouth, but not on breathing in again or swallowing
        assert!(same_move("Kb", 358, 359) && !same_move("Kb", 359, 367));
        let w = wardrobe();
        let run = [
            step(
                344,
                true,
                vec![
                    Event::Group { group: 1, option: 1 },
                    Event::HandShown { on: false },
                ],
            ),
            step(345, true, Vec::new()),
        ];
        let worn = w.wear(
            "Kb",
            &[
                step(358, true, run[0].events.clone()),
                step(359, true, Vec::new()),
            ],
        );
        assert!(worn.groups[1] == 1 && worn.empty_handed);
        // his mouth opens in the last step before someone is in it
        let mut caught = step(374, true, Vec::new());
        caught.parting = run[0].events.clone();
        let before = step(371, true, Vec::new());
        assert_eq!(w.wear("Kb", &[before.clone(), caught.clone()]).groups[1], 1);
        caught.state = 14;
        assert_eq!(w.wear("Kb", &[before, caught]).groups[1], w.plain().groups[1]);
        assert_eq!(w.wear("Mr", &run), w.plain());
    }

    #[test]
    fn yoshi_curls_up_blinking() {
        let w = wardrobe();
        let set = |value| Event::Var { idx: 0, value };
        let mut run = vec![step(356, true, vec![set(1)])];
        run.extend((0..12).map(|_| step(356, false, Vec::new())));
        let egg = |n: usize| w.wear("Ys", &run[..n]).groups[0] == 1;
        let seen: Vec<bool> = (1..=13).map(egg).collect();
        assert_eq!(seen, EGG_CURL[..13]);
        // it stays curled up as the move goes on, and is back at the end
        run.push(step(357, true, Vec::new()));
        assert!(w.wear("Ys", &run).groups[0] == 1);
        run.push(step(359, true, vec![set(2)]));
        assert!(w.wear("Ys", &run).groups[0] == 0);
    }

    #[test]
    fn teleports_and_captures_hide() {
        assert!(unseen("Sk", 356) && unseen("Mt", 357) && unseen("Zd", 353));
        assert!(!unseen("Sk", 355) && !unseen("Fx", 356));
        assert!(unseen("Fx", 277) && unseen("Kb", 289));
    }
}
