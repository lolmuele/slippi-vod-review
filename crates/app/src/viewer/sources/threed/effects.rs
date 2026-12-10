//! The game's effects in the 3D view (see `svr_render3d::effects`): the effect models are read
//! with the rest of the scene, each frame's effects are worked out from the replay's frames, and
//! drawn from a pool of renderers per effect model.
//!
//! So far: the blast-zone explosion of a death, and the graphic effects the fighters' action
//! scripts start (`svr_render3d::script`, `svr_render3d::effects::ids`): effect models and
//! particles placed at the script's joint on the frame the command ran.

use super::super::twod::frames::{GameFrames, PlayerTrack};
use super::fighters::{Fighter, shown};
use glam::{Mat3, Mat4, Vec2, Vec3, Vec4};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use svr_core::Frame;
use svr_render3d::effects::events::{
    DEATH_BLAST_MODEL, FighterFrame, HIT_PARTICLES, StateFrame, damage_frames, hit_point, last_death,
    script_events, state_left,
};
use svr_render3d::effects::ids::{Part, parts};
use svr_render3d::effects::states::{Show, action_effects, files_for};
use svr_render3d::effects::{EffectFile, PosedEffect, PreparedEffect};
use svr_render3d::iso::GameFiles;
use svr_render3d::model::Textures;
use svr_render3d::particles::Sprite;
use svr_render3d::particles::sim::Particle;
use svr_render3d::particles::{ParticleBank, Rng, System};
use svr_render3d::script::Event;
use svr_render3d::trail::{self, Key, TRAIL_FRAMES};
use svr_render3d_gl::{Frame as GlFrame, StageRenderer};

/// How far back script effects are looked for: longer than any of them lasts.
const LOOKBACK: i32 = 150;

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
}

/// A model's key in the library: its file's index and its index in the file.
pub fn model_key(file: usize, model: usize) -> usize {
    file * 1000 + model
}

/// Read the effect files from the disc at `iso` (runs on the loader thread): `EfCoData.dat` and
/// those the fighters `codes` need. What can't be read is logged and left out.
pub fn load(iso: &Path, codes: &[&str]) -> EffectLibrary {
    let mut lib = EffectLibrary::default();
    let mut files = match GameFiles::open_iso(iso) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("3D view: no effects: {e}");
            return lib;
        }
    };
    let names = std::iter::once("EfCoData.dat").chain(files_for(codes.iter().copied()));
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
            match ParticleBank::parse(&file.archive, group, file.textures) {
                Ok(b) => {
                    lib.image_base.push(lib.images.len());
                    lib.images.extend(b.images.iter().cloned());
                    lib.banks.push(b);
                }
                Err(e) => eprintln!("3D view: no particles from {name}: {e}"),
            }
        }
    }
    lib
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
fn state_at(
    fighters: &[Fighter],
    models: &[(usize, u8)],
    track: &PlayerTrack,
    first: Frame,
    k: usize,
    f: Frame,
) -> Option<StateFrame> {
    let s = track.at(usize::try_from(f - first).ok()?)?;
    (s.present && shown(models, k, s.character))
        .then_some(StateFrame {
            state: s.state,
            age: s.state_age,
        })
        .filter(|_| fighters.get(k).is_some())
}

