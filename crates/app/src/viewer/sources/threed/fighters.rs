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
use svr_render3d::fighter::{FighterAssets, NANA, character_code};
use svr_render3d::ground::Ground;
use svr_render3d::iso::GameFiles;
use svr_render3d::model::{Pass, WorldMesh};
use svr_render3d::respawn::Platform;
use svr_render3d::shapes::{placed, sphere};
use svr_render3d::status::{self, REBIRTH_STATES, Status, port_rgb};
use svr_render3d::wardrobe::Worn;
use svr_render3d_gl::{Frame as GlFrame, StageRenderer, Style};

/// External character ids of Zelda and Sheik (each can become the other mid-game).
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
    /// The platform it comes back on (one for all of them).
    pub platform: Option<Arc<Platform>>,
}

/// Load every model of `cast`, who stand on `ground` (on the loader thread).
pub fn load(files: &mut GameFiles, cast: &Cast, ground: &Arc<Ground>) -> Result<Vec<Fighter>, String> {
    let mut out = Vec::new();
    // the executable's motion tables, read once for every fighter
    let motion = svr_render3d::motion::MotionTables::load(files).ok();
    let platform = match Platform::load(files) {
        Ok(p) => Some(Arc::new(p)),
        Err(e) => {
            eprintln!("3D view: no respawn platform: {e}");
            None
        }
    };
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
            platform: platform.clone(),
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
    pub platform: Option<PosedEffect>,
    /// Its shadow's camera (`None`: casts none, as Nana).
    pub caster: Option<Caster>,
}

/// The recorded state the extras are drawn from; `t` and `i` are its track and frame index.
fn status(s: &PlayerState, frame: Frame, t: &PlayerTrack, i: usize) -> Status {
    let in_state = status::look_back(|n| {
        let j = i.checked_sub(usize::try_from(n).ok()?)?;
        t.at(j).map(|p| p.state)
    });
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
        in_state,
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

/// Who throws fighter `k` (in state `state` at `(x, y)`) on frame index `i`: of the other tracks'
/// shown fighters that have an animation for a victim in that state, one holding someone
/// (grab or throw states) first, then the nearest. The replay doesn't name the thrower; this is
/// our own choice and only matters with more than two fighters.
fn thrower<'a>(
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
            if worn.hidden {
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
            let sway = track.and_then(|t| hang::dress(f, t, game.first, i, &by, winds, &mut puppet));
            let st = track.map_or_else(Status::default, |t| status(s, frame, t, i));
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
            let posed = a.posed(joints, puppet.animation, puppet.matched, &worn, sway.as_ref());
            let [r, g, b] = port_rgb(track.map_or(0, |t| t.port));
            let shield = st.shielding().then(|| {
                let at = centre(posed.meshes.get(..posed.body).unwrap_or(&posed.meshes))
                    .unwrap_or(Vec3::new(s.x, s.y + a.shield_size / 2.0, 0.0));
                let radius = st.shield_radius(a.shield_size) * a.scale;
                let to = Mat4::from_translation(at) * Mat4::from_scale(Vec3::splat(radius));
                placed(&bubble, to, [r, g, b, 0.4])
            });
            // (Nana comes down on Popo's)
            let platform = track.filter(|t| st.on_platform() && !t.follower).and_then(|t| {
                let p = f.platform.as_ref()?;
                let on = |j: &usize| t.at(*j).is_some_and(|p| REBIRTH_STATES.contains(&p.state));
                let since = (0..i).rev().take_while(on).count();
                Some(p.pose(a, Vec3::new(s.x, s.y, 0.0), since as f32))
            });
            let casts = screen_at.is_none() && track.is_some_and(|t| !t.follower);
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
                body: Some(posed.meshes),
                visible: posed.visible,
                // the entry's white (fitted), else the colour animation over the team shade
                tint: Some(st.tint())
                    .filter(|t| t[3] > 0.0)
                    .unwrap_or_else(|| colors::tint(table, shade, &color)),
                shine: colors::light(&color, yaw),
                shield,
                platform,
                caster,
            }
        })
        .collect()
}

/// The fighters' GL objects and what they show now.
pub struct FighterGpu {
    bodies: Vec<StageRenderer>,
    shields: Vec<StageRenderer>,
    /// (none without its model)
    platforms: Vec<Option<StageRenderer>>,
    /// Per fighter: what it shows.
    now: Vec<Now>,
}

impl FighterGpu {
    /// Upload every fighter's model (in its first pose; later frames only move vertices).
    pub fn new(gl: &glow::Context, fighters: &[Fighter]) -> Result<FighterGpu, String> {
        let mut g = FighterGpu {
            bodies: Vec::new(),
            shields: Vec::new(),
            platforms: Vec::new(),
            now: vec![Now::default(); fighters.len()],
        };
        let bubble = sphere(12, 20);
        for f in fighters {
            let m = f.assets.every_mesh();
            g.bodies
                .push(StageRenderer::new(gl, &m, &f.assets.textures.images)?);
            g.shields.push(StageRenderer::new(gl, [&bubble], &[])?);
            g.platforms.push(match &f.platform {
                Some(p) => Some(StageRenderer::new(gl, &p.meshes(), &p.textures.images)?),
                None => None,
            });
        }
        Ok(g)
    }

    /// Hand over every renderer (to delete them; see `cleanup`).
    pub fn into_renderers(self) -> impl Iterator<Item = StageRenderer> {
        let platforms = self.platforms.into_iter().flatten();
        self.bodies.into_iter().chain(self.shields).chain(platforms)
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
                on_platform: look.platform.is_some(),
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
            if let (Some(Some(r)), Some(p)) = (self.platforms.get_mut(k), &look.platform) {
                r.update_vertices(gl, &p.meshes);
                r.set_visible(&p.visible);
            }
        }
    }

    /// The fighters shown that cast shadows (each one's place and its shadow's camera).
    pub fn casters(&self) -> impl Iterator<Item = (usize, Caster)> + '_ {
        let shown = self.now.iter().enumerate().filter(|(_, n)| n.body);
        shown.filter_map(|(k, n)| Some((k, n.caster?)))
    }

    /// Draw a pass of fighter `k` and its platform in `style`'s one colour.
    pub fn paint_shape(&self, gl: &glow::Context, f: &GlFrame, pass: Pass, style: &Style, k: usize) {
        if let Some(r) = self.bodies.get(k) {
            r.paint(gl, f, pass, style);
        }
        if let (true, Some(Some(r))) = (
            self.now.get(k).is_some_and(|n| n.on_platform),
            self.platforms.get(k),
        ) {
            r.paint(gl, f, pass, style);
        }
    }

    /// Draw a pass of the fighters, their platforms and (see-through) our shields, lit as
    /// `scene` says.
    pub fn paint(&self, gl: &glow::Context, f: &GlFrame, pass: Pass, scene: &Style) {
        for (k, now) in self.now.iter().enumerate() {
            if let (true, Some(Some(r))) = (now.on_platform, self.platforms.get(k)) {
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
}

/// What one fighter shows now: drawn, its tint and light, shield up, on the platform.
#[derive(Clone, Copy, Default)]
struct Now {
    body: bool,
    tint: [f32; 4],
    shine: Option<Shine>,
    shield: bool,
    on_platform: bool,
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
