//! The live 3D view (plan step 6.6): the replay's stage and fighters from the user's own Melee
//! disc image, drawn with `svr-render3d-gl` inside an `egui::PaintCallback`.
//!
//! It draws whatever frame the tab's 2D source was last given by the playback controller, from
//! the same extracted frames ([`GameFrames`]), so play, pause, scrubbing, speed, markers and
//! presentation mode work unchanged. The disc is read and the models and animations are parsed
//! on a background thread; only the GL uploads happen on the UI thread (in the paint callback).
//! Each character is posed from its position, facing, action state and state age; see
//! `svr_render3d::actions` for how action states find their animations.

mod chains;
mod cleanup;
mod colors;
mod copying;
mod effects;
mod fighters;
mod follow;
mod hang;
mod hud;
mod item_effects;
mod items;
mod puppets;
mod screen;
mod shade;
pub mod sounds;
mod wear;

use super::twod::frames::GameFrames;
use super::video::Sound;
use crossbeam_channel::{Receiver, TryRecvError};
use eframe::egui::{self, Align2, Color32, FontId, Painter, Rect, Sense, Ui};
use eframe::egui_glow;
use sounds::follow::Shows;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use svr_core::Frame;
use svr_render3d::camera::{Bounds, Camera};
use svr_render3d::gamecam::{GameCamera, QuakeModel, StageCamera, projection_for, screen_ko_quake_delay};
use svr_render3d::ground::Ground;
use svr_render3d::iso::GameFiles;
use svr_render3d::model::Pass;
use svr_render3d::stage::{StageFile, stage_file};
use svr_render3d::stage_play::{changes_for, fliers_for};
use svr_render3d::stage_scene::{MIRROR_LAYER, StageEvents, StagePose, StageScene};
use svr_render3d_gl::{Frame as GlFrame, StageRenderer, Style};

/// What the background thread loads: the stage's meshes and every character's assets.
pub struct Scene {
    stage: StageScene,
    /// The stage at the first frame (what the GL objects are made from).
    stage_start: StagePose,
    bounds: Bounds,
    /// The game camera's settings for the stage, its screen shakes, and how long after a screen
    /// KO's hit the second shake comes.
    camera: StageCamera,
    quakes: QuakeModel,
    /// When the stage itself shakes the camera, in frames after the match's start.
    shakes: Vec<std::ops::Range<i32>>,
    screen_ko_delay: Option<usize>,
    /// Every character model (see [`fighters`]).
    fighters: Vec<fighters::Fighter>,
    /// What blows through their hair and capes.
    winds: hang::Winds,
    /// The models of the replay's items and projectiles (see `items`).
    items: svr_render3d::item::ItemLibrary,
    /// The effect models (see `effects`).
    effects: effects::EffectLibrary,
    /// What Pokémon Stadium's big screen shows.
    screen: Option<screen::Program>,
    /// The game's HUD (`None`: the disc has none we can show).
    hud: Option<hud::Program>,
    /// What the match sounds like (`None`: the disc has no sounds we can play).
    sounds: Option<sounds::Sounds>,
}

impl Scene {
    fn camera(&self) -> follow::CameraSetup<'_> {
        follow::CameraSetup {
            stage: &self.camera,
            quakes: &self.quakes,
            shakes: &self.shakes,
            screen_ko_delay: self.screen_ko_delay,
            fighters: &self.fighters,
            items: &self.items,
        }
    }

    /// Get the game's HUD for the match.
    fn plan_hud(&mut self, iso: &Path, game: &GameFrames) {
        let files = GameFiles::open_iso(iso).ok();
        self.hud =
            files.and_then(|mut f| hud::Program::load(&mut f, game, &self.stage.file, self.camera.limits));
    }

    /// Plan the big screen of a match on Pokémon Stadium.
    fn plan_screen(&mut self, iso: &Path, game: &GameFrames) {
        let dol = GameFiles::open_iso(iso).and_then(|mut f| f.read_dol());
        self.screen = dol.ok().and_then(|dol| {
            let stage = &self.stage.file.archive;
            screen::Program::new(stage, &dol, game, &self.camera(), &self.bounds)
        });
    }
}

use fighters::Cast;

