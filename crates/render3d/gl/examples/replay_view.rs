//! Dev example: a replay in 3D. The stage and every character from the user's disc, each posed
//! per frame from the replay's position, facing, action state and state age (action state →
//! animation from the game's tables, see `svr_render3d::actions`). Play/pause and a frame slider; drag to turn,
//! scroll to zoom. The replay is read only through `svr-replay`.
//!
//! `SVR_MELEE_ISO=<image.iso> cargo run -p svr-render3d-gl --example replay_view -- <replay.slp>
//!  [--frame <n>] [--pause] [--yaw <radians>] [--delay <ms>] [--screenshot <out.ppm>]`
//!
//! The replay can also come from `SVR_REPLAY`. `--screenshot` saves the window `--delay` ms
//! (default 1500) after the start and exits; never save it in the repository (it shows game data).
//! States without an animation fall back to the Wait state's (the Fall state's in the air) and
//! are printed once. The camera follows the fighters (their box over the last 20 frames).

use eframe::egui;
use eframe::egui_glow;
use glam::{Mat4, Vec3};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use svr_render3d::actions::action_name;
use svr_render3d::camera::{Bounds, Camera, follow};
use svr_render3d::fighter::{FighterAssets, NANA, character_code};
use svr_render3d::iso::GameFiles;
use svr_render3d::material::Lighting;
use svr_render3d::model::WorldMesh;
use svr_render3d::stage::{StageFile, stage_file};
use svr_render3d_gl::{Frame, StageRenderer, Style};
use svr_replay::peppi::frame::immutable::Data;

/// One character on one frame.
#[derive(Clone, Copy, Debug, Default)]
struct State {
    present: bool,
    x: f32,
    y: f32,
    facing: f32,
    state: u16,
    age: f32,
    airborne: bool,
}

/// Every frame of one character.
struct Track {
    label: String,
    assets: FighterAssets,
    states: Vec<State>,
}

macro_rules! at {
    ($col:expr, $row:expr) => {
        $col.values().get($row).copied()
    };
}
macro_rules! opt_at {
    ($col:expr, $row:expr) => {
        $col.as_ref().and_then(|c| c.values().get($row).copied())
    };
}

fn read_state(d: &Data, row: usize) -> State {
    let valid = d.validity.as_ref().is_none_or(|b| b.get_bit(row))
        && d.post.validity.as_ref().is_none_or(|b| b.get_bit(row));
    if !valid {
        return State::default();
    }
    let p = &d.post;
    State {
        present: true,
        x: at!(p.position.x, row).unwrap_or_default(),
        y: at!(p.position.y, row).unwrap_or_default(),
        facing: if at!(p.direction, row).unwrap_or_default() < 0.0 {
            -1.0
        } else {
            1.0
        },
        state: at!(p.state, row).unwrap_or_default(),
        age: opt_at!(p.state_age, row).unwrap_or_default(),
        airborne: opt_at!(p.airborne, row).is_some_and(|v| v != 0),
    }
}

struct Args {
    replay: PathBuf,
    frame: Option<i32>,
    pause: bool,
    yaw: f32,
    delay_ms: u64,
    screenshot: Option<PathBuf>,
}

fn num<T: std::str::FromStr>(v: Option<String>, what: &str) -> Result<T, String> {
    v.and_then(|v| v.parse().ok())
        .ok_or(format!("{what} needs a number"))
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        replay: std::env::var_os("SVR_REPLAY")
            .map(PathBuf::from)
            .unwrap_or_default(),
        frame: None,
        pause: false,
        yaw: 0.0,
        delay_ms: 1500,
        screenshot: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--frame" => a.frame = Some(num(it.next(), "--frame")?),
            "--pause" => a.pause = true,
            "--yaw" => a.yaw = num(it.next(), "--yaw")?,
            "--delay" => a.delay_ms = num(it.next(), "--delay")?,
            "--screenshot" => a.screenshot = Some(it.next().ok_or("--screenshot needs a path")?.into()),
            f if !f.starts_with("--") => a.replay = f.into(),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if a.replay.as_os_str().is_empty() {
        return Err("give a replay (.slp) as an argument or in SVR_REPLAY".into());
    }
    Ok(a)
}

