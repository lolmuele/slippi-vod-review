//! The 3D view's fighters: each character in its replay costume, Zelda and Sheik both loaded so
//! a transform just switches models, and the recorded state drawn on top (shield bubble, hit
//! flash, invulnerability and intangibility blinking, hitlag shake, respawn platform; see
//! `svr_render3d::status` for what each one is made from).

use super::super::twod::frames::{GameFrames, Hurtbox, PlayerState, PlayerTrack};
use super::colors::{self, Colors};
use eframe::glow;
use glam::{Mat4, Vec3};
use svr_core::Frame;
use svr_render3d::actions::stand_in;
use svr_render3d::colanim;
use svr_render3d::effects::events::StarKo;
use svr_render3d::fighter::{FighterAssets, NANA, character_code};
use svr_render3d::iso::GameFiles;
use svr_render3d::material::Lighting;
use svr_render3d::model::WorldMesh;
use svr_render3d::shapes::{placed, platform, sphere};
use svr_render3d::status::{self, Status, port_rgb};
use svr_render3d::still;
use svr_render3d_gl::{Frame as GlFrame, Glow, StageRenderer};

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
}

/// Load every model of `cast` (on the loader thread).
pub fn load(files: &mut GameFiles, cast: &Cast) -> Result<Vec<Fighter>, String> {
    let mut out = Vec::new();
    // the executable's motion tables, read once for every fighter
    let motion = svr_render3d::motion::MotionTables::load(files).ok();
    for c in cast {
        let Some(code) = character_code(c.character) else {
            continue;
        };
        let code = if c.follower { NANA } else { code };
        out.push(Fighter {
            track: c.track,
            character: c.character,
            assets: FighterAssets::load_costume_with(files, code, c.costume, motion.as_ref())
                .map_err(|e| e.to_string())?,
        });
    }
    Ok(out)
}

/// One fighter's look on one frame.
#[derive(Default)]
pub struct Look {
    /// The posed meshes; `None` when not drawn (not in the game, or the other of Zelda/Sheik).
    pub body: Option<Vec<WorldMesh>>,
    pub tint: [f32; 4],
    /// The colour animation's light, if any.
    pub glow: Option<Glow>,
    pub shield: Option<WorldMesh>,
    pub platform: Option<WorldMesh>,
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

/// Pose every fighter for frame index `i` (frame `frame`) of `game`.
/// `colors`: the fighters' colour animations (as `fighters`, see [`super::colors`]); `table`
/// their table, for the team shades.
pub fn pose(
    fighters: &[Fighter],
    game: &GameFrames,
    i: usize,
    frame: Frame,
    colors: &[Colors],
    table: Option<&colanim::Table>,
    star: Option<StarKo>,
) -> Vec<Look> {
    let (bubble, disc) = (sphere(12, 20), platform(24));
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
            // a state without an animation: hidden, or the pose the fighter had (`still`)
            let a = &f.assets;
            let animated = |s: &PlayerState| {
                a.actions.animation(&a.anims, s.state).is_some() || stand_in(s.state).is_some()
            };
            let mut held = s;
            if !animated(s) && thrower(fighters, &models, game, i, k).is_none() {
                if still::hidden(s.state) {
                    return Look::default();
                }
                if still::keeps_pose(s.state)
                    && let Some(t) = track
                    && let Some(j) = still::held_from(i, |j| t.at(j).is_some_and(animated))
                    && let Some(p) = t.at(j)
                {
                    held = p;
                }
            }
            let st = track.map_or_else(Status::default, |t| status(s, frame, t, i));
            // a star KO flies into the background
            let depth = match star.filter(|_| STAR_KO.contains(&s.state)) {
                Some(star) => {
                    let since = (0..i)
                        .rev()
                        .take_while(|&j| {
                            let at = track.and_then(|t| t.at(j));
                            at.is_some_and(|p| STAR_KO.contains(&p.state))
                        })
                        .count();
                    match star.depth_on(since as i32) {
                        Some(z) => z,
                        None => return Look::default(),
                    }
                }
                None => 0.0,
            };
            let place = Mat4::from_translation(Vec3::new(s.x + st.shake(), s.y, depth))
                * Mat4::from_rotation_y(s.facing * std::f32::consts::FRAC_PI_2);
            // a throw's victim plays the thrower's animation for it (`svr_render3d::thrown`)
            let posed = thrower(fighters, &models, game, i, k)
                .and_then(|t| a.pose_thrown(s.state, s.state_age, place, &t.assets))
                .unwrap_or_else(|| {
                    let turn = track.and_then(|t| super::effects::body_turn(f, t, game.first, frame));
                    a.pose_turned(held.state, held.state_age, held.airborne, place, turn)
                });
            let [r, g, b] = port_rgb(track.map_or(0, |t| t.port));
            let shield = st.shielding().then(|| {
                let at = centre(posed.meshes.get(..posed.body).unwrap_or(&posed.meshes))
                    .unwrap_or(Vec3::new(s.x, s.y + a.shield_size / 2.0, 0.0));
                let radius = st.shield_radius(a.shield_size) * a.scale;
                let to = Mat4::from_translation(at) * Mat4::from_scale(Vec3::splat(radius));
                placed(&bubble, to, [r, g, b, 0.4])
            });
            let platform = st.on_platform().then(|| {
                let to = Mat4::from_translation(Vec3::new(s.x, s.y, 0.0))
                    * Mat4::from_scale(Vec3::new(8.0, 1.2, 8.0));
                let mix = |c: f32| 0.75 + 0.25 * c;
                placed(&disc, to, [mix(r), mix(g), mix(b), 1.0])
            });
            let shade = track.map_or(0, |t| t.shade);
            let color = colors.get(k).map(|c| c.look).unwrap_or_default();
            Look {
                body: Some(posed.meshes),
                // the entry's white (fitted), else the colour animation over the team shade
                tint: Some(st.tint())
                    .filter(|t| t[3] > 0.0)
                    .unwrap_or_else(|| colors::tint(table, shade, &color)),
                glow: colors::glow(&color, s.facing),
                shield,
                platform,
            }
        })
        .collect()
}