/// Read the disc and build the scene (runs on the loader thread).
pub fn load(iso: &Path, stage: u16, cast: &Cast) -> Result<Scene, String> {
    let mut files = GameFiles::open_iso(iso).map_err(|e| format!("{}: {e}", iso.display()))?;
    let name = stage_file(stage).ok_or("this stage isn't drawn in 3D yet (only the six legal stages are)")?;
    let file = StageFile::load(&mut files, name).map_err(|e| e.to_string())?;
    let camera = file.game_camera().unwrap_or_default();
    let quakes = file.quake_model().unwrap_or_default();
    let screen_ko_delay = files
        .read(svr_render3d::thrown::COMMON_FILE)
        .ok()
        .and_then(|b| svr_render3d::hsd::archive::Archive::parse(&b).ok())
        .and_then(|a| screen_ko_quake_delay(&a));
    let stage = if stage == 3 {
        stadium_scene(&mut files, file)?
    } else {
        StageScene::new(file).map_err(|e| e.to_string())?
    };
    let stage_start = stage.start();
    let all: Vec<f32> = stage_start
        .meshes
        .iter()
        .flat_map(|m| m.pos.iter().copied())
        .collect();
    let bounds = Bounds::of_points(&all).ok_or("the stage has nothing to draw")?;
    let fighters = fighters::load(&mut files, cast, &Arc::new(Ground::of(&stage.file)))?;
    // (for matches of up to an hour)
    let shakes = svr_render3d::stage_play::last_shakes(&stage.file, 60 * 60 * 60);
    Ok(Scene {
        stage,
        stage_start,
        bounds,
        camera,
        quakes,
        shakes,
        screen_ko_delay,
        fighters,
        items: Default::default(),
        effects: Default::default(),
        winds: Default::default(),
        screen: None,
        hud: None,
        sounds: None,
    })
}

/// Read all of `game` (runs on the loader thread).
fn load_all(iso: &Path, game: &GameFrames) -> Result<Scene, String> {
    let kinds = items::kinds(game);
    let frames = wear::Frames::of(game);
    let stars = copying::stars(game);
    let air = hang::Air::of(game);
    let mut s = load(iso, game.stage, &fighters::cast(game))?;
    s.items = items::load(iso, &kinds);
    wear::fit(&mut s.fighters, &s.items, &frames);
    copying::fit(&mut s.fighters, &frames.players, &stars);
    s.winds = hang::Winds::new(&s.fighters, &frames.players, air, &s.stage.file);
    let codes: Vec<&str> = s.fighters.iter().map(|f| f.assets.code.as_str()).collect();
    s.effects = effects::load(iso, &codes, &kinds, &s.items);
    s.effects.add_particles(&s.stage.file);
    let blows = s.effects.blows(&s.fighters, &s.items, game);
    for (f, struck) in s.fighters.iter_mut().zip(blows) {
        f.cues.struck = struck;
    }
    if game.stage == 3 {
        s.plan_screen(iso, game);
    }
    s.plan_hud(iso, game);
    let sounds = sounds::load(iso, &s.camera(), &s.stage.file, &s.effects, game);
    s.sounds = sounds;
    Ok(s)
}

/// Pokémon Stadium with its transformation fields (see `svr_render3d::stadium`).
fn stadium_scene(files: &mut GameFiles, file: StageFile) -> Result<StageScene, String> {
    use svr_render3d::stadium::form_file;
    let mut forms = Vec::new();
    for kind in [3, 4, 6, 9] {
        if let Some(name) = form_file(kind) {
            forms.push((kind, StageFile::load(files, name).map_err(|e| e.to_string())?));
        }
    }
    StageScene::stadium(file, forms).map_err(|e| e.to_string())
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
    effects: effects::EffectGpu,
    particles: Option<svr_render3d_gl::ParticleRenderer>,
    shade: shade::ShadeGpu,
    screen: screen::ScreenGpu,
    hud: hud::HudGpu,
    failed: Option<String>,
}