/// Every effect the fighters' scripts started in the last [`LOOKBACK`] frames that is still
/// showing on `frame`.
fn script_effects(
    lib: &EffectLibrary,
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
        let at = |n: Frame| state_at(fighters, &models, track, game.first, k, n);
        let events = script_events(at, |st| f.assets.script(st), frame - LOOKBACK, frame);
        for (n, (f0, e)) in events.into_iter().enumerate() {
            let (id, bone, offset, range, ends_with_action) = match e {
                Event::Gfx {
                    id,
                    bone,
                    offset,
                    range,
                    ends_with_action,
                    ..
                } => (u32::from(id), bone, offset, range, ends_with_action),
                Event::SoundGfx { id } => (id, 0, Vec3::ZERO, Vec3::ZERO, false),
                _ => continue,
            };
            let shows = parts(id);
            // dev aid for matching effect ids (with `SVR_FX_PARTS`): which ran, and where
            if std::env::var_os("SVR_FX_DEBUG").is_some() {
                eprintln!(
                    "fx: frame {frame} fighter {k} id {id} bone {bone} started {f0} parts {}",
                    shows.len()
                );
            }
            if shows.is_empty() {
                continue;
            }
            let Some(s) = track.at(usize::try_from(f0 - game.first).unwrap_or(usize::MAX)) else {
                continue;
            };
            if ends_with_action && state_left(at, f0, frame).is_some() {
                continue;
            }
            let place = Mat4::from_translation(Vec3::new(s.x, s.y, 0.0))
                * Mat4::from_rotation_y(s.facing * std::f32::consts::FRAC_PI_2);
            let (joints, _, _) = f.assets.pose_joints(s.state, s.state_age, s.airborne, place);
            let Some(m) = joints.get(f.assets.script_bone(bone)) else {
                continue;
            };
            let seed = (f.track as u64) << 48 ^ (f0 as u64) << 16 ^ n as u64 ^ u64::from(id) << 32;
            let mut rng = Rng::new(seed);
            let jitter = Vec3::new(
                (rng.unit() * 2.0 - 1.0) * range.x,
                (rng.unit() * 2.0 - 1.0) * range.y,
                (rng.unit() * 2.0 - 1.0) * range.z,
            );
            let pos = m.transform_point3(offset + jitter);
            let age = frame - f0;
            let facing = if s.facing < 0.0 { -1.0 } else { 1.0 };
            for part in shows {
                match part {
                    Part::Model(i) => {
                        let Some(model) = lib.models.get(&i) else { continue };
                        if model.ended(age as f32) {
                            continue;
                        }
                        let place =
                            Mat4::from_translation(pos) * Mat4::from_scale(Vec3::new(facing, 1.0, 1.0));
                        out.models.push((i, model.pose(age as f32, place)));
                    }
                    Part::Particle(pid) => {
                        let orient = Mat3::from_diagonal(Vec3::new(facing, 1.0, 1.0));
                        particles(lib, pid, pos, orient, 1.0, seed, age, &mut out.particles);
                    }
                }
            }
        }
    }
}

/// Generator `id` started at `pos` `age` frames ago, its live particles (scaled by `scale`
/// about `pos`) added to `out`.
#[allow(clippy::too_many_arguments)]
fn particles(
    lib: &EffectLibrary,
    id: u32,
    pos: Vec3,
    orient: Mat3,
    scale: f32,
    seed: u64,
    age: i32,
    out: &mut Vec<Vec<Particle>>,
) {
    let Some(k) = lib.banks.iter().position(|b| b.holds(id)) else {
        return;
    };
    let bank = &lib.banks[k];
    if out.len() < lib.banks.len() {
        out.resize_with(lib.banks.len(), Vec::new);
    }
    let mut sys = System::new(bank, seed ^ u64::from(id));
    if sys.spawn(id, pos, orient).is_none() {
        return;
    }
    for _ in 0..=age {
        sys.step();
        if sys.is_empty() {
            return;
        }
    }
    for mut p in sys.particles {
        p.position = pos + (p.position - pos) * scale;
        p.velocity *= scale;
        p.size *= scale;
        out[k].push(p);
    }
}

/// A fighter's middle on a frame (the mean of its joints), `None` when it isn't drawn.
fn middle(f: &Fighter, track: &PlayerTrack, first: Frame, frame: Frame) -> Option<Vec3> {
    let s = track.at(usize::try_from(frame - first).ok()?)?;
    let place = Mat4::from_translation(Vec3::new(s.x, s.y, 0.0))
        * Mat4::from_rotation_y(s.facing * std::f32::consts::FRAC_PI_2);
    let (joints, _, _) = f.assets.pose_joints(s.state, s.state_age, s.airborne, place);
    let points: Vec<Vec3> = joints
        .iter()
        .map(|m| m.transform_point3(Vec3::ZERO))
        .filter(|p| p.is_finite())
        .collect();
    (!points.is_empty()).then(|| points.iter().sum::<Vec3>() / points.len() as f32)
}

/// How long a hit's spark shows (frames; its particles live shorter).
const HIT_SHOWS: i32 = 40;

/// The sparks of the hits in the last [`HIT_SHOWS`] frames (see [`HIT_PARTICLES`]).
fn hits(lib: &EffectLibrary, fighters: &[Fighter], game: &GameFrames, frame: Frame, out: &mut Shown) {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    for (k, f) in fighters.iter().enumerate() {
        let Some(track) = game.players.get(f.track) else {
            continue;
        };
        let percent = |n: Frame| {
            let s = track.at(usize::try_from(n - game.first).ok()?)?;
            shown(&models, k, s.character).then_some(s.percent)
        };
        for hit in damage_frames(percent, frame - HIT_SHOWS, frame) {
            let Some(victim) = middle(f, track, game.first, hit) else {
                continue;
            };
            let others = fighters
                .iter()
                .enumerate()
                .filter(|(j, o)| *j != k && o.track != f.track);
            let attackers =
                others.filter_map(|(_, o)| middle(o, game.players.get(o.track)?, game.first, hit));
            let pos = hit_point(victim, attackers, HIT_REACH);
            let seed = (f.track as u64) << 48 ^ (hit as u64) << 8 ^ 0x4849;
            let age = frame - hit;
            for (id, lasts) in HIT_PARTICLES {
                if lasts.is_none_or(|l| age < l) {
                    let orient = Mat3::IDENTITY;
                    particles(lib, id, pos, orient, HIT_SCALE, seed, age, &mut out.particles);
                }
            }
        }
    }
}

