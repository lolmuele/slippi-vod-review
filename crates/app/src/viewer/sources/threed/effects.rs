//! The game's effects in the 3D view (see `svr_render3d::effects`): the effect models are read
//! with the rest of the scene, each frame's effects are worked out from the replay's frames, and
//! drawn from a pool of renderers per effect model.
//!
//! So far: the blast-zone explosion of a death, and the graphic effects the fighters' action
//! scripts start (`svr_render3d::script`, `svr_render3d::effects::dispatch`): effect models and
//! particle generators placed, turned and sized as the game does, with the particles the models'
//! animations start.

use super::super::twod::frames::{GameFrames, Hurtbox, PlayerState, PlayerTrack};
use super::colors::Colors;
use super::fighters::{Fighter, shown, thrower};
use super::item_effects;
use super::items::Places;
use super::puppets::{self, Thrower};
use super::wear::Blow;
use glam::{Mat3, Mat4, Vec2, Vec3};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, TAU};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use svr_core::Frame;
use svr_render3d::copies::KIRBY;
use svr_render3d::effects::dispatch::{self, Anchor, Facing, Size, Thing};
use svr_render3d::effects::events::{
    Begins, DEATH_BLAST_MODEL, DeathKind, FighterFrame, KIRBYS_STAR, STAR_KO_TWINKLE, ScreenKo, StarKo,
    StateFrame, begins, carried_keeps_effects, damage_frames, hit_point, keeps_effects, keeps_trail,
    landed_between, last_death, parting_events, script_events, star, state_left, swallowed, wipes,
};
use svr_render3d::effects::hits::{self, Landed, SparkLimits};
use svr_render3d::effects::items as item_list;
use svr_render3d::effects::knock::{self, Knock};
use svr_render3d::effects::launch::{self, FlyFrame, SmokeTimes};
use svr_render3d::effects::moves::{self, At, Carried, Hold, MoveEffect, Param, Start, Turn};
use svr_render3d::effects::{EffectFile, PosedEffect, PreparedEffect};
use svr_render3d::facing;
use svr_render3d::ground::Touch;
use svr_render3d::hsd::archive::Archive;
use svr_render3d::iso::GameFiles;
use svr_render3d::item::ItemLibrary;
use svr_render3d::model::{Pass, Textures};
use svr_render3d::particles::Sprite;
use svr_render3d::particles::place::{started_by_model, turn_of};
use svr_render3d::particles::sim::Particle;
use svr_render3d::particles::{ParticleBank, Put, Rng, Space, System, kind};
use svr_render3d::rollout;
use svr_render3d::script::{Event, Hitbox};
use svr_render3d::shield::{self, GuardFrame};
use svr_render3d::stage::StageFile;
use svr_render3d::status::Status;
use svr_render3d::trail::{self, Key};
use svr_render3d::trig::atan2;
use svr_render3d_gl::{Frame as GlFrame, StageRenderer, Style};

/// How far back script effects are looked for: longer than any of them lasts.
pub(super) const LOOKBACK: i32 = 150;

/// The effect models and particles the view draws, decoded: `EfCoData.dat` (file 0) and the
/// fighters' own effect files their action effects need.
#[derive(Debug, Default)]
pub struct EffectLibrary {
    /// By [`model_key`].
    models: HashMap<usize, PreparedEffect>,
    textures: Textures,
    /// The files read, in order (file 0 is `EfCoData.dat`).
    files: Vec<&'static str>,
    /// Every file's particle bank.
    pub banks: Vec<ParticleBank>,
    /// Where each bank's images start in [`EffectLibrary::images`].
    pub image_base: Vec<usize>,
    /// All banks' images, one list for the particle renderer.
    pub images: Vec<svr_render3d::gx::texture::Rgba>,
    /// How often launched fighters leave smoke (`None`: `PlCo.dat` didn't read).
    smoke: Option<SmokeTimes>,
    /// How hits knock fighters.
    knock: Option<Knock>,
    /// How star KOs fly (`None`: `PlCo.dat` didn't read).
    pub star: Option<StarKo>,
    /// How screen KOs come at the camera.
    pub screen: Option<ScreenKo>,
    /// What the ice fighters freeze in is sized by (`None`: `PlCo.dat` didn't read).
    ice: Option<f32>,
    /// The hit sparks' limits (`None`: `PlCo.dat` didn't read).
    sparks: Option<SparkLimits>,
    /// The fighters' colour animations (`None`: `PlCo.dat` didn't read).
    pub colors: Option<svr_render3d::colanim::Table>,
    /// The background's (`None`: `LbBf.dat` didn't read).
    pub background: Option<svr_render3d::colanim::Table>,
    /// What shields are sized and tinted by (`None`: `PlCo.dat` didn't read).
    pub shield: Option<shield::Look>,
}

impl EffectLibrary {
    /// See [`blows`].
    pub fn blows(
        &self,
        fighters: &[Fighter],
        items: &ItemLibrary,
        game: &GameFrames,
    ) -> Vec<Vec<(usize, Blow)>> {
        let knock = self.knock.as_ref();
        knock.map_or_else(Vec::new, |k| blows(k, fighters, items, game))
    }

    /// Whether the game's shield models are drawn with the effects (else the fighters draw a
    /// plain bubble).
    pub fn draws_shields(&self) -> bool {
        self.shield.is_some()
            && [shield::Model::Raised, shield::Model::Held, shield::Model::Pushed]
                .iter()
                .all(|m| {
                    self.key(0, m.index())
                        .is_some_and(|k| self.models.contains_key(&k))
                })
    }

    /// The key of model `index` of the game's effect file `file` (its place in the game's list,
    /// see [`dispatch::file_name`]), when that file was read.
    pub fn key(&self, file: usize, index: usize) -> Option<usize> {
        let name = dispatch::file_name(file)?;
        let fi = self.files.iter().position(|n| *n == name)?;
        Some(model_key(fi, index))
    }
}

/// A model's key in the library: its file's index and its index in the file.
pub fn model_key(file: usize, model: usize) -> usize {
    file * 1000 + model
}

/// Read the effect files from the disc at `iso` (runs on the loader thread): `EfCoData.dat`, the
/// fighters' (`codes`) own, those their action effects need and those the items (`items`, their `kinds`) do.
/// What can't be read is logged and left out.
pub fn load(iso: &Path, codes: &[&str], kinds: &[u16], items: &ItemLibrary) -> EffectLibrary {
    let mut lib = EffectLibrary::default();
    let mut files = match GameFiles::open_iso(iso) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("3D view: no effects: {e}");
            return lib;
        }
    };
    let mut names = vec!["EfCoData.dat"];
    let own = codes
        .iter()
        .filter_map(|c| dispatch::file_name(dispatch::fighter_file(c)?));
    let moved = moves::files_for(codes.iter().copied())
        .into_iter()
        .filter_map(dispatch::file_name);
    let thrown = item_list::files_for(kinds.iter().copied())
        .into_iter()
        .chain(items.particle_files())
        .filter_map(dispatch::file_name);
    for name in own.chain(moved).chain(thrown) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    match files.read("PlCo.dat").map(|b| Archive::parse(&b)) {
        Ok(Ok(a)) => {
            lib.smoke = SmokeTimes::parse(&a).ok().flatten();
            lib.ice = moves::ice_size(&a);
            lib.knock = Knock::parse(&a);
            lib.star = StarKo::parse(&a).ok().flatten();
            lib.screen = ScreenKo::parse(&a).ok().flatten();
            lib.sparks = SparkLimits::parse(&a).ok().flatten();
            lib.shield = shield::Look::parse(&a).ok().flatten();
            lib.colors = match svr_render3d::colanim::Table::parse(a) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("3D view: no colour animations: {e}");
                    None
                }
            };
        }
        Ok(Err(e)) => eprintln!("3D view: PlCo.dat: {e}"),
        Err(e) => eprintln!("3D view: PlCo.dat: {e}"),
    }
    let background = files.read("LbBf.dat").map_err(|e| e.to_string());
    let background = background.and_then(|b| Archive::parse(&b).map_err(|e| e.to_string()));
    match background
        .and_then(|a| svr_render3d::colanim::Table::parse_background(a).map_err(|e| e.to_string()))
    {
        Ok(t) => lib.background = t,
        Err(e) => eprintln!("3D view: LbBf.dat: {e}"),
    }
    for name in names {
        let file = match EffectFile::load(&mut files, name) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("3D view: no effects from {name}: {e}");
                continue;
            }
        };
        let fi = lib.files.len();
        lib.files.push(name);
        for (i, model) in file.models.iter().enumerate() {
            let Some(model) = model else { continue };
            match PreparedEffect::new(&file.archive, model.clone(), &mut lib.textures) {
                Ok(p) => {
                    lib.models.insert(model_key(fi, i), p);
                }
                Err(e) => eprintln!("3D view: {name} model {i}: {e}"),
            }
        }
        if let Some(group) = file.particles {
            lib.add_bank(name, ParticleBank::parse(&file.archive, group, file.textures));
        }
    }
    lib
}

impl EffectLibrary {
    fn add_bank(&mut self, name: &str, bank: svr_render3d::hsd::archive::Result<ParticleBank>) {
        match bank {
            Ok(b) => {
                self.image_base.push(self.images.len());
                self.images.extend(b.images.iter().cloned());
                self.banks.push(b);
            }
            Err(e) => eprintln!("3D view: no particles from {name}: {e}"),
        }
    }

    /// The stage's own particle bank too.
    pub fn add_particles(&mut self, stage: &StageFile) {
        let a = &stage.archive;
        if let Some(group) = a.public("map_ptcl") {
            self.add_bank(&stage.name, ParticleBank::parse(a, group, a.public("map_texg")));
        }
    }

    /// The bank holding generator `id`.
    pub fn bank(&self, id: u32) -> Option<&ParticleBank> {
        self.banks.iter().find(|b| b.holds(id))
    }
}

/// The effects on one frame: posed models (by model index), live particles and sword trails.
#[derive(Clone, Debug, Default)]
pub struct Shown {
    pub models: Vec<(usize, PosedEffect)>,
    /// Live particles, by bank (as [`EffectLibrary::banks`]).
    pub particles: Vec<Vec<Particle>>,
    /// Sword trails as quads (world space, drawn with the particles).
    pub trails: Vec<Sprite>,
}

/// The fighter of model `k` on frame `f` as its script sees it (`None`: not shown then).
pub(super) fn state_at(
    fighters: &[Fighter],
    models: &[(usize, u8)],
    track: &PlayerTrack,
    first: Frame,
    k: usize,
    f: Frame,
) -> Option<StateFrame> {
    let i = usize::try_from(f - first).ok()?;
    let s = track.at(i)?;
    let assets = &fighters.get(k)?.assets;
    let before = i.checked_sub(1).and_then(|i| track.at(i));
    (s.present && shown(models, k, s.character)).then(|| StateFrame {
        state: s.state,
        age: s.state_age,
        looped: before.is_some_and(|b| {
            b.state == s.state && s.state_age < b.state_age && assets.looped(b.state, b.state_age)
        }),
        wraps: assets.wraps(s.state, s.state_age),
    })
}

/// A fighter's joints as drawn on the frames asked for, each frame posed once.
pub(super) struct Joints<'a> {
    pub fighter: &'a Fighter,
    track: &'a PlayerTrack,
    first: Frame,
    /// Who throws it on a frame index: that one's file has its animation then.
    by: Thrower<'a>,
    posed: RefCell<HashMap<Frame, Rc<Vec<Mat4>>>>,
}

impl<'a> Joints<'a> {
    pub fn new(fighter: &'a Fighter, track: &'a PlayerTrack, first: Frame) -> Joints<'a> {
        Joints {
            fighter,
            track,
            first,
            by: &|_| None,
            posed: RefCell::default(),
        }
    }

    /// The same, thrown `by` whom.
    fn thrown(self, by: Thrower<'a>) -> Joints<'a> {
        Joints { by, ..self }
    }

    fn on(&self, n: Frame) -> Option<Rc<Vec<Mat4>>> {
        if let Some(j) = self.posed.borrow().get(&n) {
            return Some(j.clone());
        }
        let joints = puppets::joints_by(self.fighter, self.track, self.first, n, self.by)?;
        let j = Rc::new(self.fighter.assets.flattened(joints));
        self.posed.borrow_mut().insert(n, j.clone());
        Some(j)
    }

    /// What the replay says of its player on `n`.
    pub fn state(&self, n: Frame) -> Option<&PlayerState> {
        self.track.at(usize::try_from(n - self.first).ok()?)
    }

    /// Whether this fighter's model is the one drawn for its player on `n` (`models`: every
    /// loaded fighter's track and character; see [`shown`]).
    pub fn is_shown(&self, models: &[(usize, u8)], n: Frame) -> bool {
        let state = self.state(n);
        let me = (self.fighter.track, self.fighter.character);
        let k = models.iter().position(|m| *m == me);
        matches!((state, k), (Some(s), Some(k)) if shown(models, k, s.character))
    }

    pub fn joint(&self, n: Frame, joint: usize) -> Option<Mat4> {
        self.on(n)?.get(joint).copied()
    }

    fn point(&self, n: Frame, joint: usize) -> Option<Vec3> {
        let p = self.joint(n, joint)?.transform_point3(Vec3::ZERO);
        p.is_finite().then_some(p)
    }
}

