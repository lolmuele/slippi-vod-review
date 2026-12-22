//! The 3D view's fighters: each character in its replay costume, Zelda and Sheik both loaded so
//! a transform just switches models, and the recorded state drawn on top (shield bubble, hit
//! flash, invulnerability and intangibility blinking, hitlag shake, respawn platform; see
//! `svr_render3d::status` for what each one is made from).

use super::super::twod::frames::{GameFrames, Hurtbox, PlayerState, PlayerTrack};
use super::colors::{self, Colors, Shine};
use super::hang;
use super::puppets;
use super::shade::Caster;
use super::wear;
use eframe::glow;
use glam::{Mat4, Vec3};
use std::sync::Arc;
use svr_core::Frame;
use svr_render3d::colanim;
use svr_render3d::copies::{BREATHED_IN, KIRBY, LET_OUT, Mouth};
use svr_render3d::effects::PosedEffect;
use svr_render3d::effects::events::{ScreenKo, StarKo};
use svr_render3d::effects::moves;
use svr_render3d::fighter::{FighterAssets, NANA, character_code};
use svr_render3d::ground::Ground;
use svr_render3d::iso::GameFiles;
use svr_render3d::model::{Pass, WorldMesh};
use svr_render3d::props::{self, Kind, Props};
use svr_render3d::shapes::{placed, sphere};
use svr_render3d::status::{ENTRY_END, ENTRY_START, REBIRTH_STATES, Status, port_rgb};
use svr_render3d::wardrobe::Worn;
use svr_render3d_gl::{Frame as GlFrame, StageRenderer, Style};

/// External character ids of Zelda and Sheik (each can become the other mid-game).
const SAMUS: u8 = 16;
const ZELDA: u8 = 18;
const SHEIK: u8 = 19;

/// One model to load: for the track at `track` in [`GameFrames::players`], character
/// `character` (external id) in costume `costume`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Casting {
    pub track: usize,
    pub character: u8,
    pub follower: bool,
    pub costume: u8,
}

pub type Cast = Vec<Casting>;

/// What to load for `game`: every character's starting model, and for Zelda or Sheik the other
/// one too.
pub fn cast(game: &GameFrames) -> Cast {
    let mut out = Vec::new();
    for (track, t) in game.players.iter().enumerate() {
        let Some(s) = t.first_state() else { continue };
        let c = |character| Casting {
            track,
            character,
            follower: t.follower,
            costume: t.costume,
        };
        out.push(c(s.character));
        match s.character {
            ZELDA => out.push(c(SHEIK)),
            SHEIK => out.push(c(ZELDA)),
            _ => {}
        }
    }
    out
}

/// A loaded character model.
pub struct Fighter {
    pub track: usize,
    pub character: u8,
    pub assets: FighterAssets,
    /// What it wears from which frame index on (see [`super::wear`]).
    pub worn: Vec<(usize, Worn)>,
    /// What its scripts told its code, for what it holds (see [`super::wear::Cues`]).
    pub cues: super::wear::Cues,
    /// Its hair, cape or tail as last shown.
    pub hangs: hang::Last,
    /// The stage's ground.
    pub ground: Arc<Ground>,
    /// The chain it holds, as last worked out.
    pub chain: super::chains::Last,
    /// What it can stand on or be in (one set for all of them).
    pub props: Arc<Props>,
}

/// Load every model of `cast`, who stand on `ground` (on the loader thread).
pub fn load(files: &mut GameFiles, cast: &Cast, ground: &Arc<Ground>) -> Result<Vec<Fighter>, String> {
    let mut out = Vec::new();
    // the executable's motion tables, read once for every fighter
    let motion = svr_render3d::motion::MotionTables::load(files).ok();
    let codes: Vec<&str> = cast.iter().filter_map(|c| character_code(c.character)).collect();
    let (props, missing) = Props::load(files, &codes);
    for e in missing {
        eprintln!("3D view: {e}");
    }
    let props = Arc::new(props);
    for c in cast {
        let Some(code) = character_code(c.character) else {
            continue;
        };
        let code = if c.follower { NANA } else { code };
        let mut assets = FighterAssets::load_costume_with(files, code, c.costume, motion.as_ref())
            .map_err(|e| e.to_string())?;
        if code == KIRBY {
            // (his own kind gives him nothing; what doesn't load he goes without)
            let others = cast.iter().filter_map(|o| character_code(o.character));
            for e in assets.add_copies(files, others.filter(|o| *o != KIRBY)) {
                eprintln!("3D view: {e}");
            }
        }
        out.push(Fighter {
            track: c.track,
            character: c.character,
            assets,
            worn: Vec::new(),
            cues: Default::default(),
            hangs: hang::Last::default(),
            chain: Default::default(),
            ground: ground.clone(),
            props: props.clone(),
        });
    }
    Ok(out)
}

