//! The live 3D view (plan step 6.6): the replay's stage and fighters from the user's own Melee
//! disc image, drawn with `svr-render3d-gl` inside an `egui::PaintCallback`.
//!
//! It draws whatever frame the tab's 2D source was last given by the playback controller, from
//! the same extracted frames ([`GameFrames`]), so play, pause, scrubbing, speed, markers and
//! presentation mode work unchanged. The disc is read and the models and animations are parsed
//! on a background thread; only the GL uploads happen on the UI thread (in the paint callback).
//! Each character is posed from its position, facing, action state and state age; see
//! `svr_render3d::actions` for how action states find their animations.

mod fighters;
mod items;

use super::twod::frames::GameFrames;
use crossbeam_channel::{Receiver, TryRecvError};
use eframe::egui::{self, Align2, Color32, FontId, Painter, Rect, Sense, Ui};
use eframe::egui_glow;
use glam::Vec3;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use svr_core::Frame;
use svr_render3d::camera::{Bounds, Camera, follow};
use svr_render3d::iso::GameFiles;
use svr_render3d::model::{Textures, WorldMesh};
use svr_render3d::stage::{StageFile, stage_file};
use svr_render3d_gl::{Frame as GlFrame, StageRenderer};

/// What the background thread loads: the stage's meshes and every character's assets.
pub struct Scene {
    stage: Vec<WorldMesh>,
    stage_textures: Textures,
    bounds: Bounds,
    /// Every character model (see [`fighters`]).
    fighters: Vec<fighters::Fighter>,
    /// The models of the replay's items and projectiles (see `items`).
    items: svr_render3d::item::ItemLibrary,
}

use fighters::Cast;

/// Read the disc and build the scene (runs on the loader thread).
pub fn load(iso: &Path, stage: u16, cast: &Cast) -> Result<Scene, String> {
    let mut files = GameFiles::open_iso(iso).map_err(|e| format!("{}: {e}", iso.display()))?;
    let name = stage_file(stage).ok_or("this stage isn't drawn in 3D yet (only the six legal stages are)")?;
    let file = StageFile::load(&mut files, name).map_err(|e| e.to_string())?;
    let (meshes, stage_textures) = file.bind_meshes().map_err(|e| e.to_string())?;
    let stage: Vec<WorldMesh> = meshes.into_iter().map(|(_, m)| m).collect();
    let all: Vec<f32> = stage.iter().flat_map(|m| m.pos.iter().copied()).collect();
    let bounds = Bounds::of_points(&all).ok_or("the stage has nothing to draw")?;
    let fighters = fighters::load(&mut files, cast)?;
    Ok(Scene {
        stage,
        stage_textures,
        bounds,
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
    fighters: Option<fighters::FighterGpu>,
    items: items::ItemGpu,
    failed: Option<String>,
}

/// The fighters' looks for a newly shown frame (`None`: unchanged).
type Pending = Arc<Mutex<Option<Vec<fighters::Look>>>>;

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

impl ThreeDSource {
    /// Start reading `iso` for `game`'s stage and characters on a background thread; `wake` is
    /// called when it's done.
    pub fn open(iso: PathBuf, game: &GameFrames, wake: impl Fn() + Send + 'static) -> Self {
        let cast = fighters::cast(game);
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
            let posed = fighters::pose(&scene.fighters, game, i, frame);
            if let Ok(mut p) = self.pending.lock() {
                *p = Some(posed);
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
        let window: Vec<Vec<[f32; 2]>> = (i.saturating_sub(19)..=i)
            .map(|k| {
                game.players
                    .iter()
                    .filter_map(|t| t.at(k).map(|s| [s.x, s.y]))
                    .collect()
            })
            .collect();
        let focus = follow(window.iter().map(Vec::as_slice)).unwrap_or(scene.bounds);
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
            if let Some(s) = &g.stage {
                s.paint(gl, &f);
                f.clear = None;
                f.clear_depth = false;
            }
            let new = pending.lock().ok().and_then(|mut p| p.take());
            if let Some(fg) = &mut g.fighters {
                fg.paint(gl, &mut f, new);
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
        g.stage = Some(StageRenderer::new(
            gl,
            &scene.stage,
            &scene.stage_textures.images,
        )?);
        g.fighters = Some(fighters::FighterGpu::new(gl, &scene.fighters)?);
        Ok(())
    })();
    if let Err(e) = made {
        g.failed = Some(e);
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
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or_else(svr_render3d::iso::env_iso)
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
        let Some(iso) = svr_render3d::iso::env_iso() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures/lras-fod-fox-puff-v3.19.0.slp");
        let l = super::super::twod::load(&p).unwrap();
        let cast: Cast = fighters::cast(&l.game);
        let s = load(Path::new(&iso), l.game.stage, &cast).unwrap();
        assert_eq!(s.fighters.len(), 2);
        assert!(!s.stage.is_empty());
    }
}