/// Which foot a footstep command is about.
const OTHER_FOOT: u32 = 0x20000;

/// The effect of the water `f` stands in as it touches it (`ft_80084A80`; `None`: no water).
fn touches(f: &Fighter, game: &GameFrames, n: Frame, s: Option<&PlayerState>, how: Touch) -> Option<u32> {
    let s = s.filter(|s| !s.airborne)?;
    f.ground.splash(s.x, s.y, field(game, n), how)
}

/// Which of Pokémon Stadium's fields is up on frame `n` (its type in replays; the normal one on
/// other stages).
pub(super) fn field(game: &GameFrames, n: Frame) -> u16 {
    svr_render3d::stadium::fields_at(&super::screen::events(game), n)
        .up
        .kind
}

/// How far what lies on the floor under `f` is turned about the line of sight (level: 0, as in
/// the air).
fn slope(f: &Fighter, s: &PlayerState) -> f32 {
    if s.airborne {
        return 0.0;
    }
    let up = f.ground.normal(s.x, s.y);
    atan2(-up.x, up.y)
}

/// -1 facing left, else 1.
fn sign(facing: f32) -> f32 {
    if facing < 0.0 { -1.0 } else { 1.0 }
}

/// The frames in the last `back` on which the game took fighter `k`'s effects away with an action
/// ([`wipes`]): those of its script and of its move's code mark them for it.
fn wiped(f: &Fighter, at: impl Fn(Frame) -> Option<StateFrame>, frame: Frame, back: i32) -> Vec<Frame> {
    let marks = |events: Vec<(Frame, Event)>| -> HashSet<Frame> {
        let ends = |e: &Event| matches!(e, Event::Gfx { ends_with_action, .. } if *ends_with_action);
        events.iter().filter(|(_, e)| ends(e)).map(|(n, _)| *n).collect()
    };
    let (from, script) = (frame - back, |st| f.assets.script(st));
    let code = &f.assets.code;
    let marked = marks(script_events(code, &at, script, from, frame));
    let parting = marks(parting_events(code, &at, script, from, frame));
    // (the code marks those it means to end with the move)
    let held: HashSet<u16> = moves::moves_of(&f.assets.code)
        .filter(|m| matches!(m.start, Start::Enter(_)))
        .filter_map(|m| m.keep)
        .flatten()
        .copied()
        .collect();
    let keeps = |before, st, begins| keeps_effects(code, before, st, begins);
    let by_code = |n| at(n).is_some_and(|s| held.contains(&s.state));
    let state = |n| at(n).map(|s| s.state);
    let within = (from..=frame).filter(|&n| moves::clears(code, [n - 2, n - 1, n].map(state)));
    let mut all = wipes(
        code,
        &at,
        keeps,
        |n| marked.contains(&n) || by_code(n),
        |n| parting.contains(&n),
        from,
        frame,
    );
    all.extend(within);
    all.sort_unstable();
    all
}

/// What the script of a landing on frame `n` did, when the fighter was grabbed or hit on the very
/// frame ([`landed_between`]).
fn touched_down(f: &Fighter, joints: &Joints, n: Frame) -> Vec<(Frame, Event)> {
    let landing = joints.state(n - 1).zip(joints.state(n)).and_then(|(b, s)| {
        let there = b.present && s.present && b.character == s.character;
        landed_between(b.state, b.airborne, s.state, s.airborne).filter(|_| there)
    });
    let script = landing.and_then(|l| f.assets.script(l));
    let events = script.map(|s| s.between(None, 0.0)).unwrap_or_default();
    events.into_iter().map(|e| (n, e)).collect()
}

/// The star Kirby makes as he touches something on frame `n` ([`star`]): the effect, and where.
fn kirbys_star(f: &Fighter, joints: &Joints, n: Frame) -> Option<(Frame, Event)> {
    if f.assets.code != KIRBY {
        return None;
    }
    let run: Vec<_> = (n - 6..=n)
        .filter_map(|n| joints.state(n).map(|s| (s.airborne, s.state)))
        .collect();
    let moved = |a: Frame, b: Frame| Some(joints.state(b)?.x - joints.state(a)?.x);
    let toward = moved(n - 2, n - 1).map_or(1.0, sign);
    let at = star(&run, toward).filter(|_| run.len() == 7)?;
    // (as an offset from his root, which is turned the way he faces)
    let facing = sign(joints.state(n)?.facing);
    let offset = Vec3::new(0.0, at.y, at.x * facing) / f.assets.scale.max(0.01);
    Some((
        n,
        Event::Gfx {
            id: KIRBYS_STAR,
            bone: 0,
            common_bone: false,
            ends_with_action: false,
            offset,
            range: Vec3::ZERO,
        },
    ))
}

/// Every effect the fighters' scripts started in the last [`LOOKBACK`] frames that is still
/// showing on `frame`, placed as the game places it ([`dispatch`]), with those their colour
/// animations started (`colors`, as `fighters`; see [`super::colors`]).
fn script_effects(
    lib: &EffectLibrary,
    fighters: &[Fighter],
    game: &GameFrames,
    frame: Frame,
    colors: &[Colors],
    out: &mut Shown,
) {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    for (k, f) in fighters.iter().enumerate() {
        let Some(track) = game.players.get(f.track) else {
            continue;
        };
        let at = |n: Frame| state_at(fighters, &models, track, game.first, k, n);
        let by = |j: usize| thrower(fighters, &models, game, j, k).map(|t| &t.assets);
        let joints = Joints::new(f, track, game.first).thrown(&by);
        let facing_on = |n: Frame| {
            track
                .at(usize::try_from(n - game.first).ok()?)
                .map(|s| sign(s.facing))
        };
        // the way it faced as an event of frame `n` ran
        let faced_on = |n: Frame| {
            // (its code looks at it after its script ran)
            let code = &f.assets.code;
            let turns = at(n - 1).zip(at(n)).is_some_and(|(b, s)| {
                rollout::faces_after(code, b.state, s.state)
                    || b.state == s.state && facing::stays(code, s.state)
            });
            facing_on(if turns { n - 1 } else { n })
        };
        let mut events = script_events(
            &f.assets.code,
            at,
            |st| f.assets.script(st),
            frame - LOOKBACK,
            frame,
        );
        if let Some(c) = colors.get(k) {
            events.extend(c.effects.iter().cloned());
        }
        events.extend((frame - LOOKBACK..=frame).flat_map(|n| touched_down(f, &joints, n)));
        events.extend((frame - LOOKBACK..=frame).filter_map(|n| kirbys_star(f, &joints, n)));
        let own = events.len();
        let gone = wiped(f, at, frame, LOOKBACK);
        events.extend(parting_events(
            &f.assets.code,
            at,
            |st| f.assets.script(st),
            frame - LOOKBACK,
            frame,
        ));
        for (n, (f0, e)) in events.into_iter().enumerate() {
            let parting = n >= own;
            let (id, bone, common, offset, range) = match e {
                Event::Gfx {
                    id,
                    bone,
                    common_bone,
                    offset,
                    range,
                    ..
                } => (u32::from(id), bone, common_bone, offset, range),
                // the game places these at the root (`ftAction_80072E4C`)
                Event::SoundGfx { id } => {
                    let id = touches(f, game, f0, joints.state(f0), Touch::Land).unwrap_or(id);
                    (id, 0, false, Vec3::ZERO, Vec3::ZERO)
                }
                Event::Footstep { flags } => {
                    let Some(id) = touches(f, game, f0, joints.state(f0), Touch::Step) else {
                        continue;
                    };
                    let sole = f.assets.soles[usize::from(flags & OTHER_FOOT != 0)];
                    (id, sole, false, Vec3::ZERO, Vec3::ZERO)
                }
                _ => continue,
            };
            let spawns = dispatch::spawns(id);
            // dev aid for checking effects against the game: which ran, and where
            if std::env::var_os("SVR_FX_DEBUG").is_some() {
                eprintln!(
                    "fx: frame {frame} fighter {k} id {id:#x} bone {bone} at {offset:?} ± {range:?} started {f0} spawns {}",
                    spawns.len()
                );
            }
            if spawns.is_empty() {
                continue;
            }
            // a model goes then, a generator on a joint stops; its particles live on
            let end = gone.iter().copied().find(|&g| g > f0 || parting && g == f0);
            let mut turn = f0.unsigned_abs();
            let joint = match f.assets.spread.part(bone, &mut turn) {
                Some(part) => f.assets.script_bone(part, false),
                None => f.assets.script_bone(bone, common),
            };
            // (in the pose the old action left it in)
            let posed = f0 - i32::from(parting);
            let (Some(m), Some(facing)) = (joints.joint(posed, joint), faced_on(posed)) else {
                continue;
            };
            let seed = (f.track as u64) << 48 ^ (f0 as u64) << 16 ^ n as u64 ^ u64::from(id) << 32;
            let mut rng = Rng::new(seed);
            let jitter = Vec3::new(
                (rng.unit() * 2.0 - 1.0) * range.x,
                (rng.unit() * 2.0 - 1.0) * range.y,
                (rng.unit() * 2.0 - 1.0) * range.z,
            );
            let point = m.transform_point3(offset + jitter);
            let age = frame - f0;
            for (i, sp) in spawns.iter().enumerate() {
                let free = matches!(sp.thing, Thing::Generator(_)) && sp.anchor == Anchor::Point;
                let end = end.filter(|_| !free);
                if end == Some(f0) {
                    continue;
                }
                let seed = seed ^ (i as u64) << 8;
                let base = match sp.anchor {
                    Anchor::TransN => f.assets.trans_n(),
                    _ => joint,
                };
                // where it is `t` frames after it started
                let place = |t: i32| -> Option<Vec3> {
                    let n = f0 + t;
                    match sp.anchor {
                        Anchor::Point => Some(point),
                        Anchor::Joint | Anchor::JointTurning | Anchor::TransN => joints.point(n, base),
                        Anchor::JointPlus => Some(joints.point(n, base)? + offset),
                        Anchor::JointAbove => {
                            Some(joints.point(n, base)? + Vec3::Y * offset.y * f.assets.scale)
                        }
                    }
                };
                let attribute = |o| f.assets.attribute(o).unwrap_or(1.0);
                let size = match sp.size {
                    Size::One => 1.0,
                    Size::Fighter => f.assets.scale,
                    Size::Attribute(o) => attribute(o),
                    Size::FighterAttribute(o) => f.assets.scale * attribute(o),
                };
                let way = |t: i32| match sp.facing {
                    Facing::Follow => facing_on(f0 + t).unwrap_or(facing),
                    _ => facing,
                };
                let z = if sp.random_z {
                    Rng::new(seed ^ 0x5a).unit() * TAU
                } else if sp.floor {
                    joints.state(f0).map_or(0.0, |s| slope(f, s))
                } else {
                    0.0
                };
                let turn = |t: i32| {
                    let own = Mat3::from_rotation_z(z) * Mat3::from_rotation_y(sp.facing.turn(way(t)));
                    match sp.anchor {
                        Anchor::JointTurning => joints.joint(f0 + t, base).map_or(own, turn_of) * own,
                        _ => own,
                    }
                };
                match sp.thing {
                    Thing::Model { file, index } => {
                        let Some(key) = lib.key(file, index) else {
                            continue;
                        };
                        let placed = |t: i32| {
                            Some(
                                Mat4::from_translation(place(t)?)
                                    * Mat4::from_mat3(turn(t))
                                    * Mat4::from_scale(Vec3::splat(size)),
                            )
                        };
                        show_model(
                            lib,
                            key,
                            &placed,
                            Clock::running(age),
                            0,
                            Length::Until(sp.lifetime.map(i32::from), end.map(|e| e - f0)),
                            seed,
                            out,
                        );
                    }
                    Thing::Generator(gid) => {
                        let Some(pos) = place(0) else { continue };
                        // on the joint as it is; sized or offset, in a space of its own there
                        let whole = matches!(sp.anchor, Anchor::Joint | Anchor::TransN);
                        let plain = sp.facing == Facing::None && sp.size == Size::One;
                        let on = |t: i32| {
                            if whole {
                                joints.joint(f0 + t, base)
                            } else {
                                Some(Mat4::from_translation(place(t)?))
                            }
                        };
                        let space = Space::at(pos).turned(turn(0)).scaled(Vec3::splat(size));
                        let put = match (sp.anchor, on(0)) {
                            (Anchor::Point, _) if plain => Put::At(pos),
                            (Anchor::Point, _) | (_, None) => Put::Space(space),
                            (_, Some(joint)) if whole && plain => Put::Joint(joint),
                            (_, Some(joint)) => Put::JointSpace {
                                joint,
                                space,
                                scale: false,
                            },
                        };
                        let run = Run {
                            joint: Some(&on),
                            flip: sp.anchor == Anchor::Point && sp.facing.mirrors(way(0)),
                            stop: (sp.lifetime.map(|l| i32::from(l) - 1))
                                .into_iter()
                                .chain(end.map(|e| e - f0))
                                .min(),
                            ..Run::of(gid, put)
                        };
                        particles(lib, &run, seed, age, &mut out.particles);
                    }
                }
            }
        }
    }
}