/// The hit sparks' size against the generators' own (by eye, against Dolphin; the game sizes
/// them by the hitbox, which the replay doesn't have).
const HIT_SCALE: f32 = 0.8;

/// How far from the hit fighter's middle its spark can be (world units).
const HIT_REACH: f32 = 7.0;

/// How many frames back a particle stream's starts are run (longer than its particles live).
const STREAM_FRAMES: i32 = 30;

/// The longest an action effect that runs through several actions is followed back.
const ACTION_LOOKBACK: i32 = 600;

/// The effects of the fighters' actions on `frame` (see `svr_render3d::effects::states`).
fn actions(lib: &EffectLibrary, fighters: &[Fighter], game: &GameFrames, frame: Frame, out: &mut Shown) {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    for (k, f) in fighters.iter().enumerate() {
        let Some(track) = game.players.get(f.track) else {
            continue;
        };
        let state = |n: Frame| {
            let s = track.at(usize::try_from(n - game.first).ok()?)?;
            shown(&models, k, s.character).then_some(*s)
        };
        let animation = |st: u16| {
            f.assets
                .actions
                .animation(&f.assets.anims, st)
                .map(|(a, _)| a.name.as_str())
        };
        let Some(s) = state(frame) else { continue };
        let Some(anim) = animation(s.state) else {
            continue;
        };
        for e in action_effects(&f.assets.code, anim) {
            let Some(fi) = lib.files.iter().position(|n| *n == e.file) else {
                continue;
            };
            if let Show::Stream { id, every } = e.show {
                // a stream: a start every `every` frames of the action, over the particles' reach
                for g in (frame - STREAM_FRAMES..=frame).rev() {
                    let Some(p) = state(g) else { break };
                    if !animation(p.state).is_some_and(|a| e.animations.contains(&a)) {
                        break;
                    }
                    if (p.state_age as i32).rem_euclid(i32::from(every.max(1))) != 0 {
                        continue;
                    }
                    let Some(at) = middle(f, track, game.first, g) else {
                        continue;
                    };
                    let seed = (f.track as u64) << 48 ^ (g as u64) << 8 ^ u64::from(id);
                    particles(
                        lib,
                        id,
                        at,
                        Mat3::IDENTITY,
                        1.0,
                        seed,
                        frame - g,
                        &mut out.particles,
                    );
                }
                continue;
            }
            let (model, age) = match e.show {
                Show::Stream { .. } => continue,
                Show::Model(m) => (m, s.state_age),
                Show::ModelThrough(m) | Show::ModelTrailing(m) => {
                    // back to the first frame of the run of this effect's actions
                    let mut start = frame;
                    while start > frame - ACTION_LOOKBACK
                        && state(start - 1)
                            .and_then(|p| animation(p.state))
                            .is_some_and(|a| e.animations.contains(&a))
                    {
                        start -= 1;
                    }
                    (m, (frame - start) as f32)
                }
            };
            let key = model_key(fi, model);
            let (Some(m), Some(pos)) = (lib.models.get(&key), middle(f, track, game.first, frame)) else {
                continue;
            };
            let facing = if s.facing < 0.0 { -1.0 } else { 1.0 };
            let turn = match e.show {
                Show::ModelTrailing(_) => {
                    let back = state(frame - 1).map_or(Vec2::ZERO, |p| Vec2::new(p.x - s.x, p.y - s.y));
                    let back = back.try_normalize().unwrap_or(Vec2::NEG_Y);
                    // the model's up along `back`, its x across it in the stage's plane
                    Mat4::from_cols(
                        Vec4::new(back.y, -back.x, 0.0, 0.0),
                        Vec4::new(back.x, back.y, 0.0, 0.0),
                        Vec4::Z,
                        Vec4::W,
                    )
                }
                _ => Mat4::from_scale(Vec3::new(facing, 1.0, 1.0)),
            };
            let place = Mat4::from_translation(pos) * turn;
            // (one shown through its actions lasts as long as they do)
            // (one shown through its actions lasts as long as they do; its animation loops by
            // itself: the reflector's pulses every 6 frames though the file says 0.1)
            if matches!(e.show, Show::ModelThrough(_) | Show::ModelTrailing(_)) || !m.ended(age) {
                out.models.push((key, m.pose(age, place)));
            }
        }
    }
}