/// A fighter's placement: at (x, y), turned to face right (+x) or left, at its model scale (the
/// assets apply that).
fn place(s: &State) -> Mat4 {
    Mat4::from_translation(Vec3::new(s.x, s.y, 0.0))
        * Mat4::from_rotation_y(s.facing * std::f32::consts::FRAC_PI_2)
}

type Pending = Arc<Mutex<Vec<Option<Vec<WorldMesh>>>>>;

struct App {
    stage: Arc<Mutex<Option<StageRenderer>>>,
    fighters: Arc<Mutex<Vec<StageRenderer>>>,
    pending: Pending,
    tracks: Vec<Track>,
    first: i32,
    last: i32,
    frame: i32,
    playing: bool,
    clock: f32,
    shown: Option<i32>,
    scene: Bounds,
    /// The user's turn, tilt and zoom on top of the follow camera.
    yaw: f32,
    pitch: f32,
    zoom: f32,
    unmatched: HashSet<(String, u16)>,
    status: String,
    screenshot: Option<PathBuf>,
    delay_ms: u64,
    started: Instant,
    requested: bool,
}

impl App {
    /// Pose every character for the current frame and hand the meshes to the paint callback.
    fn pose(&mut self) {
        if self.shown == Some(self.frame) {
            return;
        }
        self.shown = Some(self.frame);
        let i = usize::try_from(self.frame - self.first).unwrap_or(0);
        let mut status = Vec::new();
        let mut out = Vec::with_capacity(self.tracks.len());
        for t in &self.tracks {
            let Some(s) = t.states.get(i).filter(|s| s.present) else {
                out.push(Some(Vec::new()));
                continue;
            };
            let p = t.assets.pose(s.state, s.age, s.airborne, place(s));
            let name = action_name(s.state).map_or_else(|| format!("special {}", s.state), str::to_owned);
            if !p.matched && self.unmatched.insert((t.assets.code.clone(), s.state)) {
                println!(
                    "{}: action state {} ({name}) has no animation; using {:?}",
                    t.label,
                    s.state,
                    p.animation.as_ref().map(|a| &a.0)
                );
            }
            let anim = p
                .animation
                .as_ref()
                .map_or("bind pose".to_owned(), |(n, f)| format!("{n} {f:.0}"));
            status.push(format!("{}: {name} -> {anim}", t.label));
            out.push(Some(p.meshes));
        }
        self.status = status.join("   ");
        if let Ok(mut p) = self.pending.lock() {
            *p = out;
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.playing {
            self.clock += ui.input(|i| i.stable_dt).min(0.1) * 60.0;
            while self.clock >= 1.0 {
                self.clock -= 1.0;
                self.frame = if self.frame >= self.last {
                    self.first
                } else {
                    self.frame + 1
                };
            }
            ctx.request_repaint();
        }
        egui::Panel::bottom("controls").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button(if self.playing { "Pause" } else { "Play" }).clicked() {
                    self.playing = !self.playing;
                }
                ui.spacing_mut().slider_width = (ui.available_width() - 120.0).max(100.0);
                ui.add(egui::Slider::new(&mut self.frame, self.first..=self.last).text("frame"));
            });
        });
        self.pose();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let resp = ui.allocate_rect(rect, egui::Sense::drag());
                let aspect = rect.width() / rect.height().max(1.0);
                let d = resp.drag_delta();
                self.yaw -= d.x * 0.01;
                self.pitch = (self.pitch + d.y * 0.01).clamp(-1.4, 1.4);
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                self.zoom = (self.zoom * (-scroll * 0.002).exp()).clamp(0.05, 20.0);
                let i = usize::try_from(self.frame - self.first).unwrap_or(0);
                let window: Vec<Vec<[f32; 2]>> = (i.saturating_sub(19)..=i)
                    .map(|k| {
                        self.tracks
                            .iter()
                            .filter_map(|t| t.states.get(k).filter(|s| s.present).map(|s| [s.x, s.y]))
                            .collect()
                    })
                    .collect();
                let focus = follow(window.iter().map(Vec::as_slice)).unwrap_or(self.scene);
                let mut camera = Camera::framing(&focus, &self.scene, aspect);
                camera.yaw = self.yaw;
                camera.pitch += self.pitch;
                camera.zoom(self.zoom);
                camera.fit_planes(&self.scene);
                let (view_proj, view) = (camera.view_projection(aspect), camera.view());
                let (stage, fighters, pending) =
                    (self.stage.clone(), self.fighters.clone(), self.pending.clone());
                let cb = egui_glow::CallbackFn::new(move |_info, painter| {
                    let gl = painter.gl();
                    let frame = Frame {
                        view_proj,
                        view,
                        height: 480.0,
                    };
                    let lighting = Lighting::default();
                    let style = Style::lit(&lighting);
                    svr_render3d_gl::clear(gl, [0.08, 0.09, 0.12]);
                    if let Ok(s) = stage.lock()
                        && let Some(s) = s.as_ref()
                    {
                        s.paint_all(gl, &frame, &style);
                    }
                    let Ok(mut fs) = fighters.lock() else { return };
                    let mut new = pending
                        .lock()
                        .map(|mut p| std::mem::take(&mut *p))
                        .unwrap_or_default();
                    for (i, r) in fs.iter_mut().enumerate() {
                        match new.get_mut(i).and_then(Option::take) {
                            // not in the game on this frame
                            Some(m) if m.is_empty() => continue,
                            Some(m) => r.update_vertices(gl, &m),
                            None => {}
                        }
                        r.paint_all(gl, &frame, &style);
                    }
                });
                ui.painter().add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(cb),
                });
                ui.painter().text(
                    rect.left_top() + egui::vec2(8.0, 8.0),
                    egui::Align2::LEFT_TOP,
                    format!("frame {}   {}", self.frame, self.status),
                    egui::FontId::proportional(14.0),
                    egui::Color32::WHITE,
                );
            });
        if let Some(path) = self.screenshot.clone()
            && !self.requested
            && self.started.elapsed() > Duration::from_millis(self.delay_ms)
        {
            self.requested = true;
            let close = ctx.clone();
            let cb = egui::ScreenshotCallback::new(move |image| {
                match write_ppm(&path, &image) {
                    Ok(()) => println!("screenshot saved to {}", path.display()),
                    Err(e) => eprintln!("couldn't save the screenshot: {e}"),
                }
                close.send_viewport_cmd(egui::ViewportCommand::Close);
                close.request_repaint();
            });
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(cb));
        }
        if self.screenshot.is_some() {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        let Some(gl) = gl else { return };
        if let Ok(mut s) = self.stage.lock()
            && let Some(mut s) = s.take()
        {
            s.destroy(gl);
        }
        if let Ok(mut fs) = self.fighters.lock() {
            for mut f in fs.drain(..) {
                f.destroy(gl);
            }
        }
    }
}

