//! Items and projectiles in the 3D view: their models are read with the rest of the scene, each
//! frame's items are posed from the replay's item frames (type, state, position, facing; the
//! state's age is counted by spawn id), and drawn from a pool of renderers per item type.
//!
//! Item types without a model (not mapped yet, a missing or damaged file) are skipped and
//! logged once, never an error: the rest of the view still draws.

use super::super::twod::frames::{GameFrames, ItemState};
use super::chains;
use super::colors::Colors;
use super::effects::Joints;
use super::fighters::Fighter;
use super::wear;
use glam::{Mat4, Vec2, Vec3};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};
use svr_core::Frame;
use svr_render3d::chain;
use svr_render3d::held;
use svr_render3d::iso::GameFiles;
use svr_render3d::item::{ItemLibrary, ItemModel};
use svr_render3d::look::{self, Around, Look, Seen};
use svr_render3d::model::{Material, Pass, WorldMesh};
use svr_render3d_gl::{Frame as GlFrame, StageRenderer, Style};

/// Every item type that appears in `game`.
pub fn kinds(game: &GameFrames) -> Vec<u16> {
    let set: BTreeSet<u16> = (game.first..=game.last)
        .flat_map(|f| game.items(f).iter().map(|i| i.kind))
        // (a blaster's lasers may all have hit as they were fired: see [`Places::unseen`])
        .flat_map(|k| [Some(k), laser_of(k)])
        .flatten()
        .collect();
    set.into_iter().collect()
}

/// The laser that blaster `kind` fires.
fn laser_of(kind: u16) -> Option<u16> {
    match kind {
        0x4a => Some(0x36),
        0x4b => Some(0x37),
        _ => None,
    }
}

/// Read the models of `kinds` from the disc at `iso` (runs on the loader thread). What can't be
/// drawn is logged and left out.
pub fn load(iso: &Path, kinds: &[u16]) -> ItemLibrary {
    if kinds.is_empty() {
        return ItemLibrary::default();
    }
    let mut files = match GameFiles::open_iso(iso) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("3D view: no items: {}: {e}", iso.display());
            return ItemLibrary::default();
        }
    };
    let (lib, skipped) = ItemLibrary::load(&mut files, kinds.iter().copied());
    for s in skipped {
        eprintln!("3D view: not drawn: {s}");
    }
    lib
}

/// An item as the code that knows how it looks takes it.
fn seen(it: &ItemState) -> Seen {
    Seen {
        state: it.state,
        age: it.state_age,
        vel: it.vel,
        facing: it.facing,
        timer: it.timer,
        misc: it.misc,
    }
}

/// `it` as it was on `frame`, if it was there.
pub(super) fn then<'g>(game: &'g GameFrames, it: &ItemState, frame: Frame) -> Option<&'g ItemState> {
    let there = |i: &&ItemState| i.spawn_id == it.spawn_id && i.kind == it.kind;
    (game.first..=game.last)
        .contains(&frame)
        .then(|| game.items(frame).iter().find(there))?
}

/// Where an item in no hand is: its position (how it is turned is part of its [`Look`]).
fn place(it: &ItemState) -> Mat4 {
    Mat4::from_translation(Vec3::new(it.x, it.y, 0.0))
}

/// The common part the blaster is held by (`FtPart_RThumbNb`), and where in its space the blaster
/// ends (y, z; `ftFx_SpecialN_FtGetHoldJoint`).
const BLASTER_PART: u8 = 49;
const BARREL: (f32, f32) = (1.2325, 4.2636);
/// Marks the spawn ids given to items the replay doesn't have.
const UNSEEN: u32 = 0x8000_0000;