/// One fighter's look on one frame.
#[derive(Default)]
pub struct Look {
    /// The posed meshes; `None` when not drawn (not in the game, or the other of Zelda/Sheik).
    pub body: Option<Vec<WorldMesh>>,
    /// Whether each of them is shown.
    pub visible: Vec<bool>,
    pub tint: [f32; 4],
    /// The colour animation's light, if any.
    pub shine: Option<Shine>,
    pub shield: Option<WorldMesh>,
    pub prop: Option<(Kind, PosedEffect)>,
    /// Its shadow's camera (`None`: casts none, as Nana).
    pub caster: Option<Caster>,
}

/// The recorded state the extras are drawn from; `t` and `i` are its track and frame index.
fn status(s: &PlayerState, frame: Frame) -> Status {
    Status {
        frame,
        state: s.state,
        shield: s.shield,
        flags: s.flags,
        hurtbox: match s.hurtbox {
            Hurtbox::Vulnerable => 0,
            Hurtbox::Invulnerable => 1,
            Hurtbox::Intangible => 2,
        },
        hitlag: s.hitlag,
    }
}

/// Whether model `k` of `models` (`(track, character)` each) is the one to draw for its track
/// when the track's character is `character`: the one loaded for that character, else the
/// track's first model.
pub(super) fn shown(models: &[(usize, u8)], k: usize, character: u8) -> bool {
    let Some(&(track, _)) = models.get(k) else {
        return false;
    };
    let mut same = models.iter().enumerate().filter(|(_, m)| m.0 == track);
    match same.clone().find(|(_, m)| m.1 == character) {
        Some((j, _)) => j == k,
        None => same.next().is_some_and(|(j, _)| j == k),
    }
}

/// The middle of the meshes' bounding box (where the shield goes).
fn centre(meshes: &[WorldMesh]) -> Option<Vec3> {
    let mut points = meshes
        .iter()
        .flat_map(|m| m.pos.as_chunks::<3>().0.iter().map(|p| Vec3::from_array(*p)))
        .filter(|p| p.is_finite());
    let first = points.next()?;
    let (lo, hi) = points.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p)));
    Some((lo + hi) / 2.0)
}

/// Common action states of a fighter holding someone: `Catch` (212) .. `ThrowLw` (222).
const HOLDING: std::ops::RangeInclusive<u16> = 212..=222;

/// The size of fighter `k` on frame index `i` while a Kirby breathes it in or it comes back out
/// ([`Mouth`]), if so.
fn mouthed(fighters: &[Fighter], game: &GameFrames, k: usize, i: usize) -> Option<f32> {
    let track = game.players.get(fighters.get(k)?.track)?;
    let s = track.at(i)?;
    if !matches!(s.state, BREATHED_IN | LET_OUT) {
        return None;
    }
    let kirbys = fighters
        .iter()
        .filter(|f| f.assets.code == KIRBY && f.track != fighters[k].track);
    if s.state == LET_OUT {
        let mouth = kirbys
            .into_iter()
            .find_map(|f| Mouth::read(|o| f.assets.special_attribute(o)))?;
        let same = |j: &usize| track.at(*j).is_some_and(|b| b.state == LET_OUT);
        let since = (0..i).rev().take_while(same).count();
        return Some(mouth.grown(since as f32));
    }
    // (as it was before it moved on this frame; it starts at the end of its first)
    let before = track.at(i.checked_sub(1)?).filter(|b| b.state == s.state)?;
    let them = [before.x, before.y];
    let sizes = kirbys.filter_map(|f| {
        let by = game.players.get(f.track)?.at(i - 1)?;
        let mouth = Mouth::read(|o| f.assets.special_attribute(o))?;
        Some(mouth.sucked([by.x, by.y], by.facing, them))
    });
    sizes.min_by(f32::total_cmp)
}

/// The model beside a fighter, or around it, on a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Beside {
    kind: Kind,
    state: u16,
    /// How many frames it has been there (at its start or its end: in this state).
    since: f32,
}