/// How long an effect model shows.
#[derive(Clone, Copy)]
pub(super) enum Length {
    /// For its own length, or as long as the code that starts it says.
    Animation(Option<i32>),
    /// The same, but ended this many frames after it started, if it is.
    Until(Option<i32>, Option<i32>),
    /// For its own length, if it has one, or until this many frames after it started when the
    /// code that started it ends it sooner.
    Game(Option<i32>),
}

/// How far along an effect model's animation is on the frame it starts: the game animates it
/// once as it makes it (`efLib_AnimQueue`: its frame 0) and once more in its update later that
/// frame (`efLib_Update`).
const MODEL_FIRST_FRAME: i32 = 1;

/// The two clocks of an effect whose model stands still while its fighter is in hitlag
/// (`efLib_PauseAll`): the model's age, and the frames gone by, which its particles count (nothing
/// stops those).
#[derive(Clone, Copy)]
pub(super) struct Clock<'a> {
    /// The frame, counted from its start, each age was reached on (empty: it never stood still).
    reached: &'a [i32],
    /// The frames gone by now.
    now: i32,
}

impl Clock<'_> {
    /// Of an effect that never stands still, `now` frames after it started.
    pub(super) fn running(now: i32) -> Clock<'static> {
        Clock { reached: &[], now }
    }

    /// The model's age `t` frames after the start.
    fn age(&self, t: i32) -> i32 {
        if self.reached.is_empty() {
            return t;
        }
        self.reached.partition_point(|&r| r <= t).saturating_sub(1) as i32
    }

    /// The frames gone by when the model reached `age` (one it hasn't reached: as if it ran on).
    fn frames(&self, age: i32) -> i32 {
        let Some(&last) = self.reached.last() else {
            return age;
        };
        let known = usize::try_from(age).ok().and_then(|a| self.reached.get(a));
        known
            .copied()
            .unwrap_or(last.max(self.now) + age + 1 - self.reached.len() as i32)
    }
}

/// Effect model `key` started `clock.now` frames ago, placed `t` frames after it started by
/// `placed`, shown for `length`, with the particles its animation starts on its joints. Its
/// animation is `ahead` frames further along than other effects'.
#[allow(clippy::too_many_arguments)]
pub(super) fn show_model(
    lib: &EffectLibrary,
    key: usize,
    placed: &dyn Fn(i32) -> Option<Mat4>,
    clock: Clock<'_>,
    ahead: i32,
    length: Length,
    seed: u64,
    out: &mut Shown,
) {
    let Some(model) = lib.models.get(&key) else {
        return;
    };
    // (the game counts a length it is given down from it, its own from one more)
    let own = |l: Option<i32>| Some(l.map_or(model.lifetime().unwrap_or(0), |l| l - 1));
    let (life, ended) = match length {
        Length::Animation(l) => (own(l), None),
        Length::Until(l, ended) => (own(l), ended),
        Length::Game(l) => (model.lifetime(), l),
    };
    let life = life.into_iter().chain(ended).min();
    let ahead = ahead + MODEL_FIRST_FRAME;
    let age = clock.age(clock.now);
    if life.is_none_or(|l| age < l)
        && let Some(pl) = placed(age)
    {
        out.models.push((key, model.pose((age + ahead) as f32, pl)));
    }
    model_particles(lib, model, placed, clock, ahead, life, ended, seed, out);
}

/// The particles effect model `model`'s animation starts on its joints: `ahead` frames into it
/// on the frame it starts, shown for `life` frames, ended by the code that started it on frame
/// `ended` (its generators then stop; when it only runs out they go on where its joints were).
#[allow(clippy::too_many_arguments)]
fn model_particles(
    lib: &EffectLibrary,
    model: &PreparedEffect,
    placed: &dyn Fn(i32) -> Option<Mat4>,
    clock: Clock<'_>,
    ahead: i32,
    life: Option<i32>,
    ended: Option<i32>,
    seed: u64,
    out: &mut Shown,
) {
    let age = clock.age(clock.now);
    for (j, (at, emit)) in model.model.emitted((age + ahead) as f32).into_iter().enumerate() {
        // the frame its key is reached on
        let reached = (at.ceil() as i32 - ahead).max(0);
        if life.is_some_and(|l| reached >= l) {
            continue;
        }
        let start = clock.frames(reached) + i32::from(emit.still);
        let on_joint = |t: i32| {
            let n = clock.age(start + t);
            let n = life.map_or(n, |l| n.min(l - 1)).max(0);
            let root = placed(n)?;
            let joints = model.joints((n + ahead) as f32, root);
            Some((*joints.get(emit.joint)?, *joints.first()?))
        };
        let Some((joint, root)) = on_joint(0) else {
            continue;
        };
        let follow = |t: i32| on_joint(t).map(|(m, _)| m);
        let run = Run {
            joint: Some(&follow),
            stop: ended.map(|e| clock.frames(e) - start),
            ..Run::of(emit.id, started_by_model(emit.id, joint, root, emit.still))
        };
        particles(
            lib,
            &run,
            seed ^ (j as u64) << 4,
            clock.now - start,
            &mut out.particles,
        );
    }
}

/// A particle generator to run: how it is put in the world, whether its textures are mirrored,
/// when it is stopped (frames after it started), and the joint it is on `t` frames after it
/// started.
pub(super) struct Run<'f> {
    pub id: u32,
    pub put: Put,
    pub flip: bool,
    pub stop: Option<i32>,
    pub joint: Option<&'f dyn Fn(i32) -> Option<Mat4>>,
}

impl Run<'_> {
    pub fn of(id: u32, put: Put) -> Run<'static> {
        Run {
            id,
            put,
            flip: false,
            stop: None,
            joint: None,
        }
    }
}

/// Generator `run` started `age` frames ago (0: on this frame), its live particles added to
/// `out`.
pub(super) fn particles(lib: &EffectLibrary, run: &Run, seed: u64, age: i32, out: &mut Vec<Vec<Particle>>) {
    let id = run.id;
    let Some(k) = lib.banks.iter().position(|b| b.holds(id)) else {
        return;
    };
    if out.len() < lib.banks.len() {
        out.resize_with(lib.banks.len(), Vec::new);
    }
    let mut sys = System::new(&lib.banks[k], seed ^ u64::from(id));
    let Some(g) = sys.spawn(id, run.put) else {
        return;
    };
    if run.flip {
        sys.generators[g].kind |= kind::FLIP_S;
    }
    for t in 0..=age {
        if run.stop == Some(t) {
            sys.stop();
        }
        sys.step(run.joint.and_then(|f| f(t)));
        if sys.is_empty() {
            return;
        }
    }
    out[k].extend(sys.shown());
}

/// A fighter's middle on a frame (the mean of its joints), `None` when it isn't drawn.
fn middle(f: &Fighter, track: &PlayerTrack, first: Frame, frame: Frame) -> Option<Vec3> {
    let joints = puppets::joints(f, track, first, frame)?;
    let points: Vec<Vec3> = joints
        .iter()
        .map(|m| m.transform_point3(Vec3::ZERO))
        .filter(|p| p.is_finite())
        .collect();
    (!points.is_empty()).then(|| points.iter().sum::<Vec3>() / points.len() as f32)
}

/// How long a hit's effect is followed (frames; longer than any of them shows).
const HIT_SHOWS: i32 = 60;

/// The damage actions (`DamageHi1` to `DamageFlyRoll`): their value is the hitstun left.
const DAMAGE: std::ops::RangeInclusive<u16> = 75..=91;
/// `DamageIce`: frozen by a hit.
const FROZEN: u16 = 325;

/// The knockback of a hit after which fighter `f` is `now`, on frame index `i`: its hitstun is 0.4 times it, and the
/// speed that throws it 0.03 times (its own from then on, in the ice). Worked out for a buried
/// one ([`blows`]).
pub(super) fn knockback(f: &Fighter, now: &PlayerState, i: Option<usize>) -> f32 {
    if DAMAGE.contains(&now.state) {
        now.misc / 0.4
    } else if now.state == FROZEN {
        now.velocity[0].hypot(now.velocity[1]) / 0.03
    } else if now.state == BURIED {
        i.and_then(|i| f.cues.struck(i)).map_or(0.0, |(_, b)| b.knockback)
    } else if DOWN_DAMAGE.contains(&now.state) {
        let blow = i.and_then(|i| f.cues.struck(i).filter(|(at, _)| *at == i));
        blow.map_or(0.0, |(_, b)| b.knockback)
    } else {
        0.0
    }
}

/// Whether the damage between two frames does nothing else to who took it: that of being off the
/// screen for a while, or of Fox's laser.
pub(super) fn unmoved(before: &PlayerState, now: &PlayerState) -> bool {
    now.state == before.state && now.state_age >= before.state_age && now.hitlag <= 0.0
}

/// Whether a throw ends between two frames by putting the one thrown on the floor: it takes no hit
/// of its own then.
pub(super) fn into_the_floor(before: &PlayerState, now: &PlayerState) -> bool {
    THROWN[0].contains(&before.state) && matches!(now.state, 183 | 191)
}

/// The states of being thrown: the common throws, Donkey Kong's cargo throws, the Falcon Dive,
/// Bowser's Klaw and Mewtwo's Confusion.
const THROWN: [std::ops::RangeInclusive<u16>; 5] = [239..=243, 271..=275, 281..=282, 286..=287, 303..=304];

/// Where on `hit` a hit on fighter `k` landed and how (see `svr_render3d::effects::hits`): the
/// first hitbox of another fighter's or an item's script that touches one of its hurtboxes.
/// `None` when none does.
pub(super) fn landing(
    fighters: &[Fighter],
    places: &Places,
    game: &GameFrames,
    k: usize,
    hit: Frame,
) -> Option<(Vec3, Landed)> {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    let state = |j: usize, n: Frame| {
        let f = fighters.get(j)?;
        let s = game
            .players
            .get(f.track)?
            .at(usize::try_from(n - game.first).ok()?)?;
        shown(&models, j, s.character).then_some(*s)
    };
    let (before, now) = (state(k, hit - 1)?, state(k, hit)?);
    let hurt = hurt_places(fighters, k, game, &before, &now, hit);
    // what it dealt, as worn down or charged up as it was
    let dealt = now.percent - before.percent;
    // (a move's code may have given its hitbox another damage than its script)
    let hit_by = |dealt| touching(fighters, places, game, Struck::Fighter(k), hit, &hurt, dealt);
    let (p, h, _) = hit_by(Some(dealt)).or_else(|| hit_by(None))?;
    let landed = Landed {
        element: h.element,
        damage: dealt,
        severity: h.severity,
        knockback: knockback(&fighters[k], &now, usize::try_from(hit - game.first).ok()),
    };
    Some((p, landed))
}

/// Whose hit the one on the player of track `k` on frame `hit` was, as far as the replay tells.
pub(super) fn struck_by_whom(game: &GameFrames, k: usize, hit: Frame) -> Option<usize> {
    let me = game.players.get(k)?;
    let i = usize::try_from(hit - game.first).ok()?;
    let others = || {
        game.players
            .iter()
            .enumerate()
            .filter(|(j, t)| *j != k && t.port != me.port)
    };
    // who stops with it hit it, else the nearest one
    let stops = others().find(|(_, t)| t.at(i).is_some_and(|s| s.hitlag > 0.0));
    let s = me.at(i)?;
    let far = |t: &PlayerTrack| t.at(i).map_or(f32::MAX, |o| (o.x - s.x).hypot(o.y - s.y));
    let near = || others().min_by(|(_, a), (_, b)| far(a).total_cmp(&far(b)));
    stops.or_else(near).map(|(j, _)| j)
}

/// The hitbox that hit fighter `k` on frame `hit`, as [`landing`] finds it.
pub(super) fn struck_by(
    fighters: &[Fighter],
    places: &Places,
    game: &GameFrames,
    k: usize,
    hit: Frame,
) -> Option<Hitbox> {
    let track = game.players.get(fighters.get(k)?.track)?;
    let on = |n: Frame| track.at(usize::try_from(n - game.first).ok()?);
    let (before, now) = (on(hit - 1)?, on(hit)?);
    let hurt = hurt_places(fighters, k, game, before, now, hit);
    let by = |dealt| touching(fighters, places, game, Struck::Fighter(k), hit, &hurt, dealt);
    let dealt = Some(now.percent - before.percent).filter(|d| *d > 0.0);
    by(dealt).or_else(|| by(None)).map(|t| t.1)
}

/// `Bury`: stuck in the floor.
pub(super) const BURIED: u16 = 294;
/// The hurt actions of hits that send flying, but for those the game picks by the dice or the way
/// they send.
const HURT_FLYING: std::ops::RangeInclusive<u16> = 87..=91;

/// `DownDamageU` and `-D`: hit while lying on the floor.
const DOWN_DAMAGE: [u16; 2] = [185, 193];