/// The fighters' looks and the stage's pose for a newly shown frame (`None`: unchanged).
#[derive(Default)]
struct Posed {
    fighters: Option<Vec<fighters::Look>>,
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
    effect_pending: effects::Pending,
    effects_shown: Option<Frame>,
    /// The particles of the frame shown (drawn as sprites for the camera of each paint).
    particles: Vec<Vec<svr_render3d::particles::sim::Particle>>,
    /// Where the ports' camera bones are on the frame shown.
    bones: Vec<(u8, glam::Vec3)>,
    /// The models shown on it and where they are.
    casters: Vec<(usize, shade::Caster)>,
    /// The colour a strong hit lays over the whole picture on the frame shown (RGBA, 0..1).
    flash: Option<[f32; 4]>,
    /// The sword trails of the frame shown.
    trails: Vec<svr_render3d::particles::Sprite>,
    /// The side panel's "Items and projectiles" switch, and the frame and switch the items were
    /// last posed for.
    show_items: bool,
    /// The side panel's "HUD" switch, and the pictures of the players' names.
    show_hud: bool,
    names: Vec<Option<egui::TextureHandle>>,
    items_shown: Option<(Frame, bool)>,
    /// The user's turn, tilt and zoom on top of the follow camera.
    yaw: f32,
    pitch: f32,
    zoom: f32,
    playing: sounds::follow::Playing,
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
            let effects = old.effects.take_renderers();
            cleanup::bury_particles(old.particles.take());
            cleanup::bury_canvases(old.shade.take());
            cleanup::bury_pictures(old.screen.take());
            let (hud, canvas, lenses) = old.hud.take();
            cleanup::bury_canvases(canvas.into_iter().collect());
            cleanup::bury_pictures(lenses);
            let fighters = old
                .fighters
                .into_iter()
                .flat_map(fighters::FighterGpu::into_renderers);
            cleanup::bury(
                old.stage
                    .into_iter()
                    .chain(hud)
                    .chain(fighters)
                    .chain(items)
                    .chain(effects),
            );
        }
    }
}