/// Where items are: the ones in a fighter's hand move with it ([`held`]), the others are where
/// the replay says.
pub(super) struct Places<'a> {
    lib: &'a ItemLibrary,
    game: &'a GameFrames,
    /// By the port that can own items.
    holders: Vec<(u8, Joints<'a>)>,
    /// The Ice Climbers' Nanas, by port.
    followers: Vec<(u8, Joints<'a>)>,
    models: Vec<(usize, u8)>,
}

impl<'a> Places<'a> {
    pub fn new(lib: &'a ItemLibrary, fighters: &'a [Fighter], game: &'a GameFrames) -> Places<'a> {
        let those = |follower: bool| {
            let of = |f: &'a Fighter| {
                let track = game.players.get(f.track)?;
                (track.follower == follower).then(|| (track.port, Joints::new(f, track, game.first)))
            };
            fighters.iter().filter_map(of).collect()
        };
        Places {
            lib,
            game,
            holders: those(false),
            followers: those(true),
            models: fighters.iter().map(|f| (f.track, f.character)).collect(),
        }
    }

    /// The model of items of type `kind`.
    pub fn model(&self, kind: u16) -> Option<&'a ItemModel> {
        self.lib.models.get(&kind)
    }

    /// The lasers fired on `frame` that hit before the frame was over: the replay knows nothing
    /// of them. As they leave the blaster, and how fast.
    pub fn unseen(&self, frame: Frame) -> Vec<ItemState> {
        let Ok(i) = usize::try_from(frame - self.game.first) else {
            return Vec::new();
        };
        let fired = self.holders.iter().filter(|(_, j)| j.fighter.cues.fires(i));
        fired
            .filter(|(_, j)| j.is_shown(&self.models, frame))
            .filter_map(|(port, j)| self.unseen_of(*port, j, frame))
            .collect()
    }

    fn unseen_of(&self, port: u8, j: &Joints, frame: Frame) -> Option<ItemState> {
        let a = &j.fighter.assets;
        let kind = if a.code == "Fx" { 0x36 } else { 0x37 };
        let s = j.state(frame)?;
        let there = |f: Frame| {
            let on = (self.game.first..=self.game.last).contains(&f);
            on && self
                .game
                .items(f)
                .iter()
                .any(|l| l.kind == kind && l.owner == Some(port) && l.state_age == 0)
        };
        if there(frame) || there(frame + 1) {
            return None;
        }
        let hand = j.joint(frame, a.script_bone(BLASTER_PART, true))?;
        let at = |z: f32| hand.transform_point3(Vec3::new(0.0, BARREL.0, z));
        let (muzzle, grip) = (at(BARREL.1), at(0.0136));
        let (angle, speed) = (
            *a.special_attributes.get(0x10 / 4)?,
            *a.special_attributes.get(0x14 / 4)?,
        );
        // (a laser leaves from where the blaster was before its holder moved)
        let before = j.state(frame - 1).unwrap_or(s);
        let moved = Vec2::new(s.x - before.x, s.y - before.y);
        let thrown = s.state < 341;
        let way = if thrown {
            Vec2::new(muzzle.x - grip.x, muzzle.y - grip.y).normalize_or_zero()
        } else {
            Vec2::new(angle.cos() * s.facing.signum(), angle.sin())
        };
        Some(ItemState {
            kind,
            x: muzzle.x - moved.x,
            y: muzzle.y - moved.y,
            owner: Some(port),
            state: u8::from(thrown),
            state_age: 0,
            facing: if way.x < 0.0 { -1.0 } else { 1.0 },
            vel: (way * speed).to_array(),
            spawn_id: UNSEEN | (frame.unsigned_abs() << 3) | u32::from(port & 7),
            timer: 1.0,
            damage: 0,
            misc: None,
        })
    }

    /// Which of the fighters holds `it` on `frame` (if any does).
    fn holder(&self, it: &ItemState, frame: Frame) -> Option<usize> {
        let (_, j) = self
            .holders
            .iter()
            .find(|(port, j)| Some(*port) == it.owner && j.is_shown(&self.models, frame))?;
        let me = (j.fighter.track, j.fighter.character);
        self.models.iter().position(|m| *m == me)
    }

    /// The hand `it` is in on `frame`, and how big it is there.
    fn hand(&self, it: &ItemState, frame: Frame) -> Option<(Mat4, f32)> {
        let h = held::held(it.kind, it.state)?;
        let (_, j) = self
            .holders
            .iter()
            .find(|(port, j)| Some(*port) == it.owner && j.is_shown(&self.models, frame))?;
        let joint = j.fighter.assets.grip_joint(h.grip);
        Some((j.joint(frame, joint)?, h.scale))
    }

    /// Where `it` is on `frame`, for its model's root.
    pub fn of(&self, it: &ItemState, frame: Frame) -> Mat4 {
        let model = self.lib.models.get(&it.kind);
        if let Some((hand, scale)) = self.hand(it, frame) {
            return match model {
                Some(m) => held::place(m, it.state, &self.look(it, frame), hand, scale),
                None => Some(hand),
            }
            .unwrap_or_else(|| Mat4::from_translation(hand.w_axis.truncate()));
        }
        place(it)
    }

    /// What `it`, on `frame`, was `n` frames before.
    fn back(&self, it: &ItemState, frame: Frame, n: u32) -> Option<Seen> {
        match n {
            0 => Some(seen(it)),
            _ => then(self.game, it, frame - i32::try_from(n).ok()?).map(seen),
        }
    }

    /// Every joint of `it` in the world on `frame` (empty: no model).
    pub fn joints(&self, it: &ItemState, frame: Frame) -> Vec<Mat4> {
        let model = self.lib.models.get(&it.kind);
        model.map_or_else(Vec::new, |m| {
            m.joints(it.state, &self.look(it, frame), self.of(it, frame))
        })
    }

    /// How `it` looks on `frame`.
    fn look(&self, it: &ItemState, frame: Frame) -> Look {
        match self.lib.models.get(&it.kind) {
            Some(m) => {
                let mut l = look::look(m, it.kind, &|n| self.back(it, frame, n), &self.around(it, frame));
                if look::is_prop(it.kind) {
                    let owner = self.holders.iter().find(|(port, _)| Some(*port) == it.owner);
                    l.paint = owner.and_then(|(_, j)| j.fighter.assets.paint);
                }
                l
            }
            None => Look::plain(it.state_age as f32),
        }
    }

    /// The frame `it`, there on `frame`, appeared on.
    fn born(&self, it: &ItemState, frame: Frame) -> Frame {
        let there = |n: &i32| then(self.game, it, frame - n).is_some();
        frame - (1..MAX_LIFE).take_while(there).last().unwrap_or(0)
    }

    /// What the look of `it` on `frame` takes from around it.
    fn around(&self, it: &ItemState, frame: Frame) -> Around {
        let game = self.game;
        let born = || self.born(it, frame);
        let owner = self.holders.iter().find(|(port, _)| Some(*port) == it.owner);
        let cues = owner.map(|(_, j)| &j.fighter.cues);
        let index = |f: Frame| usize::try_from(f - game.first).unwrap_or(0);
        let mut out = Around {
            dice: it.spawn_id.wrapping_mul(0x9E37_79B9) >> 7,
            owner_size: owner.map(|(_, j)| j.fighter.assets.scale),
            owner_state: owner.and_then(|(_, j)| Some(j.state(frame)?.state)),
            ..Around::default()
        };
        if look::stops_with_holder(it.kind)
            && let Some((_, j)) = owner
        {
            let still = |n: &Frame| match (j.state(*n), j.state(n - 1)) {
                (Some(s), Some(b)) => s.state == b.state && s.state_age == b.state_age,
                _ => false,
            };
            out.stood = (frame - it.state_age as i32 + 1..=frame).filter(still).count() as u32;
        }
        match look::original(it.kind) {
            0x4a | 0x4b => {
                let since = index(born())..=index(frame);
                let var = |i| cues.and_then(|c| c.var(i, since.clone()));
                out.vars = Some([0, var(1).map_or(0, |v| v.1), 0, 0]);
                out.grip = var(3).map(|(i, v)| (v == 1, (index(frame) - i) as u32));
                let fired = (0..14).find(|n| {
                    (frame - n) >= game.first
                        && game.items(frame - n).iter().any(|l| {
                            matches!(look::original(l.kind), 0x36 | 0x37)
                                && l.owner == it.owner
                                && then(game, l, frame - n - 1).is_none()
                        })
                        || owner.is_some_and(|(port, j)| {
                            j.fighter.cues.fires(index(frame - n))
                                && self.unseen_of(*port, j, frame - n).is_some()
                        })
                });
                out.fired = fired.map(|n: i32| n as u32);
            }
            0x7b => {
                let since = index(born())..=index(frame);
                let var = cues.and_then(|c| c.var(1, since));
                out.vars = Some([0, var.map_or(0, |v| v.1), 0, 0]);
            }
            0x50 => out.needles = cues.map(|c| c.needles(index(frame))),
            // the PK Flash or Din's Fire it was
            0x4e => out.before = held_for(game, it, born(), if it.kind == 0x4e { 0x44 } else { 0x91 }),
            0x6d => out.before = held_for(game, it, born(), 0x6c),
            // the jolt whose hops it shows, and where it last touched down
            0x5a | 0x5c => {
                let here = |i: &ItemState| i.x == it.x && i.y == it.y;
                let landed = (1..MAX_LIFE)
                    .take_while(|n| then(game, it, frame - n).is_some_and(here))
                    .count() as i32;
                out.landed = Some(landed as u32);
                let next = frame - landed + 1;
                let of = |i: &&ItemState| {
                    matches!(look::original(i.kind), 0x59 | 0x5b)
                        && i.owner == it.owner
                        && i.spawn_id < it.spawn_id
                };
                if then(game, it, next).is_some_and(here)
                    && let Some(jolt) = game.items(next).iter().rfind(of)
                {
                    out.hop = Some([jolt.x - it.x, jolt.y - it.y]);
                }
            }
            // the ball it follows went by here, and two frames before that by the next piece
            0x46..=0x49 => {
                let of = |i: &&ItemState| i.kind == 0x45 && i.owner == it.owner && i.spawn_id < it.spawn_id;
                if let Some(ball) = game.items(frame).iter().rfind(of) {
                    let way: Vec<&ItemState> = (0..24).map_while(|n| then(game, ball, frame - n)).collect();
                    let near = |b: &&&ItemState| (b.x - it.x).hypot(b.y - it.y) < 0.01;
                    let next = way
                        .iter()
                        .position(|b| near(&b))
                        .map(|k| (k + 2).min(way.len() - 1));
                    out.toward = next.and_then(|k| way.get(k)).map(|b| [it.x - b.x, it.y - b.y]);
                }
            }
            0x3c | 0x3d if it.state > 0 => {
                let held = (1..MAX_LIFE)
                    .map_while(|n| then(game, it, frame - n).map(|i| (frame - n, i)))
                    .find(|(_, i)| i.state == 0);
                let hand = held.and_then(|(f, i)| self.hand(i, f));
                out.hand = hand.map(|(m, _)| {
                    let (_, turn, _) = m.to_scale_rotation_translation();
                    let (z, y, x) = turn.to_euler(glam::EulerRot::ZYX);
                    [x, y, z]
                });
            }
            // Yoshi's throw gives his egg its speed and its spin by how long it was held back
            0x56 if it.state > 0 => {
                let thrown = (0..MAX_LIFE)
                    .map_while(|n| then(game, it, frame - n))
                    .take_while(|i| i.state > 0)
                    .last();
                let own = owner.map(|(_, j)| &j.fighter.assets.special_attributes);
                if let (Some(t), Some(&[least, more])) = (
                    thrown,
                    own.and_then(|a| a.get(0x10c / 4..=0x110 / 4))
                        .and_then(|a| a.first_chunk::<2>()),
                ) && more > 0.0
                {
                    let held = (t.vel[0].hypot(t.vel[1]) - least) / more;
                    out.thrown_spin = Some(held.round().clamp(0.0, 120.0));
                }
            }
            _ => {}
        }
        out
    }

    /// The links of `it` on `frame`, if it is a chain in a hand.
    pub fn chain(&self, it: &ItemState, frame: Frame) -> Option<chains::Shown> {
        chain::of(it.kind)?;
        let mine = |l: &'_ &(u8, Joints)| Some(l.0) == it.owner && l.1.is_shown(&self.models, frame);
        let (_, holder) = self.holders.iter().find(mine)?;
        let other = self.followers.iter().find(mine).map(|(_, j)| j);
        let model = self.lib.models.get(&it.kind)?;
        chains::of(model, self.game, it, frame, holder, other)
    }

    /// The models that follow `it` on `frame`, with where each is: two of a flying boomerang's,
    /// where it was one and three frames before, and two of an arrow's, one and two before.
    fn ghosts(&self, it: &ItemState, frame: Frame) -> Vec<(u8, Look, Mat4)> {
        let Some(m) = self.lib.models.get(&it.kind) else {
            return Vec::new();
        };
        let (boomerang, states) = match look::original(it.kind) {
            0x3c | 0x3d if (1..=3).contains(&it.state) => (true, 1..=3),
            0x40 | 0x41 if it.state == 1 => (false, 1..=1),
            _ => return Vec::new(),
        };
        let was = |n: i32| then(self.game, it, frame - n).filter(|i| states.contains(&i.state));
        let flown = (0..8).take_while(|n| was(*n).is_some()).count() as i32;
        let mut out = Vec::new();
        for (k, _) in m.ghosts.iter().enumerate() {
            let k = k as i32;
            // (which of its flight's frames it shows from, how far behind it is)
            let (from, behind) = if boomerang {
                (4 + 2 * k, 1 + 2 * k)
            } else {
                (2 + k, 1 + k)
            };
            let Some(there) = was(behind).filter(|_| flown >= from) else {
                continue;
            };
            let mut look = Look::plain(0.0);
            let at = if boomerang {
                // turned as its first joint was, a size of its own
                let j = self.joints(there, frame - behind);
                let Some(j) = j.get(1) else { continue };
                let (_, turn, _) = j.to_scale_rotation_translation();
                let shown = (0..MAX_LIFE).take_while(|n| was(*n).is_some()).count() as i32;
                look.clock = (shown - from) as f32;
                Mat4::from_rotation_translation(turn, Vec3::new(there.x, there.y, 0.0))
            } else {
                // turned as the arrow was the frame after
                let next = was(behind - 1).unwrap_or(it);
                look = self.look(next, frame - behind + 1);
                look.size.get_or_insert(Vec3::splat(m.article.scale));
                Mat4::from_translation(Vec3::new(there.x, there.y, -0.02))
            };
            out.push((k as u8, look, at));
        }
        out
    }
}