/// The element of the hit a throw lets fighter `k` go with on frame `n`, when one does.
pub(super) fn let_go(fighters: &[Fighter], game: &GameFrames, k: usize, n: Frame) -> Option<u8> {
    let i = usize::try_from(n - game.first).ok()?;
    let track = game.players.get(fighters.get(k)?.track)?;
    let (before, now) = (track.at(i.checked_sub(1)?)?, track.at(i)?);
    if before.state == now.state || !THROWN.iter().any(|r| r.contains(&before.state)) {
        return None;
    }
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    let by = thrower(fighters, &models, game, i - 1, k)?;
    let does = game.players.get(by.track)?.at(i - 1)?;
    let mut events = by.assets.script(does.state)?.events.iter();
    events.find_map(|(_, e)| match e {
        Event::ThrowHit { idx: 0, element } => Some(*element),
        _ => None,
    })
}

/// Work out what the hits of the whole game did to fighters who stood on the ground, for
/// [`super::wear::Cues::struck`]: those who fly from them, those who are buried and those who
/// lay there.
fn blows(
    knock: &Knock,
    fighters: &[Fighter],
    items: &ItemLibrary,
    game: &GameFrames,
) -> Vec<Vec<(usize, Blow)>> {
    let places = Places::new(items, fighters, game);
    let of = |k: usize, f: &Fighter| {
        let track = game.players.get(f.track)?;
        let blow = |i: usize| {
            let (b, s) = (track.at(i.checked_sub(1)?)?, track.at(i)?);
            let new = b.state != s.state || s.state_age < b.state_age;
            let lying = DOWN_DAMAGE.contains(&s.state);
            let hurt = s.state == BURIED || lying || HURT_FLYING.contains(&s.state);
            let stood = lying || !b.airborne;
            if !(new && hurt && s.hitlag > 0.0 && stood) || s.character != f.character {
                return None;
            }
            let hit = game.first + i32::try_from(i).ok()?;
            let boxes = hurt_places(fighters, k, game, b, s, hit);
            let by = |dealt| touching(fighters, &places, game, Struck::Fighter(k), hit, &boxes, dealt);
            let (p, h, _) = by(Some(s.percent - b.percent)).or_else(|| by(None))?;
            let up = f.ground.normal(s.x, s.y);
            // (it is turned toward where the hit came from, and sent the other way)
            let steep = knock.drives_in(h.angle, up, -s.facing.signum());
            if s.state != BURIED && !lying {
                return Some((
                    i,
                    Blow {
                        knockback: s.misc / 0.4,
                        action: s.state,
                        driven_in: steep,
                    },
                ));
            }
            let weight = f.assets.attribute(knock::WEIGHT)?;
            let knockback = knock.knockback(&h, weight, s.percent);
            if lying {
                let action = s.state;
                let blow = Blow {
                    knockback,
                    action,
                    driven_in: false,
                };
                return Some((i, blow));
            }
            let level = knock.level(knockback);
            let near = |t: &Target| {
                let (_, over) = hits::touch(p, p, 0.0, t.0, t.1, t.2, t.3);
                -over
            };
            let heights = f.assets.hurtboxes.iter().map(|h| h.height);
            let hit = boxes
                .iter()
                .zip(heights)
                .min_by(|a, b| near(a.0).total_cmp(&near(b.0)));
            let action = knock::hurt_action(level, hit.map_or(1, |h| h.1));
            Some((
                i,
                Blow {
                    knockback,
                    action,
                    driven_in: steep && level == 3,
                },
            ))
        };
        Some((0..track.len()).filter_map(blow).collect())
    };
    let all = fighters.iter().enumerate();
    all.map(|(k, f)| of(k, f).unwrap_or_default()).collect()
}

/// The hurtboxes of `victim` as a hit on frame `hit` found them: its last frame's action
/// (`before`) one frame on, where it is `now`.
fn hurt_places(
    fighters: &[Fighter],
    k: usize,
    game: &GameFrames,
    before: &PlayerState,
    now: &PlayerState,
    hit: Frame,
) -> Vec<Target> {
    let victim = &fighters[k];
    let body = if THROWN[0].contains(&before.state) && before.state == now.state {
        thrown_joints(fighters, game, k, hit)
    } else {
        None
    };
    let body = body.unwrap_or_else(|| struck_joints(victim, game, before, now, hit));
    let boxes = victim.assets.hurtboxes.iter();
    boxes
        .filter_map(|h| {
            let m = *body.get(h.bone)?;
            Some((m.transform_point3(h.a), m.transform_point3(h.b), h.radius, m))
        })
        .collect()
}

/// The joints of fighter `k` on frame `n`, being thrown: its thrower's file has its animation.
fn thrown_joints(fighters: &[Fighter], game: &GameFrames, k: usize, n: Frame) -> Option<Vec<Mat4>> {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    let f = &fighters[k];
    let track = game.players.get(f.track)?;
    let by = |j: usize| thrower(fighters, &models, game, j, k).map(|t| &t.assets);
    puppets::joints_by(f, track, game.first, n, &by)
}

/// The joints of `f` as a hit on it on frame `hit` found them: its last frame's action
/// (`before`) one frame on, where it is `now`.
fn struck_joints(
    f: &Fighter,
    game: &GameFrames,
    before: &PlayerState,
    now: &PlayerState,
    hit: Frame,
) -> Vec<Mat4> {
    let turned =
        attitude_on(f, game, hit - 1).unwrap_or_else(|| Mat4::from_rotation_y(before.facing * FRAC_PI_2));
    let place = Mat4::from_translation(Vec3::new(now.x, now.y, 0.0)) * turned;
    f.assets
        .pose_joints(before.state, next_age(before), before.airborne, place)
        .0
}

/// How far a fighter's action is a frame after `s`, if nothing happens to it.
fn next_age(s: &PlayerState) -> f32 {
    s.state_age + if s.hitlag > 0.0 { 0.0 } else { 1.0 }
}

/// What a fighter that is `now` in one action and was in another a frame `before` was doing when
/// the frame's hits were looked for: hit itself just then, both attacks land (a trade), and its
/// own went on until then.
fn attacking(before: Option<&PlayerState>, now: &PlayerState) -> (u16, f32, bool) {
    match before.filter(|b| b.state != now.state && DAMAGE.contains(&now.state)) {
        Some(b) => (b.state, next_age(b), true),
        None => (now.state, now.state_age, false),
    }
}

/// How `f`'s whole body is turned on frame `n`.
fn attitude_on(f: &Fighter, game: &GameFrames, n: Frame) -> Option<Mat4> {
    let i = usize::try_from(n - game.first).ok()?;
    Some(puppets::attitude(f, game.players.get(f.track)?, i))
}

/// A capsule something can be hit on: its ends, radius and the joint it hangs from.
pub(super) type Target = (Vec3, Vec3, f32, Mat4);

/// Who is hit: a fighter (its place in the list) or an item (its spawn id).
#[derive(Clone, Copy)]
enum Struck {
    Fighter(usize),
    Item(u32),
}

/// Where on `hit` another fighter's or an item's hitbox touched one of the `targets` of `struck`,
/// which, and whether it was an item's: the first that touches, as in the game, else the nearest within [`NEAR_MISS`] (our poses can
/// be a little off the game's). When it `dealt` damage, hitboxes that can't have dealt so much
/// or so little are only taken when none that could is on.
fn touching(
    fighters: &[Fighter],
    places: &Places,
    game: &GameFrames,
    struck: Struck,
    hit: Frame,
    targets: &[Target],
    dealt: Option<f32>,
) -> Option<(Vec3, Hitbox, bool)> {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    let state = |j: usize, n: Frame| {
        let f = fighters.get(j)?;
        let s = game
            .players
            .get(f.track)?
            .at(usize::try_from(n - game.first).ok()?)?;
        shown(&models, j, s.character).then_some(*s)
    };
    let (victim, me) = match struck {
        Struck::Fighter(k) => (Some(fighters.get(k)?), None),
        Struck::Item(id) => (None, Some(id)),
    };
    let mut best: Option<(f32, Vec3, Hitbox)> = None;
    for (j, o) in fighters.iter().enumerate() {
        if victim.is_some_and(|v| o.track == v.track) {
            continue;
        }
        let Some(s) = state(j, hit) else { continue };
        let before = state(j, hit - 1);
        let (action, age, traded) = attacking(before.as_ref(), &s);
        let Some(script) = o.assets.script(action) else {
            continue;
        };
        let on = hits::active(script, age);
        if on.iter().all(Option::is_none) {
            continue;
        }
        let Some(track) = game.players.get(o.track) else {
            continue;
        };
        let joints = match &before {
            Some(b) if traded => struck_joints(o, game, b, &s, hit),
            _ => match puppets::joints(o, track, game.first, hit) {
                Some(joints) => joints,
                None => continue,
            },
        };
        // last frame's hitboxes, where the same action ran on
        let last = before.filter(|p| p.state == action && p.state_age <= age);
        let last_on = last.map(|p| hits::active(script, p.state_age));
        let last_joints = last.and_then(|_| puppets::joints(o, track, game.first, hit - 1));
        let could = |h: &Hitbox| dealt.is_none_or(|d| hits::could_deal(f32::from(h.damage), d, action));
        let any = on.iter().flatten().any(could);
        for (id, h) in on.iter().enumerate() {
            let Some(h) = h.as_ref().filter(|h| !any || could(h)) else {
                continue;
            };
            let scale = if h.ignore_scale { 1.0 } else { o.assets.scale };
            let offset = if h.ignore_scale {
                h.offset / o.assets.scale.max(0.01)
            } else {
                h.offset
            };
            let joint = o.assets.script_bone(h.bone, h.common_bone);
            let Some(to) = joints.get(joint).map(|m| m.transform_point3(offset)) else {
                continue;
            };
            let from = match (&last_on, &last_joints) {
                (Some(l), Some(lj)) if l[id] == Some(*h) => {
                    lj.get(joint).map_or(to, |m| m.transform_point3(offset))
                }
                _ => to,
            };
            let r = h.size * scale;
            for &(a, b, hr, m) in targets {
                let (p, overlap) = hits::touch(from, to, r, a, b, hr, m);
                // the first that touches wins, as in the game
                if overlap >= 0.0 {
                    return Some((p, *h, false));
                }
                if best.is_none_or(|(g, _, _)| -overlap < g) {
                    best = Some((-overlap, p, *h));
                }
            }
        }
    }
    let port = victim.and_then(|v| game.players.get(v.track)).map(|t| t.port);
    let by_item = item_effects::touching(places, game, port, me, hit, targets);
    if let Some((gap, p, h)) = by_item
        && best.is_none_or(|(g, _, _)| gap < g)
        && gap <= NEAR_MISS
    {
        return Some((p, h, true));
    }
    best.filter(|(gap, _, _)| *gap <= NEAR_MISS)
        .map(|(_, p, h)| (p, h, false))
}

/// How far a hitbox may miss the victim in our poses and still be taken for the one that hit
/// (world units).
const NEAR_MISS: f32 = 3.0;

/// The effects of the hits in the last [`HIT_SHOWS`] frames, where each landed and by its
/// element (see `svr_render3d::effects::hits`).
fn hits(
    lib: &EffectLibrary,
    places: &Places,
    fighters: &[Fighter],
    game: &GameFrames,
    frame: Frame,
    out: &mut Shown,
) {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    for (k, f) in fighters.iter().enumerate() {
        let Some(track) = game.players.get(f.track) else {
            continue;
        };
        let state = |n: Frame| {
            let s = track.at(usize::try_from(n - game.first).ok()?)?;
            shown(&models, k, s.character).then_some(*s)
        };
        let percent = |n: Frame| state(n).map(|s| s.percent);
        for hit in damage_frames(percent, frame - HIT_SHOWS, frame) {
            let Some(now) = state(hit) else { continue };
            // a throw's own damage, as it lets go, has no spark (`ftCo_800DDDE4`)
            if state(hit - 1).is_some_and(|b| {
                b.state != now.state && THROWN.iter().any(|r| r.contains(&b.state))
                    || swallowed(b.state, now.state)
            }) {
                continue;
            }
            let (pos, landed) = match landing(fighters, places, game, k, hit) {
                Some(l) => l,
                None => {
                    // no hitbox we know of: a normal hit near the victim
                    let Some(victim) = middle(f, track, game.first, hit) else {
                        continue;
                    };
                    let others = fighters
                        .iter()
                        .enumerate()
                        .filter(|(j, o)| *j != k && o.track != f.track);
                    let attackers =
                        others.filter_map(|(_, o)| middle(o, game.players.get(o.track)?, game.first, hit));
                    let damage = now.percent - percent(hit - 1).unwrap_or(now.percent);
                    let knockback = knockback(f, &now, usize::try_from(hit - game.first).ok());
                    let landed = Landed {
                        element: hits::element::NORMAL,
                        damage,
                        severity: 1,
                        knockback,
                    };
                    (hit_point(victim, attackers, HIT_REACH), landed)
                }
            };
            if std::env::var_os("SVR_FX_DEBUG").is_some() && hit == frame {
                eprintln!("hit: frame {hit} fighter {k} at {pos} {landed:?}");
            }
            let seed = (f.track as u64) << 48 ^ (hit as u64) << 8 ^ 0x4849;
            let streaks = f.assets.attribute_int(SPARK_KIND).is_some_and(|v| v == 0);
            // (the hit turns it round only after its sparks are made)
            let faced = state(hit - 1).map_or(now.facing, |b| b.facing);
            burst(lib, (pos, faced), landed, streaks, seed, frame - hit, out);
        }
    }
}