impl ThreeDSource {
    /// Start reading `iso` for `game`'s stage and characters on a background thread; `wake` is
    /// called when it's done.
    pub fn open(iso: PathBuf, game: &GameFrames, wake: impl Fn() + Send + 'static) -> Self {
        let game = game.clone();
        let (tx, rx) = crossbeam_channel::bounded(1);
        let path = iso.clone();
        let spawned = std::thread::Builder::new()
            .name("threed-load".into())
            .spawn(move || {
                let scene = load_all(&path, &game);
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
            effect_pending: Arc::default(),
            effects_shown: None,
            particles: Vec::new(),
            bones: Vec::new(),
            casters: Vec::new(),
            flash: None,
            trails: Vec::new(),
            show_items: true,
            show_hud: true,
            names: Vec::new(),
            items_shown: None,
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
            playing: Default::default(),
        }
    }

    /// Whether there is something to hear.
    pub fn has_sound(&self) -> bool {
        matches!(&self.load, Load::Ready(s) if s.sounds.is_some())
    }

    /// Play the match's sounds along with the player, which shows `now` (`None`: this view isn't
    /// seen). To be called with every picture.
    pub fn play_sounds(&mut self, now: Option<Shows>, sound: Sound) {
        if let Load::Ready(scene) = &self.load
            && let Some(sounds) = &scene.sounds
        {
            self.playing.follow(sounds, now, sound);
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

    /// Follow the side panel's "HUD" switch.
    pub fn set_show_hud(&mut self, on: bool) {
        self.show_hud = on;
    }

    /// Whether the view shows the game's own HUD when asked to.
    pub fn has_hud(&self) -> bool {
        matches!(&self.load, Load::Ready(s) if s.hud.is_some())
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
        // the fighters' colour animations, for their looks and the effects they start
        let items_old = self.items_shown != Some((frame, self.show_items));
        let colors =
            (self.shown != Some(frame) || items_old || self.effects_shown != Some(frame)).then(|| {
                let table = scene.effects.colors.as_ref();
                colors::run(
                    table,
                    &scene.fighters,
                    &scene.items,
                    game,
                    frame,
                    frame - effects::LOOKBACK,
                )
            });
        let colors = colors.unwrap_or_default();
        if self.shown != Some(frame) {
            self.shown = Some(frame);
            let table = scene.effects.colors.as_ref();
            let cam = follow::camera_at(&scene.camera(), game, i);
            let away = fighters::Away {
                star: scene.effects.star,
                screen: scene.effects.screen,
                before_camera: svr_render3d::camera::look_at(
                    cam.shown_eye(),
                    cam.shown_interest(),
                    glam::Vec3::Y,
                )
                .inverse(),
            };
            let mut posed = fighters::pose(
                &scene.fighters,
                game,
                i,
                frame,
                &colors,
                table,
                &away,
                &scene.winds,
            );
            // the game's shield models come with the effects; our bubble only without them
            if scene.effects.draws_shields() {
                posed.iter_mut().for_each(|l| l.shield = None);
            }
            self.bones = std::iter::zip(&scene.fighters, &posed)
                .filter_map(|(f, l)| Some((game.players.get(f.track)?.port, l.caster?.at)))
                .collect();
            let shown = posed.iter().enumerate();
            self.casters = shown.filter_map(|(k, l)| Some((k, l.caster?))).collect();
            let stage = scene.stage.pose(frame, &self.stage_events(&scene, game, frame));
            if let Ok(mut p) = self.pending.lock() {
                *p = Posed {
                    fighters: Some(posed),
                    stage: Some(stage),
                };
            }
        }
        if self.items_shown != Some((frame, self.show_items)) {
            self.items_shown = Some((frame, self.show_items));
            let posed = if self.show_items {
                items::pose(&scene.items, &scene.fighters, game, frame, &colors)
            } else {
                Vec::new()
            };
            if let Ok(mut p) = self.item_pending.lock() {
                *p = Some(posed);
            }
        }
        if self.effects_shown != Some(frame) {
            self.effects_shown = Some(frame);
            let shown = effects::pose(
                &scene.effects,
                &scene.items,
                &scene.fighters,
                game,
                frame,
                &colors,
            );
            self.particles = shown.particles;
            let lib = &scene.effects;
            let events = self.stage_events(&scene, game, frame);
            self.particles.resize_with(lib.banks.len(), Vec::new);
            for g in scene.stage.particles(frame, &events, &|id| lib.bank(id)) {
                if let Some(k) = lib.banks.iter().position(|b| b.holds(g.id)) {
                    self.particles[k].extend(g.particles);
                }
            }
            self.flash = colors::background(scene.effects.background.as_ref(), &colors, frame);
            self.trails = shown.trails;
            if let Ok(mut p) = self.effect_pending.lock() {
                *p = Some(shown.models);
            }
        }
        // the game's camera, its picture shown 4:3 as big as fits
        let [before, game_cam] = follow::cameras_at(&scene.camera(), game, i);
        let aim = |cam: &GameCamera| {
            let (fov_y, aspect) = projection_for(cam.fov, rect.width() / rect.height().max(1.0));
            let mut camera = Camera::looking(cam.shown_eye(), cam.shown_interest(), fov_y, &scene.bounds);
            camera.yaw += self.yaw;
            camera.pitch += self.pitch;
            camera.zoom(self.zoom);
            camera.fit_planes(&scene.bounds);
            (camera, aspect)
        };
        let (camera, aspect) = aim(&game_cam);
        let view_proj = camera.view_projection(aspect);
        let mirrored = (game.stage == 2)
            .then(|| shade::Mirrored::new(camera.eye(), camera.target, camera.projection(aspect)));
        let big_screen = scene.screen.as_ref().map(|s| {
            let seen = (view_proj, rect.width() / rect.height().max(1.0));
            s.view(&scene.stage.file.archive, game, frame, seen, &self.bones)
        });
        let aspect_shown = rect.width() / rect.height().max(1.0);
        let program = scene.hud.as_ref().filter(|_| self.show_hud);
        let hud = program.map(|h| {
            let (last, aspect) = aim(&before);
            let seen = hud::Seen {
                now: view_proj,
                last: last.view_projection(aspect),
                aspect: aspect_shown,
            };
            let view = h.view(&scene.fighters, game, frame, seen, &self.casters);
            (
                view,
                ThreeDSource::hud_sparks(&scene, h, game, frame, screen::fit(aspect_shown)),
            )
        });
        let lib = &scene.effects;
        let sprites = sprites(lib, &self.particles, camera.view(), view_proj);
        // cut-out ones are drawn before the others
        let (cut, clear): (Vec<_>, Vec<_>) = sprites.into_iter().partition(|s| s.edge);
        let lit = scene.stage.lighting(frame);
        let trails = self.trails.clone();

        let (gpu, pending) = (self.gpu.clone(), self.pending.clone());
        let item_pending = self.item_pending.clone();
        let effect_pending = self.effect_pending.clone();
        let shown = scene.clone();
        let cb = egui_glow::CallbackFn::new(move |info, painter| {
            let gl = painter.gl();
            cleanup::free(gl);
            let Ok(mut g) = gpu.lock() else { return };
            if g.stage.is_none() && g.failed.is_none() {
                upload(gl, &mut g, &scene);
            }
            let f = GlFrame {
                view_proj,
                view: camera.view(),
                height: info.viewport_in_pixels().height_px as f32,
            };
            let new = pending
                .lock()
                .map(|mut p| std::mem::take(&mut *p))
                .unwrap_or_default();
            let g = &mut *g;
            if let (Some(s), Some(p)) = (&mut g.stage, new.stage) {
                s.update_vertices(gl, &p.meshes);
                let mats: Vec<_> = p.meshes.iter().map(|m| m.material).collect();
                s.update_materials(&mats);
                s.set_visible(&p.visible);
            }
            if let Some(fg) = &mut g.fighters {
                fg.update(gl, new.fighters);
            }
            let new = item_pending.lock().ok().and_then(|mut p| p.take());
            g.items.update(gl, &scene.items, new);
            let new = effect_pending.lock().ok().and_then(|mut p| p.take());
            g.effects.update(gl, &scene.effects, new);

            // the game's order (`fn_800301D0`): the stage's layers 2 and 1, then 0 mixed with
            // the fighters and items pass by pass, then the effects, without fog
            let plain = Style::lit(&lit.actors);
            let shadows = match (&g.fighters, lit.shadow) {
                (Some(fg), Some((to, shade))) => g.shade.draw_shadows(gl, fg, to, shade, &plain),
                _ => Vec::new(),
            };
            if let Some(view) = &mirrored {
                g.shade.draw_mirror(gl, view, |f| {
                    // the simple stage, the fighters and items, then the effects without fog
                    let style = Style {
                        fog: lit.fog,
                        group: Some(MIRROR_LAYER),
                        ..Style::lit(&lit.stage)
                    };
                    for pass in [Pass::Opaque, Pass::Edge] {
                        if let Some(s) = &g.stage {
                            s.paint(gl, f, pass, &style);
                        }
                    }
                    let style = Style {
                        fog: lit.fog,
                        ..plain
                    };
                    for pass in Pass::ALL {
                        if let Some(fg) = &g.fighters {
                            fg.paint(gl, f, pass, &style);
                        }
                        g.items.paint(gl, f, pass, &style);
                    }
                    for pass in Pass::ALL {
                        g.effects.paint(gl, f, pass, &plain);
                    }
                    if let Some(p) = &g.particles {
                        p.paint(gl, f, &cut);
                        p.paint(gl, f, &clear);
                    }
                });
            }
            let shadows = g.shade.shadows(&shadows);
            let mirror = mirrored.as_ref().and_then(|v| g.shade.mirror(v));
            let draw = |screen: Option<svr_render3d_gl::Screen>| {
                svr_render3d_gl::clear(gl, lit.background);
                let stage = |layer: u8, passes: &[Pass]| {
                    let style = Style {
                        fog: lit.fog,
                        group: Some(layer),
                        shadows: &shadows,
                        mirror,
                        screen,
                        ..Style::lit(&lit.stage)
                    };
                    for &pass in passes {
                        if let Some(s) = &g.stage {
                            s.paint(gl, &f, pass, &style);
                        }
                    }
                };
                let actors = Style {
                    fog: lit.fog,
                    ..Style::lit(&lit.actors)
                };
                let actors = |pass| {
                    if let Some(fg) = &g.fighters {
                        fg.paint(gl, &f, pass, &actors);
                    }
                    g.items.paint(gl, &f, pass, &actors);
                };
                let sprites = |list: &[svr_render3d::particles::Sprite]| {
                    if let Some(p) = &g.particles {
                        p.paint(gl, &f, list);
                    }
                };
                stage(2, &Pass::ALL);
                stage(1, &Pass::ALL);
                stage(0, &[Pass::Opaque, Pass::Edge]);
                actors(Pass::Opaque);
                actors(Pass::Edge);
                stage(0, &[Pass::Clear]);
                actors(Pass::Clear);
                sprites(&trails);
                let style = Style::lit(&lit.actors);
                g.effects.paint(gl, &f, Pass::Opaque, &style);
                g.effects.paint(gl, &f, Pass::Edge, &style);
                sprites(&cut);
                g.effects.paint(gl, &f, Pass::Clear, &style);
                sprites(&clear);
            };
            match &big_screen {
                None => draw(None),
                Some(view) => {
                    let v = info.viewport_in_pixels();
                    let viewport = [v.left_px, v.from_bottom_px, v.width_px, v.height_px];
                    g.screen.prepare(gl, view, viewport, draw);
                    draw(g.screen.screen(view));
                    g.screen.keep(gl, view, viewport);
                }
            }
            if let (Some(program), Some((view, sparks))) = (&scene.hud, &hud) {
                let particles = &g.particles;
                let lit = Style::lit(&lit.actors);
                g.hud
                    .draw(gl, program, view, (g.fighters.as_ref(), &lit), f.height, |f| {
                        if let Some(p) = particles {
                            p.paint(gl, f, sparks);
                        }
                    });
            }
        });
        ui.painter().add(egui::PaintCallback {
            rect,
            callback: Arc::new(cb),
        });
        if let Some(c) = self.flash {
            let [r, g, b, a] = c.map(|v| (v * 255.0).round() as u8);
            let color = egui::Color32::from_rgba_unmultiplied(r, g, b, a);
            ui.painter().rect_filled(rect, 0.0, color);
        }
        if let Some(h) = shown.hud.as_ref().filter(|_| self.show_hud) {
            h.write_names(&painter, rect, &mut self.names);
        }
    }

    /// What bursts out of the stock icons lost lately.
    fn hud_sparks(
        scene: &Scene,
        hud: &hud::Program,
        game: &GameFrames,
        frame: Frame,
        fit: [f32; 2],
    ) -> Vec<svr_render3d::particles::Sprite> {
        use svr_render3d::hud::{LOST_SPARKS, view};
        let lib = &scene.effects;
        let mut particles = Vec::new();
        for (at, age) in hud.sparks(game, frame) {
            let run = effects::Run::of(LOST_SPARKS, svr_render3d::particles::Put::At(at));
            let seed = u64::from((frame - age).unsigned_abs());
            effects::particles(lib, &run, seed, age, &mut particles);
        }
        let (view, view_proj) = view(fit);
        sprites(lib, &particles, view, view_proj)
    }
}

impl ThreeDSource {
    /// What the replay recorded about the stage at `frame`: Fountain of Dreams' platform heights
    /// (their heights at the start of a match until the first event), Dream Land's winds (replays
    /// from before Slippi 3.18 record neither) and Pokémon Stadium's transformations.
    /// Battlefield's changes of background and what flies past in Dream Land aren't recorded (see
    /// [`changes_for`], [`fliers_for`]).
    fn stage_events(&self, scene: &Scene, game: &GameFrames, frame: Frame) -> StageEvents {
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
            28 => StageEvents {
                whispy: e
                    .whispy
                    .iter()
                    .filter(|w| w.direction != 0)
                    .map(|w| (w.direction, w.frame))
                    .collect(),
                fliers: fliers_for(&scene.stage.file, game.last.unsigned_abs(), game.last),
                ..StageEvents::default()
            },
            31 => StageEvents {
                backgrounds: changes_for(&scene.stage.file, game.last.unsigned_abs(), game.last),
                ..StageEvents::default()
            },
            3 => {
                let events = screen::events(game);
                StageEvents {
                    stadium: (!events.is_empty()).then(|| svr_render3d::stadium::fields_at(&events, frame)),
                    screen: scene.screen.as_ref().map(|s| s.at(frame)).unwrap_or_default(),
                    stadium_moves: svr_render3d::stadium::moves(&events, game.last),
                    ..StageEvents::default()
                }
            }
            _ => StageEvents::default(),
        }
    }
}

/// The particles of each bank of `lib` as `view_proj` sees them, in the order they are drawn.
fn sprites(
    lib: &effects::EffectLibrary,
    particles: &[Vec<svr_render3d::particles::sim::Particle>],
    view: glam::Mat4,
    view_proj: glam::Mat4,
) -> Vec<svr_render3d::particles::Sprite> {
    let mut sprites = Vec::new();
    for (k, particles) in particles.iter().enumerate() {
        let (Some(bank), Some(&base)) = (lib.banks.get(k), lib.image_base.get(k)) else {
            continue;
        };
        let mut s = svr_render3d::particles::sprites(particles, bank, view, view_proj);
        for sp in &mut s {
            sp.image = sp.image.map(|i| i + base);
        }
        sprites.extend(s);
    }
    sprites.sort_by_key(|s| s.order);
    sprites
}

/// Make the GL objects for `scene` (on the GL thread).
fn upload(gl: &eframe::glow::Context, g: &mut Gpu, scene: &Scene) {
    let made = (|| -> Result<(), String> {
        let start = &scene.stage_start;
        let mut stage = StageRenderer::new(gl, &start.meshes, &scene.stage.textures.images)?;
        stage.set_visible(&start.visible);
        stage.set_groups(&start.layer);
        g.stage = Some(stage);
        g.fighters = Some(fighters::FighterGpu::new(gl, &scene.fighters)?);
        {
            // (no particles is not a reason to show no 3D view)
            match svr_render3d_gl::ParticleRenderer::new(gl, &scene.effects.images) {
                Ok(p) => g.particles = Some(p),
                Err(e) => eprintln!("3D view: can't draw particles: {e}"),
            }
        }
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
        assert!(!s.stage_start.meshes.is_empty());
    }

    /// The game's colour animations on the FD fixture (checked against Dolphin frame dumps):
    /// the Falcon Punch's fire flash on Jigglypuff, the knee's electric one, and Captain Falcon's
    /// own flicker while he winds up. Skipped (passes) without `SVR_MELEE_ISO`.
    #[test]
    fn colour_animations_on_a_fixture_when_available() {
        let Some(iso) = svr_render3d::iso::env_iso() else {
            return;
        };
        let p =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/ko-fd-puff-falcon-v3.20.slp");
        let l = super::super::twod::load(&p).unwrap();
        let cast: Cast = fighters::cast(&l.game);
        let mut s = load(Path::new(&iso), l.game.stage, &cast).unwrap();
        let codes: Vec<&str> = s.fighters.iter().map(|f| f.assets.code.as_str()).collect();
        s.effects = effects::load(Path::new(&iso), &codes, &[], &s.items);
        let table = s.effects.colors.as_ref();
        assert!(table.is_some());
        let at = |frame: Frame, track: usize| {
            let k = s.fighters.iter().position(|f| f.track == track).unwrap();
            colors::run(table, &s.fighters, &s.items, &l.game, frame, frame)[k].look
        };
        // Falcon Punch (hit on 4044, strongest level): yellow, orange, none, yellow
        let yellow = |frame| at(frame, 0).color.map(|c| c[1] > 0.6);
        let fire: Vec<_> = (4044..=4047).map(yellow).collect();
        assert_eq!(fire, [Some(true), Some(false), None, Some(true)]);
        // the knee (hit on 5672): blue and white, every other frame
        let red = |frame| at(frame, 0).color.map(|c| (c[0] * 255.0).round() as u8);
        let knee: Vec<_> = (5672..=5675).map(red).collect();
        assert_eq!(knee, [Some(0), Some(255), Some(0), Some(255)]);
        // Captain Falcon winding up (entered on 3993 by input: no step that frame), lit, then
        // yellow from 4024
        assert!(at(4010, 1).light.is_some_and(|l| l.on_top));
        assert_eq!(at(4024, 1).color.map(|c| c[1] > 0.6), Some(true));
        assert_eq!(at(4026, 1).color, None);
    }
}