/// How many frames the item of type `kind` that became `it` on frame `born` was held (its first
/// state).
pub(super) fn held_for(game: &GameFrames, it: &ItemState, born: Frame, kind: u16) -> Option<u32> {
    let (f, i) = (1..=3).find_map(|n| {
        let of = |i: &&ItemState| i.kind == kind && i.owner == it.owner;
        let f = born - n;
        (f >= game.first)
            .then(|| game.items(f).iter().find(of))?
            .map(|i| (f, i))
    })?;
    let held = |n: &i32| then(game, i, f - n).is_some_and(|a| a.state == 0);
    // (it grew once more as it went over to its next state)
    Some((0..MAX_LIFE).filter(held).count() as u32 + 1)
}

/// Longer than this items aren't followed back.
pub(super) const MAX_LIFE: i32 = 1200;

/// What draws a posed item: its type, and 0 for its own model, else which of those that follow
/// it (from 1).
pub type Key = (u16, u8);

/// The meshes of every drawn item on `frame`, in the replay's order (an afterimage's second copy
/// right after it).
pub fn pose(
    lib: &ItemLibrary,
    fighters: &[Fighter],
    game: &GameFrames,
    frame: Frame,
    colors: &[Colors],
) -> Vec<(Key, Vec<WorldMesh>)> {
    let places = Places::new(lib, fighters, game);
    let mut out = Vec::new();
    for it in game.items(frame) {
        let Some(m) = lib.models.get(&it.kind) else {
            continue;
        };
        let mut at = places.of(it, frame);
        if held::held(it.kind, it.state).is_some()
            && let Some(k) = places.holder(it, frame)
        {
            // it is hidden with its holder, or by the holder's script, and shakes with it
            let worn = usize::try_from(frame - game.first)
                .ok()
                .and_then(|i| wear::on(&fighters[k], i));
            if worn.is_some_and(|w| w.hidden || w.empty_handed && held::is_item(it.kind)) {
                continue;
            }
            let [x, y] = colors.get(k).map_or([0.0; 2], |c| c.shake);
            at = Mat4::from_translation(Vec3::new(x, y, 0.0)) * at;
        }
        let chain = places.chain(it, frame);
        let share = chain.as_ref().map(|c| c.share);
        let links = chain.map(|c| c.links).unwrap_or_default();
        for (k, look, at) in places.ghosts(it, frame).into_iter().chain(links) {
            if let Some(g) = m.ghosts.get(usize::from(k)) {
                out.push(((it.kind, k + 1), g.pose(0, &look, at).meshes));
            }
        }
        let mut look = places.look(it, frame);
        if let Some(share) = share {
            look::unwind(&mut look, it.kind, share, (frame - places.born(it, frame)) as f32);
        }
        // (an afterimage that stands still is hidden, all but its copy: `it_8029D798`)
        if !(AFTERIMAGES.contains(&it.kind) && it.state == 2) {
            out.push(((it.kind, 0), m.pose(it.state, &look, at).meshes));
        }
        if let Some(back) = afterimage_copy(game, it, frame) {
            let posed = m.pose(it.state, &look, place(&back));
            out.push(((it.kind, 0), posed.meshes));
        }
    }
    out
}