/// How far back a sword trail's on and off are looked for (longer than any swing).
const TRAIL_LOOKBACK: i32 = 60;

/// The sword trails on `frame`: for each sword fighter, the sword's path over the last
/// [`TRAIL_FRAMES`] frames on which its script had the trail on (the trail ends with the
/// action, or when the script turns it off).
fn trails(fighters: &[Fighter], game: &GameFrames, frame: Frame, out: &mut Shown) {
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    for (k, f) in fighters.iter().enumerate() {
        let (Some(desc), Some(track)) = (f.assets.trail, game.players.get(f.track)) else {
            continue;
        };
        let at = |n: Frame| state_at(fighters, &models, track, game.first, k, n);
        let first = frame - TRAIL_FRAMES as i32 + 1;
        let events = script_events(at, |st| f.assets.script(st), first - TRAIL_LOOKBACK, frame);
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
            ons.iter()
                .filter(|&&n| n <= g)
                .max()
                .is_some_and(|&n| state_left(at, n, g).is_none() && !offs.iter().any(|&o| o > n && o <= g))
        };
        let mut keys = Vec::new();
        let mut scale = 1.0;
        for g in first..=frame {
            if !on(g) {
                keys.clear();
                continue;
            }
            let Some(s) = track.at(usize::try_from(g - game.first).unwrap_or(usize::MAX)) else {
                keys.clear();
                continue;
            };
            let place = Mat4::from_translation(Vec3::new(s.x, s.y, 0.0))
                * Mat4::from_rotation_y(s.facing * std::f32::consts::FRAC_PI_2);
            let (joints, _, _) = f.assets.pose_joints(s.state, s.state_age, s.airborne, place);
            if let Some((key, sc)) = joints.get(desc.bone).and_then(Key::of_joint) {
                keys.push(key);
                scale = sc;
            }
        }
        out.trails
            .extend(trail::sprites(&trail::ribbon(&keys, &desc, scale)));
    }
}

/// The effects shown on `frame`.
pub fn pose(lib: &EffectLibrary, fighters: &[Fighter], game: &GameFrames, frame: Frame) -> Shown {
    let mut shown = Shown::default();
    script_effects(lib, fighters, game, frame, &mut shown);
    hits(lib, fighters, game, frame, &mut shown);
    actions(lib, fighters, game, frame, &mut shown);
    trails(fighters, game, frame, &mut shown);
    shown.models.extend(deaths(lib, game, frame));
    shown
}

/// The blast-zone explosions shown on `frame`.
fn deaths(lib: &EffectLibrary, game: &GameFrames, frame: Frame) -> Vec<(usize, PosedEffect)> {
    let mut out = Vec::new();
    if let Some(blast) = lib.models.get(&DEATH_BLAST_MODEL) {
        let within = blast.model.frames.ceil() as i32;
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
            let Some(death) = last_death(at, frame, within) else {
                continue;
            };
            let age = (frame - death.frame) as f32;
            if blast.ended(age) {
                continue;
            }
            if let Some(place) = death.kind.blast_place(death.x, death.y) {
                out.push((DEATH_BLAST_MODEL, blast.pose(age, place)));
            }
        }
    }
    out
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

    /// Take the newly posed effects (if any) into the renderers, then draw the current ones.
    pub fn paint(
        &mut self,
        gl: &eframe::glow::Context,
        lib: &EffectLibrary,
        new: Option<Vec<(usize, PosedEffect)>>,
        f: &GlFrame,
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
        for (model, i) in &self.drawn {
            if let Some(r) = self.pool.get(model).and_then(|p| p.get(*i)) {
                r.paint(gl, f);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn a_missing_disc_means_no_effects_not_a_panic() {
        let lib = load(&PathBuf::from("/nonexistent/melee.iso"), &["Fx"]);
        assert!(lib.models.is_empty());
    }

    #[test]
    fn a_blast_shows_from_the_death_frame_when_available() {
        let Some(iso) = svr_render3d::iso::env_iso() else {
            return;
        };
        let lib = load(&iso, &[]);
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/ko-fd-puff-falcon-v3.20.slp");
        let game = super::super::super::twod::load(&path)
            .expect("fixture reads")
            .game;
        // P1 enters DeadRight on 2055
        assert!(deaths(&lib, &game, 2054).is_empty());
        assert_eq!(deaths(&lib, &game, 2055).len(), 1);
        assert_eq!(deaths(&lib, &game, 2100).len(), 1);
        assert!(deaths(&lib, &game, 2200).is_empty());
    }
}