/// The sparks of throws' hits without damage on the one thrown (Samus's up throw, Kirby's and
/// Peach's down throws), in the last [`HIT_SHOWS`] frames.
fn taps(lib: &EffectLibrary, fighters: &[Fighter], game: &GameFrames, frame: Frame, out: &mut Shown) {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    for (k, f) in fighters.iter().enumerate() {
        let Some(track) = game.players.get(f.track) else {
            continue;
        };
        for n in (frame - HIT_SHOWS).max(game.first + 1)..=frame.min(game.last) {
            let Ok(i) = usize::try_from(n - game.first) else {
                continue;
            };
            let Some(now) = track
                .at(i)
                .filter(|s| THROWN[0].contains(&s.state) && shown(&models, k, s.character))
            else {
                continue;
            };
            let by = thrower(fighters, &models, game, i, k);
            let Some((by, holding)) = by.and_then(|t| Some((t, game.players.get(t.track)?))) else {
                continue;
            };
            let Some(s) = holding.at(i).filter(|s| s.hitlag <= 0.0) else {
                continue;
            };
            let from = holding.at(i - 1).filter(|b| b.state == s.state);
            let Some(h) = (by.assets.script(s.state))
                .and_then(|script| hits::taps(script, from.map(|b| b.state_age), s.state_age).next())
            else {
                continue;
            };
            let (Some(own), Some(body)) = (
                puppets::joints(by, holding, game.first, n),
                thrown_joints(fighters, game, k, n),
            ) else {
                continue;
            };
            let Some(at) = own.get(by.assets.script_bone(h.bone, h.common_bone)) else {
                continue;
            };
            let at = at.transform_point3(h.offset);
            let mut touched = f.assets.hurtboxes.iter().filter_map(|b| {
                let m = *body.get(b.bone)?;
                let ends = [b.a, b.b].map(|p| m.transform_point3(p));
                let r = h.size * by.assets.scale;
                let (p, overlap) = hits::touch(at, at, r, ends[0], ends[1], b.radius, m);
                (overlap >= 0.0).then_some(p)
            });
            let Some(pos) = touched.next() else {
                continue;
            };
            let landed = Landed {
                element: h.element,
                damage: 0.0,
                severity: h.severity,
                knockback: 0.0,
            };
            let seed = (f.track as u64) << 48 ^ (n as u64) << 8 ^ 0x5441;
            let streaks = f.assets.attribute_int(SPARK_KIND).is_some_and(|v| v == 0);
            burst(lib, (pos, now.facing), landed, streaks, seed, frame - n, out);
        }
    }
}

/// What a hit that `landed` at a place, on something facing some way, shows `age` frames later.
fn burst(
    lib: &EffectLibrary,
    (pos, facing): (Vec3, f32),
    landed: Landed,
    streaks: bool,
    seed: u64,
    age: i32,
    out: &mut Shown,
) {
    let Some(limits) = lib.sparks else { return };
    let mut rng = Rng::new(seed);
    let mut roll = |n: i32| (rng.unit() * n.max(1) as f32) as i32;
    let (spawns, size) = hits::effect(landed, limits, streaks, &mut roll);
    for (i, sp) in spawns.iter().enumerate() {
        let seed = seed ^ (i as u64) << 4;
        let z = if sp.random_z {
            Rng::new(seed ^ 0x5a).unit() * TAU
        } else {
            0.0
        };
        let turn = Mat3::from_rotation_z(z) * Mat3::from_rotation_y(sp.facing.turn(facing));
        match sp.thing {
            Thing::Model { file, index } => {
                let Some(key) = lib.key(file, index) else { continue };
                let placed = |_: i32| {
                    Some(
                        Mat4::from_translation(pos)
                            * Mat4::from_mat3(turn)
                            * Mat4::from_scale(Vec3::splat(size)),
                    )
                };
                let clock = Clock::running(age);
                show_model(lib, key, &placed, clock, 0, Length::Animation(None), seed, out);
            }
            Thing::Generator(id) => {
                let put = if sp.facing == Facing::None {
                    Put::At(pos)
                } else {
                    Put::Space(Space::at(pos).turned(turn))
                };
                let run = Run {
                    flip: sp.facing.mirrors(facing),
                    ..Run::of(id, put)
                };
                particles(lib, &run, seed, age, &mut out.particles);
            }
        }
    }
}

/// The effects of the hits on items (Shy Guys, bombs, ...) in the last [`HIT_SHOWS`] frames
/// (`it_80270E30`): by the hit's element on a stage's own items, on others always a normal spark.
fn item_hits(
    lib: &EffectLibrary,
    places: &Places,
    fighters: &[Fighter],
    game: &GameFrames,
    frame: Frame,
    out: &mut Shown,
) {
    for hit in (frame - HIT_SHOWS).max(game.first + 1)..=frame.min(game.last) {
        for it in game.items(hit) {
            let was = game.items(hit - 1).iter().find(|b| b.spawn_id == it.spawn_id);
            let dealt = it.damage.saturating_sub(was.map_or(0, |b| b.damage));
            if dealt == 0 {
                continue;
            }
            let Some(m) = places.model(it.kind) else { continue };
            // (as the hit found it)
            let joints = places.joints(was.unwrap_or(it), hit - i32::from(was.is_some()));
            let moved = was.map_or(Vec3::ZERO, |b| Vec3::new(it.x - b.x, it.y - b.y, 0.0));
            let targets: Vec<Target> = m
                .article
                .hurtboxes
                .iter()
                .filter_map(|h| {
                    let m = Mat4::from_translation(moved) * *joints.get(h.bone)?;
                    Some((m.transform_point3(h.a), m.transform_point3(h.b), h.radius, m))
                })
                .collect();
            let me = Struck::Item(it.spawn_id);
            let by = |dealt| touching(fighters, places, game, me, hit, &targets, dealt);
            let touched = by(Some(f32::from(dealt))).or_else(|| by(None));
            let (pos, element) = match touched {
                Some((p, h, _)) if it.kind >= svr_render3d::item::FIRST_OF_STAGES => (p, h.element),
                Some((p, ..)) => (p, hits::element::NORMAL),
                None => (Vec3::new(it.x, it.y, 0.0), hits::element::NORMAL),
            };
            let landed = Landed {
                element,
                damage: f32::from(dealt),
                severity: 0,
                knockback: 0.0,
            };
            let seed = u64::from(it.spawn_id) << 40 ^ (hit as u64) << 8 ^ 0x4954;
            burst(lib, (pos, it.facing), landed, false, seed, frame - hit, out);
        }
    }
}

/// `ReboundStop`: two attacks met and stopped each other.
const REBOUND_STOP: u16 = 237;

/// The spark where two attacks met (`ftColl_8007699C`, effect 0x41C), between the two hitboxes.
const CLANK_SPARK: u32 = 0x5D;

/// The sparks of the attacks that met in the last [`HIT_SHOWS`] frames. The replay shows them by
/// the state the fighters are stopped in (attacks met in the air don't stop, and aren't seen).
fn clanks(
    lib: &EffectLibrary,
    places: &Places,
    fighters: &[Fighter],
    game: &GameFrames,
    frame: Frame,
    out: &mut Shown,
) {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    let state = |k: usize, n: Frame| {
        let f = fighters.get(k)?;
        let s = game
            .players
            .get(f.track)?
            .at(usize::try_from(n - game.first).ok()?)?;
        shown(&models, k, s.character).then_some(*s)
    };
    for n in frame - HIT_SHOWS + 1..=frame {
        let mut sparks: Vec<Vec3> = Vec::new();
        for (k, f) in fighters.iter().enumerate() {
            let (Some(b), Some(s)) = (state(k, n - 1), state(k, n)) else {
                continue;
            };
            if s.state != REBOUND_STOP || b.state == REBOUND_STOP {
                continue;
            }
            // its own hitboxes as they met the other's
            let Some(script) = f.assets.script(b.state) else {
                continue;
            };
            let turned =
                attitude_on(f, game, n - 1).unwrap_or_else(|| Mat4::from_rotation_y(b.facing * FRAC_PI_2));
            let place = Mat4::from_translation(Vec3::new(s.x, s.y, 0.0)) * turned;
            let age = b.state_age + 1.0;
            let (joints, _, _) = f.assets.pose_joints(b.state, age, b.airborne, place);
            let targets: Vec<Target> = hits::active(script, age)
                .into_iter()
                .flatten()
                .filter_map(|h| {
                    let m = *joints.get(f.assets.script_bone(h.bone, h.common_bone))?;
                    let p = m.transform_point3(h.offset);
                    Some((p, p, h.size * f.assets.scale, Mat4::IDENTITY))
                })
                .collect();
            // the point is on this hitbox toward the other one: about between the two
            let at = match touching(fighters, places, game, Struck::Fighter(k), n, &targets, None) {
                Some((p, ..)) => p,
                None => match targets.first() {
                    Some(t) => t.0,
                    None => continue,
                },
            };
            // both fighters stopped: one spark for the pair
            if sparks.iter().all(|p| p.distance(at) > CLANK_SAME) {
                sparks.push(at);
            }
        }
        for (i, at) in sparks.into_iter().enumerate() {
            let seed = (n as u64) << 8 ^ i as u64 ^ 0x434c_0000_0000;
            particles(
                lib,
                &Run::of(CLANK_SPARK, Put::At(at)),
                seed,
                frame - n,
                &mut out.particles,
            );
        }
    }
}

/// The sparks of attacks that hurt nobody in the last [`HIT_SHOWS`] frames: those that met an
/// item's (`ftColl_80077970`), and those that hit somebody invincible (`ftColl_80076ED8`). It
/// shows by the fighter stopping for a moment though it hit nobody, or by the item being gone.
fn harmless(
    lib: &EffectLibrary,
    places: &Places,
    fighters: &[Fighter],
    game: &GameFrames,
    frame: Frame,
    out: &mut Shown,
) {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    let on = |t: &PlayerTrack, n: Frame| t.at(usize::try_from(n - game.first).ok()?).copied();
    for n in (frame - HIT_SHOWS).max(game.first + 1)..=frame.min(game.last) {
        // a hit on somebody, or on a shield: that is what stopped them
        let hurt = game.players.iter().any(|t| {
            on(t, n - 1)
                .zip(on(t, n))
                .is_some_and(|(b, s)| s.percent > b.percent + 0.01 || shield_hit(&b, &s).is_some())
        });
        if hurt {
            continue;
        }
        let mut spark = |at: Vec3, which: u64| {
            particles(
                lib,
                &Run::of(CLANK_SPARK, Put::At(at)),
                (n as u64) << 16 ^ which ^ 0x4943_0000_0000,
                frame - n,
                &mut out.particles,
            );
        };
        let stops = |b: &PlayerState, s: &PlayerState| b.hitlag <= 1.0 && s.hitlag > 0.0;
        let mut blocked = false;
        for (k, f) in fighters.iter().enumerate() {
            let Some(track) = game.players.get(f.track) else {
                continue;
            };
            let (Some(b), Some(s)) = (on(track, n - 1), on(track, n)) else {
                continue;
            };
            if !shown(&models, k, s.character) || s.hurtbox != Hurtbox::Invulnerable {
                continue;
            }
            let hurt = hurt_places(fighters, k, game, &b, &s, n);
            let stopped = game.players.iter().any(|t| {
                t.port != track.port && on(t, n - 1).zip(on(t, n)).is_some_and(|(b, s)| stops(&b, &s))
            });
            let at = if stopped {
                touching(fighters, places, game, Struck::Fighter(k), n, &hurt, None).map(|t| t.0)
            } else {
                let boxes: Vec<(Target, f32)> = hurt.iter().map(|h| (*h, 0.0)).collect();
                let met = item_effects::meeting(places, game, track.port, n, &boxes, false);
                met.into_iter().find(|m| m.2).map(|m| m.0)
            };
            if let Some(at) = at {
                spark(at, (k as u64) << 12 ^ 0x800);
                blocked = true;
            }
        }
        if blocked || game.items(n - 1).is_empty() && game.items(n).is_empty() {
            continue;
        }
        for (k, f) in fighters.iter().enumerate() {
            let Some(track) = game.players.get(f.track) else {
                continue;
            };
            let (Some(b), Some(s)) = (on(track, n - 1), on(track, n)) else {
                continue;
            };
            if !shown(&models, k, s.character) || b.hitlag > 1.0 {
                continue;
            }
            let Some(script) = f.assets.script(s.state) else {
                continue;
            };
            let active: Vec<Hitbox> = hits::active(script, s.state_age)
                .into_iter()
                .flatten()
                .filter(|h| h.clanks)
                .collect();
            if active.is_empty() {
                continue;
            }
            let Some(joints) = puppets::joints(f, track, game.first, n) else {
                continue;
            };
            let own: Vec<(Target, f32)> = active
                .iter()
                .filter_map(|h| {
                    let m = *joints.get(f.assets.script_bone(h.bone, h.common_bone))?;
                    let p = m.transform_point3(h.offset);
                    let target = (p, p, h.size * f.assets.scale, Mat4::IDENTITY);
                    Some((target, f32::from(h.damage)))
                })
                .collect();
            let met = item_effects::meeting(places, game, track.port, n, &own, true);
            for (i, (at, damage, gone)) in met.into_iter().enumerate() {
                let [fighter, item] = hits::clank(damage);
                let stopped = stops(&b, &s);
                if !stopped && !gone {
                    continue;
                }
                for j in 0..u64::from(fighter || stopped) + u64::from(item) {
                    spark(at, (k as u64) << 12 ^ (i as u64) << 4 ^ j);
                }
            }
        }
    }
}