impl Beside {
    /// By what track `t` does on frame index `i` (Nana comes on Popo's platform).
    fn of(t: &PlayerTrack, i: usize) -> Option<Beside> {
        let now = t.at(i)?;
        let state = now.state;
        let kind = match state {
            12 | 13 if !t.follower => Kind::Platform,
            ENTRY_START | ENTRY_END => Kind::Stand,
            277 | 332 => Kind::Egg,
            290 | 291 => Kind::Star,
            _ if now.character == SAMUS => props::beam(state)?,
            _ => return None,
        };
        let same = |s: u16| match kind {
            Kind::Platform => REBIRTH_STATES.contains(&s),
            _ => s == state,
        };
        let on = |j: &usize| t.at(*j).is_some_and(|p| same(p.state));
        let since = (0..i).rev().take_while(on).count() as f32;
        Some(Beside { kind, state, since })
    }

    /// What it does to the size of the fighter's root.
    fn squash(&self, props: &Props, scale: &mut [f32; 3]) {
        match self.kind {
            Kind::Stand => {
                if let Some(e) = props.entrance {
                    scale[1] *= e.height(self.state, self.since, scale[1]);
                }
            }
            Kind::Egg => {
                let size = props.growing.map_or(1.0, |g| g.size(self.since));
                *scale = scale.map(|v| v * size);
            }
            _ => {}
        }
    }

    /// Where model `p` is beside fighter `f`, whose joints are `joints` (`None`: nowhere).
    fn place(&self, f: &Fighter, p: &props::Prop, s: &PlayerState, joints: &[Mat4]) -> Option<Mat4> {
        let size = p.size(&f.assets);
        let feet = Mat4::from_translation(Vec3::new(s.x, s.y, 0.0));
        let on = |part: u8, size: f32| {
            let joint = joints.get(f.assets.script_bone(part, true))?;
            Some(props::on_joint(*joint, size))
        };
        match self.kind {
            Kind::Platform => Some(feet * Mat4::from_scale(Vec3::splat(size))),
            Kind::Stand => {
                let tall = f.props.entrance?.stand(self.state, self.since)?;
                let turn = Mat4::from_rotation_y(s.facing * std::f32::consts::FRAC_PI_2);
                Some(feet * turn * Mat4::from_scale(Vec3::new(size, size * tall, size)))
            }
            Kind::Egg => on(
                moves::TRANS_N,
                size * f.props.growing.map_or(1.0, |g| g.size(self.since)),
            ),
            Kind::Star => on(moves::Y_ROT_N, size),
            Kind::Beam(_) => on(moves::THROW_N, size),
        }
    }
}

/// Whether fighter `k`, on Yoshi's tongue (or that of a Kirby with his ability) on frame index
/// `i`, is in his mouth by then: his script tells his code to hide it (value 1).
fn gulped(fighters: &[Fighter], game: &GameFrames, k: usize, i: usize) -> bool {
    let Some(track) = fighters.get(k).and_then(|f| game.players.get(f.track)) else {
        return false;
    };
    let caught = |j: usize| track.at(j).is_some_and(|s| matches!(s.state, 276 | 331));
    if !caught(i) {
        return false;
    }
    let from = (0..i).rev().take_while(|j| caught(*j)).last().unwrap_or(i);
    fighters
        .iter()
        .filter(|f| f.track != fighters[k].track && matches!(f.assets.code.as_str(), "Ys" | KIRBY))
        .any(|f| f.cues.var(1, from..=i).is_some_and(|(_, v)| v != 0))
}

