//! The live 3D view (plan step 6.6): the replay's stage and fighters from the user's own Melee
//! disc image, drawn with `svr-render3d-gl` inside an `egui::PaintCallback`.
//!
//! It draws whatever frame the tab's 2D source was last given by the playback controller, from
//! the same extracted frames ([`GameFrames`]), so play, pause, scrubbing, speed, markers and
//! presentation mode work unchanged. The disc is read and the models and animations are parsed
//! on a background thread; only the GL uploads happen on the UI thread (in the paint callback).
//! Each character is posed from its position, facing, action state and state age; see
//! `svr_render3d::actions` for how action states find their animations.

mod cleanup;
mod items;

use super::twod::frames::GameFrames;
use crossbeam_channel::{Receiver, TryRecvError};
use eframe::egui::{self, Align2, Color32, FontId, Painter, Rect, Sense, Ui};
use eframe::egui_glow;
use glam::{Mat4, Vec3};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use svr_core::Frame;
use svr_render3d::camera::{Bounds, Camera, follow};
use svr_render3d::fighter::{FighterAssets, NANA, character_code};
use svr_render3d::iso::GameFiles;
use svr_render3d::material::Lighting;
use svr_render3d::model::WorldMesh;
use svr_render3d::stage::{Rect2, StageFile, stage_file};
use svr_render3d::stage_scene::{FIRST_FRAME, StageEvents, StagePose, StageScene};
use svr_render3d_gl::{Frame as GlFrame, StageRenderer};

/// What the background thread loads: the stage's meshes and every character's assets.
pub struct Scene {
    stage: StageScene,
    /// The stage at the first frame (what the GL objects are made from).
    stage_start: StagePose,
    bounds: Bounds,
    /// The stage's camera limits (the camera doesn't look past them), if the file has them.
    limits: Option<Rect2>,
    /// Index into [`GameFrames::players`] and that character's assets.
    fighters: Vec<(usize, FighterAssets)>,
    /// The models of the replay's items and projectiles (see `items`).
    items: svr_render3d::item::ItemLibrary,
}

/// Which characters to load: `(index into players, external character id, follower)`.
type Cast = Vec<(usize, u8, bool)>;

/// Read the disc and build the scene (runs on the loader thread).
pub fn load(iso: &Path, stage: u16, cast: &Cast) -> Result<Scene, String> {
    let mut files = GameFiles::open_iso(iso).map_err(|e| format!("{}: {e}", iso.display()))?;
    let name = stage_file(stage).ok_or("this stage isn't drawn in 3D yet (only the six legal stages are)")?;
    let file = StageFile::load(&mut files, name).map_err(|e| e.to_string())?;
    let limits = file.camera_limits();
    let stage = StageScene::new(file).map_err(|e| e.to_string())?;
    let stage_start = stage.pose(FIRST_FRAME, &StageEvents::default());
    let all: Vec<f32> = stage_start
        .meshes
        .iter()
        .flat_map(|m| m.pos.iter().copied())
        .collect();
    let bounds = Bounds::of_points(&all).ok_or("the stage has nothing to draw")?;
    let mut fighters = Vec::new();
    for &(i, character, follower) in cast {
        let Some(code) = character_code(character) else {
            continue;
        };
        let code = if follower { NANA } else { code };
        fighters.push((
            i,
            FighterAssets::load(&mut files, code).map_err(|e| e.to_string())?,
        ));
    }
    Ok(Scene {
        stage,
        stage_start,
        bounds,
        limits,
        fighters,
        items: Default::default(),
    })
}

enum Load {
    Loading(Receiver<Result<Scene, String>>),
    Ready(Arc<Scene>),
    Failed(String),
}

/// GL objects, made on the first paint (on the GL thread) and kept for the tab's life.
#[derive(Default)]
struct Gpu {
    stage: Option<StageRenderer>,
    fighters: Vec<StageRenderer>,
    items: items::ItemGpu,
    failed: Option<String>,
}

/// New vertices for each fighter's renderer (`None`: unchanged; empty: not in the game now),
/// and the stage's new pose.
#[derive(Default)]
struct Posed {
    fighters: Vec<Option<Vec<WorldMesh>>>,
    stage: Option<StagePose>,
}
type Pending = Arc<Mutex<Posed>>;

