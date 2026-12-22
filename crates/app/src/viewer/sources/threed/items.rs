//! Items and projectiles in the 3D view: their models are read with the rest of the scene, each
//! frame's items are posed from the replay's item frames (type, state, position, facing; the
//! state's age is counted by spawn id), and drawn from a pool of renderers per item type.
//!
//! Item types without a model (not mapped yet, a missing or damaged file) are skipped and
//! logged once, never an error: the rest of the view still draws.

use super::super::twod::frames::{GameFrames, ItemState};
use super::colors::Colors;
use super::effects::Joints;
use super::fighters::Fighter;
use super::wear;
use glam::{Mat4, Vec3};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex};
use svr_core::Frame;
use svr_render3d::held;
use svr_render3d::iso::GameFiles;
use svr_render3d::item::{ItemLibrary, ItemModel};
use svr_render3d::model::{Pass, WorldMesh};
use svr_render3d_gl::{Frame as GlFrame, StageRenderer, Style};

/// Every item type that appears in `game`.
pub fn kinds(game: &GameFrames) -> Vec<u16> {
    let set: BTreeSet<u16> = (game.first..=game.last)
        .flat_map(|f| game.items(f).iter().map(|i| i.kind))
        .collect();
    set.into_iter().collect()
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

/// Items that point the way they fly: Fox's and Falco's lasers, arrows, Sheik's thrown needles,
/// Samus's missile (as melee-3d-viewer, MIT, draws them; the lasers as `itfoxlaser.c` turns
/// them).
const TILTS: [u16; 6] = [0x36, 0x37, 0x40, 0x41, 0x4f, 0x5f];

/// Where an item is drawn: its position, turned to face the way it faces when its model turns,
/// and for [`TILTS`] tipped to point along its velocity.
fn place(it: &ItemState, turns: bool) -> Mat4 {
    let mut at = Mat4::from_translation(Vec3::new(it.x, it.y, 0.0));
    let f = it.facing.signum();
    let [vx, vy] = it.vel;
    if TILTS.contains(&it.kind) && f != 0.0 && vx.hypot(vy) > 1e-3 {
        // the model points +x (turned: the way it faces); tip it from there to the velocity
        at *= Mat4::from_rotation_z((vy * f).atan2(vx * f));
    }
    if turns && f != 0.0 {
        at * Mat4::from_rotation_y(f * std::f32::consts::FRAC_PI_2)
    } else {
        at
    }
}

/// Where items are: the ones in a fighter's hand move with it ([`held`]), the others are where
/// the replay says.
pub(super) struct Places<'a> {
    lib: &'a ItemLibrary,
    /// By the port that can own items.
    holders: Vec<(u8, Joints<'a>)>,
    models: Vec<(usize, u8)>,
}

impl<'a> Places<'a> {
    pub fn new(lib: &'a ItemLibrary, fighters: &'a [Fighter], game: &'a GameFrames) -> Places<'a> {
        let holders = fighters
            .iter()
            .filter_map(|f| {
                let track = game.players.get(f.track)?;
                (!track.follower).then(|| (track.port, Joints::new(f, track, game.first)))
            })
            .collect();
        Places {
            lib,
            holders,
            models: fighters.iter().map(|f| (f.track, f.character)).collect(),
        }
    }

    /// The model of items of type `kind`.
    pub fn model(&self, kind: u16) -> Option<&'a ItemModel> {
        self.lib.models.get(&kind)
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
                Some(m) => held::place(m, it.state, it.state_age as f32, hand, scale),
                None => Some(hand),
            }
            .unwrap_or_else(|| Mat4::from_translation(hand.w_axis.truncate()));
        }
        place(it, model.is_some_and(|m| m.article.turns))
    }
}

/// The meshes of every drawn item on `frame`, by item type, in the replay's order (an
/// afterimage's second copy right after it).
pub fn pose(
    lib: &ItemLibrary,
    fighters: &[Fighter],
    game: &GameFrames,
    frame: Frame,
    colors: &[Colors],
) -> Vec<(u16, Vec<WorldMesh>)> {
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
        // (an afterimage that stands still is hidden, all but its copy: `it_8029D798`)
        if !(AFTERIMAGES.contains(&it.kind) && it.state == 2) {
            let posed = m.pose(it.state, it.state_age as f32, at);
            out.push((it.kind, posed.meshes));
        }
        if let Some(back) = afterimage_copy(game, it, frame) {
            let posed = m.pose(it.state, it.state_age as f32, place(&back, m.article.turns));
            out.push((it.kind, posed.meshes));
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
pub type Pending = Arc<Mutex<Option<Vec<(u16, Vec<WorldMesh>)>>>>;

/// GL renderers for items, made on the GL thread as more instances of a type are on screen.
#[derive(Default)]
pub struct ItemGpu {
    /// Renderers per item type; the n-th item of a type on screen uses the n-th.
    pool: HashMap<u16, Vec<StageRenderer>>,
    /// The instances drawn in the last update, `(type, pool index)`.
    drawn: Vec<(u16, usize)>,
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
        new: Option<Vec<(u16, Vec<WorldMesh>)>>,
    ) {
        if let Some(items) = new {
            self.drawn.clear();
            let mut used: HashMap<u16, usize> = HashMap::new();
            for (kind, meshes) in items {
                let n = used.entry(kind).or_default();
                let pool = self.pool.entry(kind).or_default();
                if *n < pool.len() {
                    pool[*n].update_vertices(gl, &meshes);
                } else if !self.failed {
                    let Some(m) = lib.models.get(&kind) else { continue };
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

    #[test]
    fn items_turn_only_when_their_model_turns() {
        let it = ItemState {
            kind: 0x37,
            x: 1.0,
            y: 2.0,
            owner: None,
            state: 0,
            state_age: 0,
            facing: -1.0,
            vel: [0.0; 2],
            spawn_id: 0,
            misc: None,
        };
        let p = place(&it, true).transform_point3(Vec3::X);
        assert!((p - Vec3::new(1.0, 2.0, 1.0)).length() < 1e-5, "{p}");
        let p = place(&it, false).transform_point3(Vec3::X);
        assert!((p - Vec3::new(2.0, 2.0, 0.0)).length() < 1e-5, "{p}");
    }

    #[test]
    fn arrows_point_along_their_velocity() {
        let mut it = ItemState {
            kind: 0x40,
            x: 0.0,
            y: 0.0,
            owner: None,
            state: 0,
            state_age: 0,
            facing: 1.0,
            vel: [1.0, 1.0],
            spawn_id: 0,
            misc: None,
        };
        // without turning, +x is the way the arrow points
        let d = place(&it, false).transform_vector3(Vec3::X);
        assert!((d - Vec3::new(1.0, 1.0, 0.0).normalize()).length() < 1e-5, "{d}");
        // facing left and flying down-left: its nose (−x before tipping) points down-left
        it.facing = -1.0;
        it.vel = [-1.0, -1.0];
        let d = place(&it, false).transform_vector3(-Vec3::X);
        assert!(
            (d - Vec3::new(-1.0, -1.0, 0.0).normalize()).length() < 1e-5,
            "{d}"
        );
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