/// Who throws fighter `k` (in state `state` at `(x, y)`) on frame index `i`: of the other tracks'
/// shown fighters that have an animation for a victim in that state, one holding someone
/// (grab or throw states) first, then the nearest. The replay doesn't name the thrower; this is
/// our own choice and only matters with more than two fighters.
pub(super) fn thrower<'a>(
    fighters: &'a [Fighter],
    models: &[(usize, u8)],
    game: &GameFrames,
    i: usize,
    k: usize,
) -> Option<&'a Fighter> {
    let me = game.players.get(fighters.get(k)?.track)?.at(i)?;
    fighters
        .iter()
        .enumerate()
        .filter(|(j, f)| {
            f.track != fighters[k].track && f.assets.throws.has_victim(me.state) && {
                game.players
                    .get(f.track)
                    .and_then(|t| t.at(i))
                    .is_some_and(|s| s.present && shown(models, *j, s.character))
            }
        })
        .filter_map(|(_, f)| {
            let s = game.players.get(f.track)?.at(i)?;
            let far = (s.x - me.x).hypot(s.y - me.y);
            Some((!HOLDING.contains(&s.state), far, f))
        })
        .min_by(|a, b| {
            (a.0, a.1)
                .partial_cmp(&(b.0, b.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(_, _, f)| f)
}

/// `DeadUpStar`, `DeadUpStarIce`.
const STAR_KO: [u16; 2] = [4, 5];
/// ... and in a screen KO.
const SCREEN_KO: std::ops::RangeInclusive<u16> = 6..=10;

/// How the KO'd leave.
pub struct Away {
    pub star: Option<StarKo>,
    pub screen: Option<ScreenKo>,
    /// The game camera's space (it shakes with it), in the world.
    pub before_camera: Mat4,
}

/// Pose every fighter for frame index `i` (frame `frame`) of `game`.
/// `colors`: the fighters' colour animations (as `fighters`, see [`super::colors`]); `table`
/// their table, for the team shades; `winds` what blows.
#[allow(clippy::too_many_arguments)]
pub fn pose(
    fighters: &[Fighter],
    game: &GameFrames,
    i: usize,
    frame: Frame,
    colors: &[Colors],
    table: Option<&colanim::Table>,
    away: &Away,
    winds: &hang::Winds,
) -> Vec<Look> {
    let bubble = sphere(12, 20);
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    (0..fighters.len())
        .map(|k| {
            let f = &fighters[k];
            let track = game.players.get(f.track);
            let Some(s) = track.and_then(|t| t.at(i)) else {
                return Look::default();
            };
            if !shown(&models, k, s.character) {
                return Look::default();
            }
            let a = &f.assets;
            let worn = wear::on(f, i).cloned().unwrap_or_else(|| a.wardrobe.plain());
            let beside = track.and_then(|t| Beside::of(t, i));
            let hidden = worn.hidden || gulped(fighters, game, k, i);
            if hidden && beside.is_none() {
                return Look::default();
            }
            let by = |j: usize| thrower(fighters, &models, game, j, k).map(|t| &t.assets);
            // (an action without an animation: hidden, or the pose the fighter had, `still`)
            let Some(mut puppet) = track.and_then(|t| puppets::puppet(f, t, game.first, i, &by)) else {
                return Look::default();
            };
            if let (Some(size), Some(top)) = (mouthed(fighters, game, k, i), puppet.joints.first_mut()) {
                top.scale = top.scale.map(|v| v * size);
            }
            if let (Some(b), Some(top)) = (beside, puppet.joints.first_mut()) {
                b.squash(&f.props, &mut top.scale);
            }
            let sway = track.and_then(|t| hang::dress(f, t, game.first, i, &by, winds, &mut puppet));
            let st = status(s, frame);
            // a star KO flies into the background
            let since = |of: &dyn Fn(u16) -> bool| {
                let before = (0..i).rev().map(|j| track.and_then(|t| t.at(j)));
                before.take_while(|p| p.is_some_and(|p| of(p.state))).count() as i32
            };
            let depth = match away.star.filter(|_| STAR_KO.contains(&s.state)) {
                Some(star) => match star.depth_on(since(&|s| STAR_KO.contains(&s))) {
                    Some(z) => z,
                    None => return Look::default(),
                },
                None => 0.0,
            };
            // a screen KO comes at the camera, its back to it
            let before_screen = away.screen.filter(|_| SCREEN_KO.contains(&s.state));
            let screen_at = match before_screen {
                Some(screen) => match screen.place_on(since(&|s| SCREEN_KO.contains(&s))) {
                    Some(p) => Some(away.before_camera.transform_point3(p)),
                    None => return Look::default(),
                },
                None => None,
            };
            let yaw = match screen_at {
                Some(_) if a.thickness.is_none() => std::f32::consts::PI,
                _ => track.map_or(0.0, |t| puppets::turned(f, t, i)),
            };
            // (Mr. Game & Watch stays as he was)
            let turned = match screen_at {
                Some(_) if a.thickness.is_none() => Mat4::from_rotation_y(yaw),
                _ => track.map_or(Mat4::IDENTITY, |t| puppets::attitude(f, t, i)),
            };
            let [dx, dy] = colors.get(k).map_or([0.0; 2], |c| c.shake);
            let at = screen_at.unwrap_or(Vec3::new(s.x + dx, s.y + dy, depth));
            let place = Mat4::from_translation(at) * turned;
            let joints = a.placed(&puppet, place);
            let posed = a.posed(
                joints.clone(),
                puppet.animation,
                puppet.matched,
                &worn,
                sway.as_ref(),
            );
            let [r, g, b] = port_rgb(track.map_or(0, |t| t.port));
            let shield = (st.shielding() && !hidden).then(|| {
                let at = centre(posed.meshes.get(..posed.body).unwrap_or(&posed.meshes))
                    .unwrap_or(Vec3::new(s.x, s.y + a.shield_size / 2.0, 0.0));
                let radius = st.shield_radius(a.shield_size) * a.scale;
                let to = Mat4::from_translation(at) * Mat4::from_scale(Vec3::splat(radius));
                placed(&bubble, to, [r, g, b, 0.4])
            });
            let prop = beside.and_then(|b| {
                // (Nana is on Popo's stand)
                let own = b.kind != Kind::Stand || track.is_some_and(|t| !t.follower);
                let p = f.props.get(b.kind).filter(|_| own)?;
                Some((b.kind, p.pose(b.place(f, p, s, &joints)?, b.since, s.state_age)))
            });
            let casts = !hidden && screen_at.is_none() && track.is_some_and(|t| !t.follower);
            let caster = casts.then(|| Caster {
                at: a
                    .camera_point(&posed.joints)
                    .unwrap_or(Vec3::new(s.x, s.y + 8.0, depth)),
                reach: a.shadow_reach,
                height: s.y,
            });
            let shade = track.map_or(0, |t| t.shade);
            let color = colors.get(k).map(|c| c.look).unwrap_or_default();
            Look {
                body: (!hidden).then_some(posed.meshes),
                visible: posed.visible,
                // the colour animation over the team shade
                tint: colors::tint(table, shade, &color),
                shine: colors::light(&color, yaw),
                shield,
                prop,
                caster,
            }
        })
        .collect()
}

/// The fighters' GL objects and what they show now.
pub struct FighterGpu {
    bodies: Vec<StageRenderer>,
    shields: Vec<StageRenderer>,
    /// Per fighter: each of its [`Props`].
    props: Vec<Vec<(Kind, StageRenderer)>>,
    /// Per fighter: what it shows.
    now: Vec<Now>,
}

impl FighterGpu {
    /// Upload every fighter's model (in its first pose; later frames only move vertices).
    pub fn new(gl: &glow::Context, fighters: &[Fighter]) -> Result<FighterGpu, String> {
        let mut g = FighterGpu {
            bodies: Vec::new(),
            shields: Vec::new(),
            props: Vec::new(),
            now: vec![Now::default(); fighters.len()],
        };
        let bubble = sphere(12, 20);
        for f in fighters {
            let m = f.assets.every_mesh();
            g.bodies
                .push(StageRenderer::new(gl, &m, &f.assets.textures.images)?);
            g.shields.push(StageRenderer::new(gl, [&bubble], &[])?);
            let mut props = Vec::new();
            for p in &f.props.all {
                props.push((p.kind, StageRenderer::new(gl, &p.meshes(), &p.textures.images)?));
            }
            g.props.push(props);
        }
        Ok(g)
    }

    /// Hand over every renderer (to delete them; see `cleanup`).
    pub fn into_renderers(self) -> impl Iterator<Item = StageRenderer> {
        let props = self.props.into_iter().flatten().map(|(_, r)| r);
        self.bodies.into_iter().chain(self.shields).chain(props)
    }

    /// Take the new looks, if any.
    pub fn update(&mut self, gl: &glow::Context, looks: Option<Vec<Look>>) {
        for (k, look) in looks.into_iter().flatten().enumerate() {
            let Some(now) = self.now.get_mut(k) else { break };
            *now = Now {
                body: look.body.is_some(),
                tint: look.tint,
                shine: look.shine,
                shield: look.shield.is_some(),
                prop: look.prop.as_ref().map(|(k, _)| *k),
                caster: look.caster,
            };
            let update = |r: Option<&mut StageRenderer>, m: Option<WorldMesh>| {
                if let (Some(r), Some(m)) = (r, m) {
                    r.update_vertices(gl, std::slice::from_ref(&m));
                }
            };
            if let (Some(r), Some(m)) = (self.bodies.get_mut(k), &look.body) {
                r.update_vertices(gl, m);
                r.update_materials(&m.iter().map(|m| m.material).collect::<Vec<_>>());
                r.set_visible(&look.visible);
            }
            update(self.shields.get_mut(k), look.shield);
            if let Some((kind, p)) = &look.prop
                && let Some((_, r)) = self
                    .props
                    .get_mut(k)
                    .and_then(|l| l.iter_mut().find(|(k, _)| k == kind))
            {
                r.update_vertices(gl, &p.meshes);
                r.update_materials(&p.meshes.iter().map(|m| m.material).collect::<Vec<_>>());
                r.set_visible(&p.visible);
            }
        }
    }

    /// The fighters shown that cast shadows (each one's place and its shadow's camera).
    pub fn casters(&self) -> impl Iterator<Item = (usize, Caster)> + '_ {
        let shown = self.now.iter().enumerate().filter(|(_, n)| n.body);
        shown.filter_map(|(k, n)| Some((k, n.caster?)))
    }

    /// What shows beside fighter `k`.
    fn prop(&self, k: usize) -> Option<&StageRenderer> {
        let kind = self.now.get(k)?.prop?;
        let (_, r) = self.props.get(k)?.iter().find(|(k, _)| *k == kind)?;
        Some(r)
    }

    /// Draw a pass of fighter `k` and what is beside it in `style`'s one colour.
    pub fn paint_shape(&self, gl: &glow::Context, f: &GlFrame, pass: Pass, style: &Style, k: usize) {
        if let Some(r) = self.bodies.get(k) {
            r.paint(gl, f, pass, style);
        }
        if let Some(r) = self.prop(k) {
            r.paint(gl, f, pass, style);
        }
    }

    /// Draw a pass of the fighters, what is beside them and (see-through) our shields, lit as
    /// `scene` says.
    pub fn paint(&self, gl: &glow::Context, f: &GlFrame, pass: Pass, scene: &Style) {
        for k in 0..self.now.len() {
            self.paint_one(gl, f, pass, scene, k);
        }
    }

    /// [`FighterGpu::paint`] for fighter `k` alone.
    pub fn paint_one(&self, gl: &glow::Context, f: &GlFrame, pass: Pass, scene: &Style, k: usize) {
        let Some(now) = self.now.get(k) else { return };
        if let Some(r) = self.prop(k) {
            r.paint(gl, f, pass, scene);
        }
        if let (true, Some(r)) = (now.body, self.bodies.get(k)) {
            let lighting = now.shine.and_then(|s| s.lighting(scene.lighting));
            let style = Style {
                lighting: lighting.as_ref().unwrap_or(scene.lighting),
                tint: now.tint,
                glow: now.shine.and_then(|s| s.glow()),
                ..*scene
            };
            r.paint(gl, f, pass, &style);
        }
        if let (true, Some(r)) = (now.shield, self.shields.get(k)) {
            r.paint(gl, f, pass, scene);
        }
    }
}

/// What one fighter shows now: drawn, its tint and light, shield up, what is beside it.
#[derive(Clone, Copy, Default)]
struct Now {
    body: bool,
    tint: [f32; 4],
    shine: Option<Shine>,
    shield: bool,
    prop: Option<Kind>,
    caster: Option<Caster>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> GameFrames {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name);
        super::super::super::twod::load(&p).unwrap().game
    }

    #[test]
    fn cast_takes_costumes_and_both_of_zelda_and_sheik() {
        let g = fixture("lras-fod-fox-puff-v3.19.0.slp");
        let c = cast(&g);
        assert_eq!(c.len(), 2);
        // Fox in his third costume (lavender), Jigglypuff in her second
        assert!(c.iter().any(|c| c.character == 2 && c.costume == 2), "{c:?}");
        assert!(c.iter().any(|c| c.character == 15 && c.costume == 1), "{c:?}");
    }

    #[test]
    fn the_model_matching_the_character_is_shown() {
        let fighters = [(0, ZELDA), (0, SHEIK), (1, 2)];
        assert!(shown(&fighters, 0, ZELDA) && !shown(&fighters, 1, ZELDA));
        assert!(!shown(&fighters, 0, SHEIK) && shown(&fighters, 1, SHEIK));
        // an unexpected character: the track's first model
        assert!(shown(&fighters, 0, 7) && !shown(&fighters, 1, 7));
        assert!(shown(&fighters, 2, 2) && shown(&fighters, 2, 9));
        assert!(!shown(&fighters, 5, 2));
    }
}