/// Fox's Illusion and Falco's Phantasm: their afterimage item.
const AFTERIMAGES: [u16; 2] = [0x38, 0x39];

/// The afterimage's second copy (`itfoxillusion.c`): the fighter keeps its last positions;
/// the item stands where the fighter was two frames before (and stops when its last state, 2,
/// starts, hidden), the copy where it was four frames before, in every state. `None` for other items,
/// while the item is younger than two frames, or without its fighter.
fn afterimage_copy(game: &GameFrames, it: &ItemState, frame: Frame) -> Option<ItemState> {
    if !AFTERIMAGES.contains(&it.kind) || (it.state < 2 && it.state_age < 2) {
        return None;
    }
    let owner = game
        .players
        .iter()
        .find(|t| Some(t.port) == it.owner && !t.follower)?;
    let back = owner.at(usize::try_from(frame - 4 - game.first).ok()?)?;
    Some(ItemState {
        x: back.x,
        y: back.y,
        ..*it
    })
}

/// The posed items for the next paint (`None`: unchanged since the last one).
pub type Pending = Arc<Mutex<Option<Vec<(Key, Vec<WorldMesh>)>>>>;

/// GL renderers for items, made on the GL thread as more instances of a type are on screen.
#[derive(Default)]
pub struct ItemGpu {
    /// Renderers per model; the n-th item of a type on screen uses the n-th.
    pool: HashMap<Key, Vec<StageRenderer>>,
    /// The instances drawn in the last update, `(type, pool index)`.
    drawn: Vec<(Key, usize)>,
    failed: bool,
}