pub struct ThreeDSource {
    iso: PathBuf,
    load: Load,
    gpu: Arc<Mutex<Gpu>>,
    pending: Pending,
    shown: Option<Frame>,
    item_pending: items::Pending,
    /// The side panel's "Items and projectiles" switch, and the frame and switch the items were
    /// last posed for.
    show_items: bool,
    items_shown: Option<(Frame, bool)>,
    /// The user's turn, tilt and zoom on top of the follow camera.
    yaw: f32,
    pitch: f32,
    zoom: f32,
}

impl Drop for ThreeDSource {
    /// Queue the GL objects for deletion at the next paint (see [`cleanup`]); a paint callback
    /// still in flight finds the tab closed and makes nothing new.
    fn drop(&mut self) {
        if let Ok(mut g) = self.gpu.lock() {
            let mut old = std::mem::replace(
                &mut *g,
                Gpu {
                    failed: Some("closed".into()),
                    ..Gpu::default()
                },
            );
            let items = old.items.take_renderers();
            cleanup::bury(old.stage.into_iter().chain(old.fighters).chain(items));
        }
    }
}

impl ThreeDSource {
    /// Start reading `iso` for `game`'s stage and characters on a background thread; `wake` is
    /// called when it's done.
    pub fn open(iso: PathBuf, game: &GameFrames, wake: impl Fn() + Send + 'static) -> Self {
        let cast: Cast = game
            .players
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.first_state().map(|s| (i, s.character, t.follower)))
            .collect();
        let stage = game.stage;
        let kinds = items::kinds(game);
        let (tx, rx) = crossbeam_channel::bounded(1);
        let path = iso.clone();
        let spawned = std::thread::Builder::new()
            .name("threed-load".into())
            .spawn(move || {
                let scene = load(&path, stage, &cast).map(|mut s| {
                    s.items = items::load(&path, &kinds);
                    s
                });
                let _ = tx.send(scene);
                wake();
            });
        let load = match spawned {
            Ok(_) => Load::Loading(rx),
            Err(e) => Load::Failed(format!("couldn't start loading: {e}")),
        };
        Self {
            iso,
            load,
            gpu: Arc::default(),
            pending: Arc::default(),
            shown: None,
            item_pending: Arc::default(),
            show_items: true,
            items_shown: None,
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
        }
    }

    /// The disc image this view reads.
    pub fn iso(&self) -> &Path {
        &self.iso
    }

    /// Follow the side panel's "Items and projectiles" switch.
    pub fn set_show_items(&mut self, on: bool) {
        self.show_items = on;
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.load, Load::Loading(_))
    }

    pub fn error(&self) -> Option<&str> {
        match &self.load {
            Load::Failed(e) => Some(e),
            _ => None,
        }
    }

    fn poll(&mut self) {
        let Load::Loading(rx) = &self.load else { return };
        self.load = match rx.try_recv() {
            Ok(Ok(s)) => Load::Ready(Arc::new(s)),
            Ok(Err(e)) => Load::Failed(e),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Load::Failed("loading stopped unexpectedly".into()),
        };
    }

    /// Draw `frame` of `game` into `rect`; drags in `rect` turn the view, the wheel zooms.
    pub fn paint(&mut self, ui: &mut Ui, rect: Rect, game: &GameFrames, frame: Frame) {
        self.poll();
        let painter = ui.painter_at(rect);
        let scene = match &self.load {
            Load::Ready(s) => s.clone(),
            Load::Loading(_) => {
                return message(
                    &painter,
                    rect,
                    "Loading the 3D models from your Melee disc…",
                    Color32::GRAY,
                );
            }
            Load::Failed(e) => {
                return message(&painter, rect, &format!("No 3D view: {e}"), Color32::LIGHT_RED);
            }
        };
        if let Some(e) = self.gpu.lock().ok().and_then(|g| g.failed.clone()) {
            return message(&painter, rect, &format!("No 3D view: {e}"), Color32::LIGHT_RED);
        }
        // turn and zoom with the right mouse button / wheel (left click plays and pauses)
        let resp = ui.interact(rect, ui.make_persistent_id("threed-orbit"), Sense::drag());
        if resp.dragged_by(egui::PointerButton::Secondary) {
            let d = resp.drag_delta();
            self.yaw -= d.x * 0.01;
            self.pitch = (self.pitch + d.y * 0.01).clamp(-1.4, 1.4);
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            self.zoom = (self.zoom * (-scroll * 0.002).exp()).clamp(0.05, 20.0);
        }

        let i = usize::try_from(frame - game.first).unwrap_or(0);
        if self.shown != Some(frame) {
            self.shown = Some(frame);
            let posed: Vec<Option<Vec<WorldMesh>>> = scene
                .fighters
                .iter()
                .map(|(p, assets)| {
                    let s = game.players.get(*p).and_then(|t| t.at(i));
                    Some(s.map_or_else(Vec::new, |s| {
                        let place = Mat4::from_translation(Vec3::new(s.x, s.y, 0.0))
                            * Mat4::from_rotation_y(s.facing * std::f32::consts::FRAC_PI_2);
                        assets.pose(s.state, s.state_age, s.airborne, place).meshes
                    }))
                })
                .collect();
            let stage = scene.stage.pose(frame, &stage_events(game, frame));
            if let Ok(mut p) = self.pending.lock() {
                *p = Posed {
                    fighters: posed,
                    stage: Some(stage),
                };
            }
        }
        if self.items_shown != Some((frame, self.show_items)) {
            self.items_shown = Some((frame, self.show_items));
            let posed = if self.show_items {
                items::pose(&scene.items, game, frame)
            } else {
                Vec::new()
            };
            if let Ok(mut p) = self.item_pending.lock() {
                *p = Some(posed);
            }
        }
        // the fighters' last few positions, kept inside the stage's camera limits (a fighter far
        // off-stage doesn't pull the camera away), else the camera limits themselves
        let window: Vec<Vec<[f32; 2]>> = (i.saturating_sub(19)..=i)
            .map(|k| {
                game.players
                    .iter()
                    .filter_map(|t| t.at(k))
                    // not dead or respawning (action states 0-10, as the 2D follow camera)
                    .filter(|s| s.state > 10)
                    .map(|s| [s.x, s.y])
                    .map(|p| scene.limits.map_or(p, |l| l.clamp(p)))
                    .collect()
            })
            .collect();
        let rest = scene.limits.map_or(scene.bounds, |l| l.bounds(40.0));
        let focus = follow(window.iter().map(Vec::as_slice)).unwrap_or(rest);
        let aspect = rect.width() / rect.height().max(1.0);
        let mut camera = Camera::framing(&focus, &scene.bounds, aspect);
        camera.yaw = self.yaw;
        camera.pitch += self.pitch;
        camera.zoom(self.zoom);
        camera.fit_planes(&scene.bounds);
        let view_proj = camera.view_projection(aspect);

        let (gpu, pending) = (self.gpu.clone(), self.pending.clone());
        let item_pending = self.item_pending.clone();
        let cb = egui_glow::CallbackFn::new(move |_info, painter| {
            let gl = painter.gl();
            cleanup::free(gl);
            let Ok(mut g) = gpu.lock() else { return };
            if g.stage.is_none() && g.failed.is_none() {
                upload(gl, &mut g, &scene);
            }
            let mut f = GlFrame {
                view_proj,
                light: Vec3::new(0.3, 0.7, 0.6),
                clear: Some([0.08, 0.09, 0.12, 1.0]),
                clear_depth: true,
            };
            let mut new = pending
                .lock()
                .map(|mut p| std::mem::take(&mut *p))
                .unwrap_or_default();
            if let Some(s) = &mut g.stage {
                if let Some(p) = new.stage.take() {
                    s.update_vertices(gl, &p.meshes);
                    let mats: Vec<_> = p.meshes.iter().map(|m| m.material).collect();
                    s.update_materials(&mats);
                    s.set_visible(&p.visible);
                }
                s.paint(gl, &f);
                f.clear = None;
                f.clear_depth = false;
            }
            let mut new = new.fighters;
            for (k, r) in g.fighters.iter().enumerate() {
                match new.get_mut(k).and_then(Option::take) {
                    Some(m) if m.is_empty() => continue,
                    Some(m) => r.update_vertices(gl, &m),
                    None => {}
                }
                r.paint(gl, &f);
                f.clear = None;
                f.clear_depth = false;
            }
            let new = item_pending.lock().ok().and_then(|mut p| p.take());
            let g = &mut *g;
            g.items.paint(gl, &scene.items, new, &f);
        });
        ui.painter().add(egui::PaintCallback {
            rect,
            callback: Arc::new(cb),
        });
    }
}