/// The fighters' GL objects and what they show now.
pub struct FighterGpu {
    bodies: Vec<StageRenderer>,
    shields: Vec<StageRenderer>,
    platforms: Vec<StageRenderer>,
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
        let (bubble, disc) = (sphere(12, 20), platform(24));
        for f in fighters {
            let m = f.assets.pose(14, 0.0, false, Mat4::IDENTITY).meshes;
            let mut body = StageRenderer::new(gl, &m, &f.assets.textures.images)?;
            body.set_lighting(0, Lighting::default());
            g.bodies.push(body);
            g.shields.push(StageRenderer::new(gl, [&bubble], &[])?);
            g.platforms.push(StageRenderer::new(gl, [&disc], &[])?);
        }
        Ok(g)
    }

    /// Hand over every renderer (to delete them; see `cleanup`).
    pub fn into_renderers(self) -> impl Iterator<Item = StageRenderer> {
        self.bodies.into_iter().chain(self.shields).chain(self.platforms)
    }

    /// Take the new looks, if any, then draw the platforms and bodies. The see-through shields
    /// come later ([`FighterGpu::paint_shields`]), after everything solid (items too), so what is
    /// behind a shield shows through it. Clears as `f` says on the first draw and turns that off.
    pub fn paint(&mut self, gl: &glow::Context, f: &mut GlFrame, looks: Option<Vec<Look>>) {
        for (k, look) in looks.into_iter().flatten().enumerate() {
            let Some(now) = self.now.get_mut(k) else { break };
            *now = Now {
                body: look.body.is_some(),
                tint: look.tint,
                glow: look.glow,
                shield: look.shield.is_some(),
                on_platform: look.platform.is_some(),
            };
            let update = |r: Option<&mut StageRenderer>, m: Option<WorldMesh>| {
                if let (Some(r), Some(m)) = (r, m) {
                    r.update_vertices(gl, std::slice::from_ref(&m));
                }
            };
            if let (Some(r), Some(m)) = (self.bodies.get_mut(k), &look.body) {
                r.update_vertices(gl, m);
            }
            update(self.shields.get_mut(k), look.shield);
            update(self.platforms.get_mut(k), look.platform);
        }
        for (k, now) in self.now.iter().enumerate() {
            if let (true, Some(r)) = (now.on_platform, self.platforms.get(k)) {
                draw(gl, r, [0.0; 4], None, f);
            }
            if let (true, Some(r)) = (now.body, self.bodies.get(k)) {
                draw(gl, r, now.tint, now.glow, f);
            }
        }
    }

    /// The see-through shields of the fighters drawn by the last [`FighterGpu::paint`].
    pub fn paint_shields(&self, gl: &glow::Context, f: &mut GlFrame) {
        for (k, now) in self.now.iter().enumerate() {
            if let (true, Some(r)) = (now.shield, self.shields.get(k)) {
                draw(gl, r, [0.0; 4], None, f);
            }
        }
    }
}

/// What one fighter shows now: drawn, its tint and light, shield up, on the platform.
#[derive(Clone, Copy, Default)]
struct Now {
    body: bool,
    tint: [f32; 4],
    glow: Option<Glow>,
    shield: bool,
    on_platform: bool,
}

fn draw(gl: &glow::Context, r: &StageRenderer, tint: [f32; 4], glow: Option<Glow>, f: &mut GlFrame) {
    r.paint_lit(gl, f, tint, glow);
    f.clear = None;
    f.clear_depth = false;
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