impl ItemGpu {
    /// Hand over every renderer (to delete them; see `cleanup`).
    pub fn take_renderers(&mut self) -> Vec<StageRenderer> {
        self.drawn.clear();
        self.pool.drain().flat_map(|(_, v)| v).collect()
    }

    /// Take the newly posed items, if any, into the renderers.
    pub fn update(
        &mut self,
        gl: &eframe::glow::Context,
        lib: &ItemLibrary,
        new: Option<Vec<(Key, Vec<WorldMesh>)>>,
    ) {
        if let Some(items) = new {
            self.drawn.clear();
            let mut used: HashMap<Key, usize> = HashMap::new();
            for (kind, meshes) in items {
                let n = used.entry(kind).or_default();
                let pool = self.pool.entry(kind).or_default();
                if *n < pool.len() {
                    pool[*n].update_vertices(gl, &meshes);
                    let materials: Vec<Material> = meshes.iter().map(|m| m.material).collect();
                    pool[*n].update_materials(&materials);
                } else if !self.failed {
                    let own = lib.models.get(&kind.0);
                    let Some(m) = own.and_then(|m| match kind.1.checked_sub(1) {
                        Some(g) => m.ghosts.get(usize::from(g)),
                        None => Some(m),
                    }) else {
                        continue;
                    };
                    match StageRenderer::new(gl, &meshes, &m.textures.images) {
                        Ok(r) => pool.push(r),
                        Err(e) => {
                            eprintln!("3D view: can't draw items: {e}");
                            self.failed = true;
                            continue;
                        }
                    }
                } else {
                    continue;
                }
                self.drawn.push((kind, *n));
                *n += 1;
            }
        }
    }