/// Make the GL objects for `scene` (on the GL thread).
fn upload(gl: &eframe::glow::Context, g: &mut Gpu, scene: &Scene) {
    let made = (|| -> Result<(), String> {
        let start = &scene.stage_start;
        let mut stage = StageRenderer::new(gl, &start.meshes, &scene.stage.textures.images)?;
        stage.set_visible(&start.visible);
        stage.set_groups(&start.group);
        for (k, l) in scene.stage.lighting.iter().enumerate() {
            stage.set_lighting(k, l.clone());
        }
        g.stage = Some(stage);
        // each fighter's layout comes from one pose; later frames only move its vertices
        let rest = Mat4::IDENTITY;
        for (_, a) in &scene.fighters {
            let m = a.pose(14, 0.0, false, rest).meshes;
            let mut r = StageRenderer::new(gl, &m, &a.textures.images)?;
            r.set_lighting(0, Lighting::default());
            g.fighters.push(r);
        }
        Ok(())
    })();
    if let Err(e) = made {
        g.failed = Some(e);
    }
}

/// What the replay recorded about the stage at `frame`: Fountain of Dreams' platform heights
/// (their heights at the start of a match until the first event) and Dream Land's latest Whispy
/// blow (the stage scene plays it out whole; replays from before Slippi 3.18 record neither).
fn stage_events(game: &GameFrames, frame: Frame) -> StageEvents {
    use super::twod::stages::{FOD_START_LEFT, FOD_START_RIGHT};
    let e = &game.stage_events;
    match game.stage {
        2 => StageEvents {
            platforms: vec![
                (0, e.fod_height(0, frame).unwrap_or(FOD_START_RIGHT)),
                (1, e.fod_height(1, frame).unwrap_or(FOD_START_LEFT)),
            ],
            ..StageEvents::default()
        },
        28 if !e.whispy.is_empty() => StageEvents {
            whispy: Some(
                e.whispy
                    .iter()
                    .take_while(|w| w.frame <= frame)
                    .filter(|w| w.direction != 0)
                    .last()
                    .map_or((0, 0), |w| (w.direction, w.frame)),
            ),
            ..StageEvents::default()
        },
        _ => StageEvents::default(),
    }
}