fn write_ppm(path: &Path, image: &egui::ColorImage) -> std::io::Result<()> {
    let [w, h] = image.resolution();
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in image.pixels() {
        out.extend_from_slice(&[px.r(), px.g(), px.b()]);
    }
    std::fs::write(path, out)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args = parse_args()?;
    let mut files = GameFiles::from_env().ok_or("set SVR_MELEE_ISO to your Melee NTSC 1.02 disc image")?;
    let replay =
        svr_replay::read_frames(&args.replay).map_err(|e| format!("{}: {e}", args.replay.display()))?;
    let (Some(first), Some(last)) = (replay.first_frame(), replay.last_frame()) else {
        return Err("the replay has no frames".into());
    };
    let start = &replay.summary.start;
    let stage_name = stage_file(start.stage).ok_or(format!("stage {} isn't drawn in 3D yet", start.stage))?;
    let stage = StageFile::load(&mut files, stage_name).map_err(|e| e.to_string())?;
    let (stage_meshes, stage_tex) = stage.bind_meshes().map_err(|e| e.to_string())?;
    let stage_meshes: Vec<WorldMesh> = stage_meshes.into_iter().map(|(_, m)| m).collect();

    // every port's character, then the Ice Climbers' follower
    let mut tracks = Vec::new();
    let cols = &replay.frames;
    for pd in &cols.ports {
        let port = pd.port as u8;
        let Some(sp) = start.players.iter().find(|p| p.port as u8 == port) else {
            continue;
        };
        let code = character_code(sp.character).ok_or(format!(
            "P{}: unknown character {}",
            port + 1,
            sp.character
        ))?;
        let mut sides: Vec<(&str, Option<&Data>, String)> =
            vec![(code, Some(&pd.leader), format!("P{}", port + 1))];
        if code == "Pp" {
            sides.push((NANA, pd.follower.as_ref(), format!("P{} Nana", port + 1)));
        }
        for (code, data, label) in sides {
            let Some(data) = data else { continue };
            let assets =
                FighterAssets::load_costume(&mut files, code, sp.costume).map_err(|e| e.to_string())?;
            let states = (first..=last)
                .map(|f| replay.row(f).map(|r| read_state(data, r)).unwrap_or_default())
                .collect();
            println!(
                "{label}: Pl{code} costume {}, {} animations",
                sp.costume,
                assets.anims.animations.len()
            );
            tracks.push(Track {
                label,
                assets,
                states,
            });
        }
    }
    let frame = args.frame.unwrap_or(first).clamp(first, last);
    let all: Vec<f32> = stage_meshes.iter().flat_map(|m| m.pos.iter().copied()).collect();
    let Some(scene) = Bounds::of_points(&all) else {
        return Err("the stage has nothing to draw".into());
    };
    println!("{}: {stage_name}, frames {first}..{last}", args.replay.display());

    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        viewport: egui::ViewportBuilder::default()
            .with_title("svr-render3d replay view")
            .with_inner_size([1280.0, 720.0]),
        ..Default::default()
    };
    let mut renderers = Vec::new();
    let screenshot = args.screenshot.clone();
    let (pause, yaw, delay_ms) = (args.pause, args.yaw, args.delay_ms);
    let made = eframe::run_native(
        "svr-render3d replay view",
        options,
        Box::new(move |cc| {
            let gl = cc.gl.as_ref().ok_or("no OpenGL context")?;
            let stage_r = StageRenderer::new(gl, &stage_meshes, &stage_tex.images)?;
            // each fighter's first meshes (a renderer keeps its layout; later frames move vertices)
            let rest = State {
                facing: 1.0,
                ..State::default()
            };
            for t in &tracks {
                let p = t.assets.pose(14, 0.0, false, place(&rest));
                let mut r = StageRenderer::new(gl, &p.meshes, &t.assets.textures.images)?;
                r.set_visible(&p.visible);
                renderers.push(r);
            }
            Ok(Box::new(App {
                stage: Arc::new(Mutex::new(Some(stage_r))),
                fighters: Arc::new(Mutex::new(renderers)),
                pending: Arc::new(Mutex::new(Vec::new())),
                tracks,
                first,
                last,
                frame,
                playing: !pause,
                clock: 0.0,
                shown: None,
                scene,
                yaw,
                pitch: 0.0,
                zoom: 1.0,
                unmatched: HashSet::new(),
                status: String::new(),
                screenshot,
                delay_ms,
                started: Instant::now(),
                requested: false,
            }))
        }),
    );
    made.map_err(|e| e.to_string())
}
