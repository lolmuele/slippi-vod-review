//! Dev example: a stage (or, with `--model`, a fighter model file such as `PlFxNr.dat`) from the
//! disc in its bind pose, in an eframe window, drawn
//! by `StageRenderer` inside an `egui::PaintCallback` with our own framing camera. Drag to turn,
//! scroll to zoom.
//!
//! `SVR_MELEE_ISO=<image.iso> cargo run -p svr-render3d-gl --example stage_view -- [GrIz.dat]
//!  [--model] [--all-meshes] [--parts 1,2,3] [--yaw <radians>] [--screenshot <out.ppm>]`
//!
//! A model shows the meshes its data file (`PlFx.dat` for `PlFxNr.dat`) shows by default;
//! `--all-meshes` draws every one.
//!
//! `--screenshot` saves the window a moment after the first frame and exits. Never save it in the
//! repository: it shows game data.

use eframe::egui;
use eframe::egui_glow;
use glam::Vec3;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use svr_render3d::camera::{Bounds, Camera};
use svr_render3d::fighter::{FighterData, FighterModel};
use svr_render3d::iso::GameFiles;
use svr_render3d::model::{Textures, WorldMesh};
use svr_render3d::stage::StageFile;
use svr_render3d_gl::{Frame, StageRenderer};

struct Args {
    file: String,
    parts: Option<Vec<usize>>,
    model: bool,
    all_meshes: bool,
    yaw: f32,
    screenshot: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        file: "GrIz.dat".into(),
        parts: None,
        model: false,
        all_meshes: false,
        yaw: 0.0,
        screenshot: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--parts" => {
                let v = it.next().ok_or("--parts needs a list")?;
                a.parts = Some(
                    v.split(',')
                        .map(|s| s.trim().parse().map_err(|_| format!("bad part {s:?}")))
                        .collect::<Result<_, _>>()?,
                );
            }
            "--model" => a.model = true,
            "--all-meshes" => a.all_meshes = true,
            "--yaw" => {
                a.yaw = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--yaw needs radians")?
            }
            "--screenshot" => a.screenshot = Some(it.next().ok_or("--screenshot needs a path")?.into()),
            f if !f.starts_with("--") => a.file = f.to_owned(),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(a)
}