    /// Draw a pass of the current ones.
    pub fn paint(&self, gl: &eframe::glow::Context, f: &GlFrame, pass: Pass, style: &Style) {
        for (kind, i) in &self.drawn {
            if let Some(r) = self.pool.get(kind).and_then(|p| p.get(*i)) {
                r.paint(gl, f, pass, style);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn game(name: &str) -> GameFrames {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name);
        super::super::super::twod::load(&p).unwrap().game
    }

    #[test]
    fn the_illusion_leaves_a_second_copy_two_frames_back() {
        // Fox's Illusion under Fountain of Dreams' stage: the item from 1092 (where Fox was
        // two frames before), its last state from 1096
        let g = game("lras-fod-fox-puff-v3.19.0.slp");
        let item = |n: Frame| *g.items(n).iter().find(|i| i.kind == 0x38).unwrap();
        let copy = |n: Frame| afterimage_copy(&g, &item(n), n).map(|c| c.x);
        assert_eq!(copy(1092), None);
        assert_eq!(copy(1093), None);
        // where the item was two frames before
        assert_eq!(copy(1094), Some(item(1092).x));
        assert_eq!(copy(1095), Some(item(1093).x));
        // the item stops, the copy goes on following Fox
        assert_eq!(item(1096).x, item(1095).x);
        let fox = |n: Frame| g.players[0].at(usize::try_from(n - g.first).unwrap()).unwrap().x;
        assert_eq!(copy(1096), Some(fox(1092)));
        assert_eq!(copy(1097), Some(fox(1093)));
    }

    #[test]
    fn lists_the_item_kinds_of_a_replay() {
        assert_eq!(kinds(&game("broken-truncated.slp")), [0x37, 0x4b]);
        assert!(kinds(&game("timeout-dl-puff-ditto-v3.19.1.slp")).is_empty());
    }

    #[test]
    fn a_missing_disc_means_no_items_not_a_panic() {
        assert!(load(Path::new("/does/not/exist.iso"), &[0x37]).models.is_empty());
    }

    /// The lasers of a fixture pose from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn poses_a_fixtures_items_when_available() {
        let Some(iso) = svr_render3d::iso::env_iso() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let g = game("broken-truncated.slp");
        let lib = load(Path::new(&iso), &kinds(&g));
        assert!(lib.models.contains_key(&0x37));
        let posed: usize = (g.first..=g.last)
            .map(|f| pose(&lib, &[], &g, f, &[]).len())
            .sum();
        assert!(posed >= 52, "{posed}");
    }
}