/// Two clank sparks nearer than this are the same clank seen from both fighters (world units).
const CLANK_SAME: f32 = 15.0;

/// `GuardSetOff`: the shield pushed back by a hit.
pub(super) const GUARD_SET_OFF: u16 = 181;

/// `ShieldBreakFly`: the shield broken, the fighter thrown up.
const SHIELD_BREAK_FLY: u16 = 205;

/// Less shield than this taken by a hit on it: a powershield (it takes none; the shield still
/// wears down by its frame's decay).
const POWERSHIELD_TAKES: f32 = 0.5;

/// The effects the game starts for a hit on a shield (`ftColl_80076CBC`), a powershield and a
/// broken shield (`ftCo_ShieldBreakFly`): script effect ids, as [`dispatch::spawns`] reads them.
const SHIELD_SPARK: u32 = 0x41C;
const POWERSHIELD_SPARK: u32 = 27;
/// The broken shield's burst: effect 0x41B, a generator the game starts itself.
const SHIELD_BREAK_BURST: u32 = 0x31;

/// Whether `now` is a hit on fighter's shield (it was just pushed back) and if so whether it was
/// powershielded.
pub(super) fn shield_hit(before: &PlayerState, now: &PlayerState) -> Option<bool> {
    let entered =
        now.state == GUARD_SET_OFF && (before.state != now.state || now.state_age < before.state_age);
    entered.then_some(before.shield - now.shield < POWERSHIELD_TAKES)
}

/// The sparks of the hits on shields, and the bursts of broken shields, of the last
/// [`HIT_SHOWS`] frames. A hit's spark shows where the hitbox met the shield.
fn shields(
    lib: &EffectLibrary,
    places: &Places,
    fighters: &[Fighter],
    game: &GameFrames,
    frame: Frame,
    out: &mut Shown,
) {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    for (k, f) in fighters.iter().enumerate() {
        let Some(track) = game.players.get(f.track) else {
            continue;
        };
        let state = |n: Frame| {
            let s = track.at(usize::try_from(n - game.first).ok()?)?;
            shown(&models, k, s.character).then_some(*s)
        };
        shield_model(lib, f, track, game.first, &state, frame, out);
        for n in (frame - HIT_SHOWS + 1)..=frame {
            let (Some(before), Some(now)) = (state(n - 1), state(n)) else {
                continue;
            };
            let seed = (f.track as u64) << 48 ^ (n as u64) << 8 ^ 0x5348;
            // the shield's size at health `h` (its model is a ball of radius 1)
            let radius = |h: f32| match &lib.shield {
                Some(look) => {
                    look.scale(h, f.assets.shield_size, press(look, &state, n - 1)) * f.assets.scale
                }
                None => {
                    let s = Status {
                        shield: h,
                        ..Status::default()
                    };
                    s.shield_radius(f.assets.shield_size) * f.assets.scale
                }
            };
            let broken = now.state == SHIELD_BREAK_FLY && before.state != SHIELD_BREAK_FLY;
            if broken {
                // where the shield joint is in the new action (mostly at the feet), sized by the
                // scale it had (`ftCo_ShieldBreakFly`, effect 0x41B)
                let joint = f.assets.shield_joint.and_then(|j| {
                    let p = puppets::joints(f, track, game.first, n)?.get(j)?.w_axis;
                    p.is_finite().then_some(p.truncate())
                });
                let at = joint.unwrap_or(Vec3::new(now.x, now.y, 0.0));
                let size = radius(before.shield) / f.assets.scale.max(0.01);
                let space = Space::at(at).scaled(Vec3::splat(size));
                let run = Run::of(SHIELD_BREAK_BURST, Put::Space(space));
                particles(lib, &run, seed ^ 0x4252, frame - n, &mut out.particles);
            }
            // (the hit that breaks it has its spark as any; one let go of too long broke by itself)
            let by_hit = broken && now.hitlag > 0.0;
            let Some(power) = shield_hit(&before, &now).or(by_hit.then_some(false)) else {
                continue;
            };
            // the shield as the hit found it
            let Some(centre) = shield_centre(f, track, game.first, &before, n - 1) else {
                continue;
            };
            let radius = radius(before.shield);
            let ball = [(centre, centre, radius, Mat4::IDENTITY)];
            let pos = match touching(fighters, places, game, Struck::Fighter(k), n, &ball, None) {
                Some((p, ..)) => p,
                None => {
                    let others = fighters
                        .iter()
                        .enumerate()
                        .filter(|(j, o)| *j != k && o.track != f.track);
                    let attackers =
                        others.filter_map(|(_, o)| middle(o, game.players.get(o.track)?, game.first, n));
                    hit_point(centre, attackers, radius)
                }
            };
            if std::env::var_os("SVR_FX_DEBUG").is_some() && n == frame {
                eprintln!("shield hit: frame {n} fighter {k} at {pos} powershield {power}");
            }
            let id = if power { POWERSHIELD_SPARK } else { SHIELD_SPARK };
            for (i, sp) in dispatch::spawns(id).into_iter().enumerate() {
                if let Thing::Generator(g) = sp.thing {
                    let run = Run::of(g, Put::At(pos));
                    particles(lib, &run, seed ^ (i as u64) << 4, frame - n, &mut out.particles);
                }
            }
        }
    }
}

/// How far back a shield's model is looked for (it loops while the shield is held).
const SHIELD_LOOKBACK: i32 = 600;

/// How hard the shield is held on frame `n` (0 to 1; see [`shield::Look::pressure`]). A frame's
/// animation step, which sizes the shield, comes before its inputs are read; a shield raised on
/// it takes them. One pushed back by a hit stays as it was.
fn press(look: &shield::Look, state: &dyn Fn(Frame) -> Option<PlayerState>, n: Frame) -> f32 {
    let guards = |n: Frame| state(n).filter(|s| shield::GUARDS.contains(&s.state));
    let start = (n - SHIELD_LOOKBACK..=n)
        .rev()
        .take_while(|n| guards(*n).is_some());
    let start = start.last().unwrap_or(n);
    let seen = (start..=(n - 1).max(start)).rev();
    let steps = |m: &Frame| *m == start || guards(m + 1).is_some_and(|s| s.state != GUARD_SET_OFF);
    look.pressure(seen.filter(steps).filter_map(|m| Some(state(m)?.trigger)))
}

/// The game's model of fighter `f`'s shield on `frame` (see `svr_render3d::shield`), on its
/// shield joint, sized by its health and tinted with the player's colour.
fn shield_model(
    lib: &EffectLibrary,
    f: &Fighter,
    track: &PlayerTrack,
    first: Frame,
    state: &dyn Fn(Frame) -> Option<PlayerState>,
    frame: Frame,
    out: &mut Shown,
) {
    let Some(look) = &lib.shield else { return };
    let at = |n: Frame| {
        let s = state(n)?;
        let before = state(n - 1);
        Some(GuardFrame {
            state: s.state,
            entered: before.is_none_or(|b| b.state != s.state || s.state_age < b.state_age),
            powershield: before.and_then(|b| shield_hit(&b, &s)) == Some(true),
        })
    };
    let Some((m, start)) = shield::model(at, frame, SHIELD_LOOKBACK) else {
        return;
    };
    let (Some(s), Some(key)) = (state(frame), lib.key(0, m.index())) else {
        return;
    };
    let Some(model) = lib.models.get(&key) else { return };
    let Some(pos) = shield_centre(f, track, first, &s, frame) else {
        return;
    };
    let held = press(look, state, frame);
    let size = look.scale(s.shield, f.assets.shield_size, held) * f.assets.scale;
    let place = Mat4::from_translation(pos) * Mat4::from_scale(Vec3::splat(size));
    // the held shield's model loops for as long as it is held
    let mut age = (frame - start + MODEL_FIRST_FRAME) as f32;
    if m == shield::Model::Held && model.model.frames >= 1.0 {
        age %= model.model.frames;
    }
    let mut posed = model.pose(age, place);
    let color = shield::color_index(track.port, track.team, !track.cpu);
    if let Some((tev0, konst)) = look.tint(color) {
        shield::tint(
            &mut posed.meshes,
            &model.model.tree,
            m,
            tev0,
            konst,
            look.alpha(held),
        );
    }
    out.models.push((key, posed));
    // the sparkle a raised or pushed shield starts with
    if m != shield::Model::Held {
        let placed = |t: i32| {
            let n = start + t;
            let s = state(n)?;
            let size = look.scale(s.shield, f.assets.shield_size, press(look, state, n)) * f.assets.scale;
            let pos = shield_centre(f, track, first, &s, n)?;
            Some(Mat4::from_translation(pos) * Mat4::from_scale(Vec3::splat(size)))
        };
        let seed = (f.track as u64) << 48 ^ (start as u64) << 8 ^ 0x5342;
        let (age, ahead) = (frame - start, MODEL_FIRST_FRAME);
        model_particles(
            lib,
            model,
            &placed,
            Clock::running(age),
            ahead,
            None,
            None,
            seed,
            out,
        );
    }
}

/// Where fighter `f`'s shield sits on `frame` (state `s`): on its shield joint, or the middle of
/// its joints where the data file's joint doesn't land on the body.
fn shield_centre(
    f: &Fighter,
    track: &PlayerTrack,
    first: Frame,
    s: &PlayerState,
    frame: Frame,
) -> Option<Vec3> {
    let feet = Vec3::new(s.x, s.y, 0.0);
    let joint = f.assets.shield_joint.and_then(|j| {
        let joints = puppets::joints(f, track, first, frame)?;
        let p = joints.get(j)?.transform_point3(Vec3::ZERO);
        (p.is_finite() && p.distance(feet) > SHIELD_OFF_THE_FEET).then_some(p)
    });
    joint.or_else(|| middle(f, track, first, frame))
}

/// How far above the feet a shield joint must be to be taken as the shield's place (world units).
const SHIELD_OFF_THE_FEET: f32 = 1.0;

/// The common attribute saying which kind of hit spark a fighter's hits throw
/// (`ftCo_DatAttrs` +0xA0, `hit_spark_variant`).
const SPARK_KIND: u16 = 0xa0;

/// How far from the hit fighter's middle a hit that no fighter's hitbox explains shows (world
/// units).
const HIT_REACH: f32 = 7.0;

/// How far back launch smoke is looked for (longer than its particles live).
const SMOKE_FRAMES: i32 = 60;

/// The flying-hit actions (`DamageFlyHi` to `DamageFlyRoll`).
const DAMAGE_FLY: std::ops::RangeInclusive<u16> = 87..=91;

/// The smoke launched fighters leave (see `svr_render3d::effects::launch`).
fn smoke(lib: &EffectLibrary, fighters: &[Fighter], game: &GameFrames, frame: Frame, out: &mut Shown) {
    let Some(times) = &lib.smoke else { return };
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    for (k, f) in fighters.iter().enumerate() {
        let Some(track) = game.players.get(f.track) else {
            continue;
        };
        let state = |n: Frame| {
            let s = track.at(usize::try_from(n - game.first).ok()?)?;
            shown(&models, k, s.character).then_some(*s)
        };
        let at = |n: Frame| {
            let s = state(n)?;
            let flying = DAMAGE_FLY.contains(&s.state);
            let before = state(n - 1);
            Some(FlyFrame {
                flying,
                entered: flying && before.is_none_or(|p| p.state != s.state || s.state_age < p.state_age),
                hitlag: s.hitlag > 0.0,
                knockback: Vec2::from(s.knockback),
            })
        };
        for (n, turn) in launch::puffs(times, at, frame - SMOKE_FRAMES, frame) {
            let Some(s) = state(n) else { continue };
            let seed = (f.track as u64) << 48 ^ (n as u64) << 8 ^ 0x534d;
            let space = Space::at(Vec3::new(s.x, s.y, 0.0)).turned(Mat3::from_rotation_z(turn));
            let run = Run::of(launch::SMOKE, Put::Space(space));
            particles(lib, &run, seed, frame - n, &mut out.particles);
        }
    }
}

/// The longest a move's effect is followed back (longer than any move lasts).
const MOVE_LOOKBACK: i32 = 600;

/// The fighter's travel angle on frame `n` as Firefox's code keeps it: the angle of its path
/// from level, measured toward the way it faces (from the replay's positions; straight up when
/// it hasn't moved since `from`).
pub(super) fn travel_angle(track: &PlayerTrack, first: Frame, from: Frame, n: Frame) -> f32 {
    let at = |g: Frame| track.at(usize::try_from(g - first).ok()?).copied();
    for g in (from + 1..=n).rev() {
        let (Some(a), Some(b)) = (at(g - 1), at(g)) else {
            continue;
        };
        let d = Vec2::new(b.x - a.x, b.y - a.y);
        if d.length() > 0.05 {
            return atan2(d.y, d.x * sign(b.facing));
        }
    }
    FRAC_PI_2
}