struct App {
    renderer: Arc<Mutex<Option<StageRenderer>>>,
    camera: Camera,
    focus: Bounds,
    scene: Bounds,
    framed_for: Option<f32>,
    yaw: f32,
    title: String,
    screenshot: Option<PathBuf>,
    started: Instant,
    requested: bool,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let resp = ui.allocate_rect(rect, egui::Sense::drag());
                let aspect = rect.width() / rect.height().max(1.0);
                if self.framed_for != Some(aspect) {
                    self.camera = Camera::framing(&self.focus, &self.scene, aspect);
                    self.camera.yaw = self.yaw;
                    self.camera.fit_planes(&self.scene);
                    self.framed_for = Some(aspect);
                }
                let d = resp.drag_delta();
                if d != egui::Vec2::ZERO {
                    self.camera.orbit(d.x * 0.01, d.y * 0.01);
                    self.camera.fit_planes(&self.scene);
                }
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                if scroll != 0.0 {
                    self.camera.zoom((-scroll * 0.002).exp());
                    self.camera.fit_planes(&self.scene);
                }
                let frame = Frame {
                    view_proj: self.camera.view_projection(aspect),
                    light: Vec3::new(0.3, 0.7, 0.6),
                    clear: Some([0.08, 0.09, 0.12, 1.0]),
                };
                let renderer = self.renderer.clone();
                let cb = egui_glow::CallbackFn::new(move |_info, painter| {
                    if let Ok(r) = renderer.lock()
                        && let Some(r) = r.as_ref()
                    {
                        r.paint(painter.gl(), &frame);
                    }
                });
                ui.painter().add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(cb),
                });
                ui.painter().text(
                    rect.left_top() + egui::vec2(8.0, 8.0),
                    egui::Align2::LEFT_TOP,
                    &self.title,
                    egui::FontId::proportional(14.0),
                    egui::Color32::WHITE,
                );
            });
        if let Some(path) = self.screenshot.clone()
            && !self.requested
            && self.started.elapsed() > Duration::from_millis(800)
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
            // (a window nobody looks at, as under a virtual compositor, is otherwise drawn once)
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let (Some(gl), Ok(mut r)) = (gl, self.renderer.lock())
            && let Some(mut r) = r.take()
        {
            r.destroy(gl);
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
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let Some(mut files) = GameFiles::from_env() else {
        eprintln!("set SVR_MELEE_ISO to your Melee NTSC 1.02 disc image");
        return ExitCode::FAILURE;
    };
    let loaded = if args.model {
        // the meshes shown by default, from the fighter's data file (`PlFxNr.dat` -> `PlFx.dat`)
        let hidden = match args.file.get(..4).map(|f| format!("{f}.dat")) {
            Some(data) if !args.all_meshes => match FighterData::load(&mut files, &data)
                .map_err(|e| e.to_string())
                .and_then(|d| d.visibility(0).map_err(|e| e.to_string()))
            {
                Ok(v) => v.map(|v| v.hidden()).unwrap_or_default(),
                Err(e) => {
                    eprintln!("{e}: drawing every mesh");
                    Default::default()
                }
            },
            _ => Default::default(),
        };
        FighterModel::load(&mut files, &args.file)
            .map_err(|e| e.to_string())
            .and_then(|m| {
                m.bind_meshes(glam::Mat4::IDENTITY, &hidden)
                    .map_err(|e| e.to_string())
            })
            .map(|(m, t)| (m.into_iter().map(|m| (0, m)).collect(), t))
    } else {
        StageFile::load(&mut files, &args.file)
            .map_err(|e| e.to_string())
            .and_then(|s| s.bind_meshes().map_err(|e| e.to_string()))
    };
    let (meshes, textures): (Vec<WorldMesh>, Textures) = match loaded {
        Ok((m, t)) => (
            m.into_iter()
                .filter(|(p, _)| args.parts.as_ref().is_none_or(|ps| ps.contains(p)))
                .map(|(_, m)| m)
                .collect(),
            t,
        ),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let all: Vec<f32> = meshes.iter().flat_map(|m| m.pos.iter().copied()).collect();
    // (a fighter is framed whole; a stage by its own pieces, not its backdrop)
    let focus = if args.model {
        Bounds::of_points(&all)
    } else {
        Bounds::focus(meshes.iter().map(|m| &m.pos[..]))
    };
    let (Some(scene), Some(focus)) = (Bounds::of_points(&all), focus) else {
        eprintln!("{}: nothing to draw", args.file);
        return ExitCode::FAILURE;
    };
    let tris: usize = meshes.iter().map(|m| m.indices.len() / 3).sum();
    let title = format!(
        "{} · {} meshes · {tris} triangles · bind pose",
        args.file,
        meshes.len()
    );
    println!("{title}; scene {scene:?}; focus {focus:?}");
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        viewport: egui::ViewportBuilder::default()
            .with_title("svr-render3d stage view")
            .with_inner_size([1280.0, 720.0]),
        ..Default::default()
    };
    let screenshot = args.screenshot.clone();
    let yaw = args.yaw;
    let result = eframe::run_native(
        "svr-render3d stage view",
        options,
        Box::new(move |cc| {
            let gl = cc.gl.as_ref().ok_or("no OpenGL context")?;
            let r = StageRenderer::new(gl, &meshes, &textures.images)?;
            println!(
                "uploaded {} meshes, {} textures",
                r.mesh_count(),
                r.texture_count()
            );
            Ok(Box::new(App {
                renderer: Arc::new(Mutex::new(Some(r))),
                camera: Camera::framing(&focus, &scene, 16.0 / 9.0),
                focus,
                scene,
                framed_for: None,
                yaw,
                title,
                screenshot,
                started: Instant::now(),
                requested: false,
            }))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