fn message(painter: &Painter, rect: Rect, text: &str, color: Color32) {
    painter.rect_filled(rect, 0.0, Color32::from_rgb(0x15, 0x17, 0x1c));
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional(15.0),
        color,
    );
}

/// The disc image for the 3D view: the one in the settings (the same as "Open in Dolphin"
/// uses), else `SVR_MELEE_ISO`.
pub fn iso_path(setting: Option<&Path>) -> Option<PathBuf> {
    setting
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("SVR_MELEE_ISO").map(PathBuf::from))
        .filter(|p| !p.as_os_str().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_wrong_disc_is_an_error_not_a_panic() {
        let e = load(Path::new("/does/not/exist.iso"), 2, &Vec::new())
            .err()
            .unwrap();
        assert!(e.contains("exist.iso"), "{e}");
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("fake.iso");
        std::fs::write(&fake, vec![0u8; 4096]).unwrap();
        assert!(load(&fake, 2, &Vec::new()).is_err());
    }

    #[test]
    fn iso_from_settings_first() {
        assert_eq!(iso_path(Some(Path::new("/m.iso"))), Some(PathBuf::from("/m.iso")));
    }

    /// The whole scene of a fixture from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn loads_a_fixture_scene_when_available() {
        let Some(iso) = std::env::var_os("SVR_MELEE_ISO") else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures/lras-fod-fox-puff-v3.19.0.slp");
        let l = super::super::twod::load(&p).unwrap();
        let cast: Cast = l
            .game
            .players
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.first_state().map(|s| (i, s.character, t.follower)))
            .collect();
        let s = load(Path::new(&iso), l.game.stage, &cast).unwrap();
        assert_eq!(s.fighters.len(), 2);
        assert!(!s.stage_start.meshes.is_empty());
    }
}