/// A fighter turned round by a wall goes at least this fast before and after (world units a
/// frame).
const REBOUND_SPEED: f32 = 0.3;

/// Whether starting `m` needs its fighter's script's flags.
fn needs_flags(m: &MoveEffect) -> bool {
    matches!(
        m.start,
        Start::Toggle { .. } | Start::Raised { .. } | Start::First { .. }
    )
}

/// Where fighter `f` touched the ledge, wall or ceiling `at` on frame `n` and the surface's turn.
/// The replay has no contact points: on a ledge and as it techs, the game puts the fighter where
/// its animation holds on to it (`TransN` away: `ftCo_CliffCatch_Phys`, `ftCo_PassiveWall`);
/// elsewhere the contact is at its body's edge.
fn touched(
    f: &Fighter,
    at: At,
    state: &dyn Fn(Frame) -> Option<PlayerState>,
    n: Frame,
    start: Start,
) -> Option<(Vec3, f32)> {
    let s = state(n)?;
    let b = state(n - 1).unwrap_or(s);
    let pos = Vec3::new(s.x, s.y, 0.0);
    let place =
        Mat4::from_translation(Vec3::new(b.x, b.y, 0.0)) * Mat4::from_rotation_y(b.facing * FRAC_PI_2);
    let (joints, _, _) = f.assets.pose_joints(b.state, b.state_age, b.airborne, place);
    let points = joints
        .iter()
        .map(|m| m.transform_point3(Vec3::ZERO) - Vec3::new(b.x, b.y, 0.0));
    let (lo, hi) = points
        .filter(|p| p.is_finite())
        .fold((Vec3::ZERO, Vec3::ZERO), |(lo, hi), p| (lo.min(p), hi.max(p)));
    let middle = (lo.y + hi.y) / 2.0;
    let held = f.assets.trans_offset(s.state, s.state_age);
    // techs and wall jumps leave the fighter held to the wall by its animation, facing away
    let holds = matches!(start, Start::Enter(on) if on.iter().any(|s| (202..=204).contains(s)));
    Some(match at {
        At::Ledge => {
            let t = held?;
            (pos - Vec3::new(t.z * sign(s.facing), t.y, 0.0), 0.0)
        }
        At::Ceiling if holds => (Vec3::new(b.x, s.y - held?.y, 0.0), std::f32::consts::PI),
        At::Ceiling => (pos + Vec3::Y * hi.y, std::f32::consts::PI),
        _ => {
            if holds {
                let x = s.x - held?.z * sign(s.facing);
                return Some((Vec3::new(x, b.y + middle, 0.0), sign(-s.facing) * FRAC_PI_2));
            }
            // the way it was going (a launched one by its knockback)
            let went = match start {
                Start::Rebound(_) => b.x - state(n - 2).unwrap_or(b).x,
                _ => b.knockback[0],
            };
            let way = sign(went);
            let edge = if way > 0.0 { hi.x } else { lo.x };
            (Vec3::new(s.x + edge, s.y + middle, 0.0), way * FRAC_PI_2)
        }
    })
}

/// The effects the fighters' special moves' code starts (see
/// `svr_render3d::effects::moves`), shown on `frame`.
fn moves(lib: &EffectLibrary, fighters: &[Fighter], game: &GameFrames, frame: Frame, out: &mut Shown) {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    for (k, f) in fighters.iter().enumerate() {
        let Some(track) = game.players.get(f.track) else {
            continue;
        };
        let list: Vec<&MoveEffect> = moves::moves_of(&f.assets.code).collect();
        if list.is_empty() {
            continue;
        }
        let state = |n: Frame| {
            let s = track.at(usize::try_from(n - game.first).ok()?)?;
            (s.present && shown(&models, k, s.character)).then_some(*s)
        };
        // the frames the script raised each flag on, and those the last action's did as it was left
        let (flags, parted) = if list.iter().any(|m| needs_flags(m)) {
            let at = |n: Frame| state_at(fighters, &models, track, game.first, k, n);
            let script = |st| f.assets.script(st);
            let (code, from) = (&f.assets.code, frame - MOVE_LOOKBACK);
            let raised = |events: Vec<(i32, Event)>| -> Vec<(i32, u8)> {
                let raised = events.into_iter().filter_map(|(n, e)| match e {
                    Event::Flag { bit } => Some((n, bit)),
                    Event::Var { idx, value } if value != 0 => Some((n, moves::VAR + idx)),
                    _ => None,
                });
                raised.collect()
            };
            (
                raised(script_events(code, at, script, from, frame)),
                raised(parting_events(code, at, script, from, frame)),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        let joints = Joints::new(f, track, game.first);
        // how far it went on frame `n`, sideways
        let went = |n: Frame| Some(state(n)?.x - state(n - 1)?.x);
        let mut shown_now = Vec::new();
        for (mi, m) in list.into_iter().enumerate() {
            let bit = match m.start {
                Start::Toggle { bit, .. } | Start::Raised { bit, .. } | Start::First { bit, .. } => Some(bit),
                _ => None,
            };
            let driven = |n: Frame| {
                let i = usize::try_from(n - game.first).ok();
                let blow = i.and_then(|i| f.cues.struck(i).filter(|(at, _)| *at == i));
                matches!(m.start, Start::DrivenIn(_)) && blow.is_some_and(|(_, b)| b.driven_in)
            };
            let now = |n: Frame| {
                let s = state(n)?;
                let rebound = matches!(m.start, Start::Rebound(_));
                let before = state(n - 1).map(|b| (b.state, b.state_age));
                let code = &f.assets.code;
                let carried = match begins(code, before, (s.state, s.state_age)) {
                    Begins::Carried if carried_keeps_effects(code, s.state) => Carried::Keeping,
                    Begins::Carried => Carried::Ending,
                    _ => Carried::No,
                };
                Some(moves::Now {
                    state: s.state,
                    flag: bit.is_some_and(|b| flags.contains(&(n, b))) || driven(n),
                    parted: bit.is_some_and(|b| parted.contains(&(n, b))),
                    airborne: s.airborne,
                    turned: rebound
                        && went(n - 1).zip(went(n)).is_some_and(|(a, b)| {
                            a * b < 0.0 && a.abs() > REBOUND_SPEED && b.abs() > REBOUND_SPEED
                        }),
                    carried,
                })
            };
            let every = match m.start {
                Start::Every { attribute, .. } => f.assets.special_attribute_int(attribute).unwrap_or(0),
                _ => 1,
            };
            if every < 1 {
                continue;
            }
            let back = if m.keep.is_some() { MOVE_LOOKBACK } else { LOOKBACK };
            for (f0, end) in moves::spans(m, now, frame, back, every) {
                shown_now.push((mi, m, f0, end));
            }
        }
        let at = |n: Frame| state_at(fighters, &models, track, game.first, k, n);
        let gone = if shown_now.is_empty() {
            Vec::new()
        } else {
            wiped(f, at, frame, LOOKBACK)
        };
        for (mi, m, f0, end) in shown_now {
            // (with everything else, unless its code tells)
            let wiped = gone.iter().copied().find(|&g| g > f0 && m.keep.is_none());
            let last = end.or(wiped);
            let Some(s0) = state(f0) else { continue };
            // its frames by age: a special move's stands still while the fighter is in hitlag, after the frame of
            // the hit itself (`efLib_Update`: `EF_STATE_ENTERING_PAUSE`)
            let mut by_age = vec![f0];
            let free = |n: Frame| state(n).is_some_and(|s| s.hitlag <= 0.0);
            for n in f0 + 1..=frame {
                if !m.stops() || free(n) || free(n - 1) && state(n).is_some() {
                    by_age.push(n);
                }
            }
            let age = by_age.len() as i32 - 1;
            let frame_of = |t: i32| by_age[usize::try_from(t).unwrap_or(0).min(by_age.len() - 1)];
            let reached: Vec<i32> = by_age.iter().map(|n| n - f0).collect();
            let clock = Clock {
                reached: &reached,
                now: frame - f0,
            };
            // the age it was ended at by the move's code, if it was
            let ended = last.map(|e| by_age.iter().filter(|&&n| n < e).count() as i32);
            if std::env::var_os("SVR_FX_DEBUG").is_some() {
                eprintln!(
                    "move: frame {frame} fighter {k} id {:#x} from {f0} end {end:?} age {age}",
                    m.id
                );
            }
            if ended.is_some_and(|e| e <= 0) {
                continue;
            }
            let param = match m.param {
                Param::Zero => 0.0,
                Param::SpecialAttribute(o) => f.assets.special_attribute(o).unwrap_or(0.0).to_radians(),
            };
            // (Yoshi's dust goes by the way he moves)
            let facing0 = match m.start {
                Start::Every { .. } if f.assets.code == "Ys" => sign(went(f0).unwrap_or(s0.facing)),
                _ => sign(s0.facing),
            };
            let facing_on = |n: Frame| state(n).map_or(facing0, |s| sign(s.facing));
            let seed = (f.track as u64) << 48 ^ (f0 as u64) << 16 ^ u64::from(m.id) << 4 ^ mi as u64;
            let feet = Vec3::new(s0.x, s0.y, 0.0);
            let joint_of = |at: At| match at {
                At::Raw(j) => Some(f.assets.script_bone(j, false)),
                At::Part(j) => Some(f.assets.script_bone(j, true)),
                At::Grip => f.assets.shield_joint,
                _ => None,
            };
            // where it is when not on a joint, and the turn of the surface there
            let spot = |at: At| match at {
                At::Over(up) => (feet + Vec3::Y * up * f.assets.scale, 0.0),
                At::OverAttributes(a, b) => {
                    let up = |o| f.assets.special_attribute(o).unwrap_or(0.0);
                    (feet + Vec3::Y * (up(a) + up(b)), 0.0)
                }
                At::Position => (feet, slope(f, &s0)),
                At::Bounced => {
                    let before = state(f0 - 1).map_or(s0.velocity, |b| b.velocity);
                    let [x, y] = moves::bounced_off(before, s0.velocity);
                    (feet, atan2(-x, y))
                }
                At::Ledge | At::Wall | At::Ceiling => {
                    touched(f, at, &state, f0, m.start).unwrap_or((feet, 0.0))
                }
                _ => (feet, 0.0),
            };
            if m.id == moves::SHELL {
                if let Some(&at) = m.at.first()
                    && let Some(p) = joint_of(at).and_then(|j| joints.point(f0, j))
                {
                    // (as big as the fighter's own attributes say)
                    let size = f.assets.attribute(0xBC).unwrap_or(1.0);
                    item_effects::shell(lib, p, size, age, seed, out);
                }
                continue;
            }
            // (falling on water splashes in the dust's place)
            let splash = (m.id == moves::FALL_DUST)
                .then(|| touches(f, game, f0, Some(&s0), Touch::Fall))
                .flatten();
            for (i, p) in moves::pieces(splash.unwrap_or(m.id)).into_iter().enumerate() {
                let Some(&at) = m.at.get(p.arg) else { continue };
                let joint = joint_of(at);
                let (origin, surface) = spot(at);
                let aside = match m.start {
                    Start::Steps { around, .. } => {
                        let mut dice = Rng::new(seed);
                        let mut one = || f32::from(around) * (2.0 * dice.unit() - 1.0);
                        Vec3::new(one(), one(), 0.0)
                    }
                    _ => Vec3::ZERO,
                };
                // (a zip's sparks: made before he moves on that frame)
                let aside = match state(f0 - 1).filter(|_| m.id == moves::ZIP_SPARK) {
                    Some(b) => aside + Vec3::new(b.x - s0.x, b.y - s0.y, 0.0),
                    None => aside,
                };
                // where it is `t` frames after it started
                let place = |t: i32| -> Option<Vec3> {
                    match (p.hold, joint) {
                        (_, None) => Some(origin),
                        (Hold::Fixed, Some(j)) => joints.point(f0, j).map(|p| p + aside),
                        (_, Some(j)) => joints.point(frame_of(t), j),
                    }
                };
                let turn = |t: i32| -> Mat3 {
                    let n = frame_of(t);
                    let own = match p.turn {
                        Turn::None => Mat3::IDENTITY,
                        Turn::Facing => {
                            Mat3::from_rotation_z(surface) * Mat3::from_rotation_y(facing0 * FRAC_PI_2)
                        }
                        Turn::FacingFollow => Mat3::from_rotation_y(facing_on(n) * FRAC_PI_2),
                        Turn::Travel => {
                            let way = facing_on(n);
                            let tilt = FRAC_PI_2 - travel_angle(track, game.first, f0, n);
                            Mat3::from_rotation_z(-way * tilt) * Mat3::from_rotation_y(way * FRAC_PI_2)
                        }
                        Turn::Surface => Mat3::from_rotation_z(surface),
                        Turn::Tilted => {
                            let way = facing_on(n);
                            Mat3::from_rotation_z(-way * param) * Mat3::from_rotation_y(way * FRAC_PI_2)
                        }
                    };
                    match (p.hold, joint) {
                        (Hold::FollowTurning, Some(j)) => joints.joint(n, j).map_or(own, turn_of) * own,
                        _ => own,
                    }
                };
                let mut size = if p.fighter_scale { f.assets.scale } else { 1.0 };
                if moves::ICE.contains(&m.id)
                    && let (Some(own), Some(all)) = (f.assets.attribute(moves::ICE_SIZE), lib.ice)
                {
                    size *= own / all;
                }
                let seed = seed ^ (i as u64) << 8;
                match p.thing {
                    Thing::Model { file, index } => {
                        let Some(key) = lib.key(file, index) else { continue };
                        let placed = |t: i32| {
                            Some(
                                Mat4::from_translation(place(t)?)
                                    * Mat4::from_mat3(turn(t))
                                    * Mat4::from_scale(Vec3::splat(size)),
                            )
                        };
                        show_model(lib, key, &placed, clock, p.ahead, Length::Game(ended), seed, out);
                    }
                    Thing::Generator(gid) => {
                        let Some(pos) = place(0) else { continue };
                        // on the joint as it is; turned or sized, in a space of its own
                        let plain = p.turn == Turn::None && !p.fighter_scale && !p.apart;
                        let on = |t: i32| joints.joint(f0 + t, joint?);
                        let space = Space::at(pos).turned(turn(0)).scaled(Vec3::splat(size));
                        let put = match on(0).filter(|_| p.hold != Hold::Fixed) {
                            Some(joint) if plain => Put::Joint(joint),
                            Some(joint) => Put::JointSpace {
                                joint,
                                space,
                                scale: false,
                            },
                            None if plain => Put::At(pos),
                            None => Put::Space(space),
                        };
                        let attached = p.hold != Hold::Fixed && joint.is_some();
                        let run = Run {
                            joint: Some(&on),
                            stop: end.or(wiped.filter(|_| attached)).map(|e| e - f0),
                            ..Run::of(gid, put)
                        };
                        particles(lib, &run, seed, clock.now, &mut out.particles);
                    }
                }
            }
        }
    }
}

/// How far back a sword trail's on and off are looked for (longer than any swing).
const TRAIL_LOOKBACK: i32 = 60;

/// The sword trails on `frame`: for each sword fighter, the sword's path over the last few
/// frames on which its script had the trail on (the trail ends with the action, or when the
/// script turns it off; see [`trail::kept`]).
fn trails(fighters: &[Fighter], game: &GameFrames, frame: Frame, out: &mut Shown) {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    for (k, f) in fighters.iter().enumerate() {
        let (Some(desc), Some(track)) = (f.assets.trail, game.players.get(f.track)) else {
            continue;
        };
        let at = |n: Frame| state_at(fighters, &models, track, game.first, k, n);
        let from = frame - 2 * TRAIL_LOOKBACK;
        let events = script_events(&f.assets.code, at, |st| f.assets.script(st), from, frame);
        let ons: Vec<i32> = events
            .iter()
            .filter(|(_, e)| matches!(e, Event::SwordTrail { on: true, .. }))
            .map(|(n, _)| *n)
            .collect();
        let offs: Vec<i32> = events
            .iter()
            .filter(|(_, e)| matches!(e, Event::SwordTrail { on: false, .. }))
            .map(|(n, _)| *n)
            .collect();
        // on at `g`: turned on in the action it is in on `g`, and not off since
        let on = |g: Frame| {
            ons.iter().filter(|&&n| n <= g).max().is_some_and(|&n| {
                state_left(
                    &f.assets.code,
                    at,
                    |_, st, begins| begins == Begins::Carried && keeps_trail(&f.assets.code, st),
                    n,
                    g,
                )
                .is_none()
                    && !offs.iter().any(|&o| o > n && o <= g)
            })
        };
        if !on(frame) {
            continue;
        }
        let lag = |n: Frame| {
            let s = usize::try_from(n - game.first).ok().and_then(|i| track.at(i));
            s.is_some_and(|s| s.hitlag > 0.0)
        };
        let keys: Vec<(Key, f32)> = trail::kept(frame, on, |n| lag(n) && lag(n - 1), TRAIL_LOOKBACK)
            .into_iter()
            .filter_map(|g| {
                let joints = puppets::joints(f, track, game.first, g)?;
                Key::of_joint(joints.get(desc.bone)?)
            })
            .collect();
        let scale = keys.last().map_or(1.0, |k| k.1);
        let keys: Vec<Key> = keys.into_iter().map(|k| k.0).collect();
        out.trails
            .extend(trail::sprites(&trail::ribbon(&keys, &desc, scale)));
    }
}

/// The effects shown on `frame`.
pub fn pose(
    lib: &EffectLibrary,
    items: &ItemLibrary,
    fighters: &[Fighter],
    game: &GameFrames,
    frame: Frame,
    colors: &[Colors],
) -> Shown {
    let places = &Places::new(items, fighters, game);
    let mut shown = Shown::default();
    script_effects(lib, fighters, game, frame, colors, &mut shown);
    hits(lib, places, fighters, game, frame, &mut shown);
    taps(lib, fighters, game, frame, &mut shown);
    item_hits(lib, places, fighters, game, frame, &mut shown);
    clanks(lib, places, fighters, game, frame, &mut shown);
    harmless(lib, places, fighters, game, frame, &mut shown);
    shields(lib, places, fighters, game, frame, &mut shown);
    smoke(lib, fighters, game, frame, &mut shown);
    moves(lib, fighters, game, frame, &mut shown);
    item_effects::show(lib, places, game, frame, &mut shown);
    trails(fighters, game, frame, &mut shown);
    deaths(lib, game, frame, &mut shown);
    shown
}

/// How long the blast's particles may go on after its model (frames).
const BLAST_PARTICLES: i32 = 90;

/// The blast-zone explosions shown on `frame` (effect 0x42B, `ftCo_800D3680` and the other
/// `Dead` entries): the model and the particles its animation starts, sized and tinted with the
/// player's colours.
fn deaths(lib: &EffectLibrary, game: &GameFrames, frame: Frame, out: &mut Shown) {
    let Some(blast) = lib.models.get(&DEATH_BLAST_MODEL) else {
        return;
    };
    let star_lasts = lib.star.map_or(0, |s| s.gone() + BLAST_PARTICLES);
    let within = blast.model.frames.ceil() as i32 + BLAST_PARTICLES;
    for track in &game.players {
        let at = |f: Frame| {
            let i = usize::try_from(f - game.first).ok()?;
            let s = track.at(i)?;
            Some(FighterFrame {
                present: true,
                state: s.state,
                x: s.x,
                y: s.y,
            })
        };
        let Some(death) = last_death(at, frame, within.max(star_lasts)) else {
            continue;
        };
        if let (DeathKind::Star, Some(star)) = (death.kind, lib.star) {
            // it twinkles where it was last, once it is gone
            let gone = death.frame + star.gone();
            if frame >= gone
                && let Some(s) = at(gone)
            {
                let run = Run::of(STAR_KO_TWINKLE, Put::At(Vec3::new(s.x, s.y, star.depth)));
                let seed = (track.port as u64) << 48 ^ (gone as u64) << 8 ^ 0x5354;
                particles(lib, &run, seed, frame - gone, &mut out.particles);
            }
            continue;
        }
        if frame - death.frame > within {
            continue;
        }
        let Some(place) = death.kind.blast_place(death.x, death.y) else {
            continue;
        };
        let size = lib.shield.as_ref().map_or(1.0, |l| l.ko_size);
        let place = place * Mat4::from_scale(Vec3::splat(size));
        let age = frame - death.frame;
        let seed = (track.port as u64) << 48 ^ (death.frame as u64) << 8 ^ 0x4b4f;
        let before = out.models.len();
        show_model(
            lib,
            DEATH_BLAST_MODEL,
            &|_| Some(place),
            Clock::running(age),
            0,
            Length::Animation(None),
            seed,
            out,
        );
        let color = shield::color_index(track.port, track.team, !track.cpu);
        if let (Some(look), Some((_, posed))) = (&lib.shield, out.models.get_mut(before))
            && let Some((konst, tev0)) = look.ko_tint(color)
        {
            shield::set_tev(&mut posed.meshes, &blast.model.tree, 1, 0, konst, tev0, None);
        }
    }
}

/// The posed effects for the next paint (`None`: unchanged since the last one).
pub type Pending = Arc<Mutex<Option<Vec<(usize, PosedEffect)>>>>;

/// GL renderers for effects, made on the GL thread as more instances of a model are on screen.
#[derive(Default)]
pub struct EffectGpu {
    /// Renderers per model; the n-th instance of a model on screen uses the n-th.
    pool: HashMap<usize, Vec<StageRenderer>>,
    /// The instances drawn in the last update, `(model, pool index)`.
    drawn: Vec<(usize, usize)>,
    failed: bool,
}

impl EffectGpu {
    /// Hand over every renderer (to delete them; see `cleanup`).
    pub fn take_renderers(&mut self) -> Vec<StageRenderer> {
        self.drawn.clear();
        self.pool.drain().flat_map(|(_, v)| v).collect()
    }

    /// Take the newly posed effects, if any, into the renderers.
    pub fn update(
        &mut self,
        gl: &eframe::glow::Context,
        lib: &EffectLibrary,
        new: Option<Vec<(usize, PosedEffect)>>,
    ) {
        if let Some(effects) = new {
            self.drawn.clear();
            let mut used: HashMap<usize, usize> = HashMap::new();
            for (model, posed) in effects {
                let n = used.entry(model).or_default();
                let pool = self.pool.entry(model).or_default();
                if *n < pool.len() {
                    pool[*n].update_vertices(gl, &posed.meshes);
                } else if !self.failed {
                    match StageRenderer::new(gl, &posed.meshes, &lib.textures.images) {
                        Ok(r) => pool.push(r),
                        Err(e) => {
                            eprintln!("3D view: can't draw effects: {e}");
                            self.failed = true;
                            continue;
                        }
                    }
                } else {
                    continue;
                }
                let r = &mut pool[*n];
                let mats: Vec<_> = posed.meshes.iter().map(|m| m.material).collect();
                r.update_materials(&mats);
                r.set_visible(&posed.visible);
                self.drawn.push((model, *n));
                *n += 1;
            }
        }
    }

    /// Draw a pass of the current ones.
    pub fn paint(&self, gl: &eframe::glow::Context, f: &GlFrame, pass: Pass, style: &Style) {
        for (model, i) in &self.drawn {
            if let Some(r) = self.pool.get(model).and_then(|p| p.get(*i)) {
                r.paint(gl, f, pass, style);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_held_effects_particles_run_on() {
        // started, one frame on, then held for three frames, then on again
        let reached = [0, 1, 5];
        let c = Clock {
            reached: &reached,
            now: 5,
        };
        assert_eq!([0, 1, 2, 4, 5].map(|t| c.age(t)), [0, 1, 1, 1, 2]);
        assert_eq!([0, 1, 2, 3].map(|a| c.frames(a)), [0, 1, 5, 6]);
        let running = Clock::running(9);
        assert_eq!((running.age(7), running.frames(7)), (7, 7));
    }

    #[test]
    fn a_traded_attack_still_lands() {
        let s = |state, state_age, hitlag| PlayerState {
            state,
            state_age,
            hitlag,
            ..PlayerState::default()
        };
        let smash = s(60, 18.0, 0.0);
        // hit on the very frame, its attack got that far
        assert_eq!(attacking(Some(&smash), &s(79, 1.0, 5.0)), (60, 19.0, true));
        assert_eq!(attacking(Some(&s(60, 18.0, 3.0)), &s(79, 1.0, 5.0)).1, 18.0);
        // not when it went on to something else itself, or was being hit already
        assert_eq!(attacking(Some(&smash), &s(14, 0.0, 0.0)), (14, 0.0, false));
        assert_eq!(
            attacking(Some(&s(79, 4.0, 0.0)), &s(79, 5.0, 0.0)),
            (79, 5.0, false)
        );
    }

    #[test]
    fn a_missing_disc_means_no_effects_not_a_panic() {
        let lib = load(
            &PathBuf::from("/nonexistent/melee.iso"),
            &["Fx"],
            &[],
            &ItemLibrary::default(),
        );
        assert!(lib.models.is_empty());
    }

    #[test]
    fn a_blast_shows_from_the_death_frame_when_available() {
        let Some(iso) = svr_render3d::iso::env_iso() else {
            return;
        };
        let lib = load(&iso, &[], &[], &ItemLibrary::default());
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/ko-fd-puff-falcon-v3.20.slp");
        let game = super::super::super::twod::load(&path)
            .expect("fixture reads")
            .game;
        let blasts = |frame| {
            let mut out = Shown::default();
            deaths(&lib, &game, frame, &mut out);
            out.models.iter().filter(|(k, _)| *k == DEATH_BLAST_MODEL).count()
        };
        // P1 enters DeadRight on 2055
        assert_eq!(blasts(2054), 0);
        assert_eq!(blasts(2055), 1);
        assert_eq!(blasts(2100), 1);
        assert_eq!(blasts(2200), 0);
    }
}
