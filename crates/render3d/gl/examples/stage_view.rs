//! Dev example: a stage (or, with `--model`, a fighter model file such as `PlFxNr.dat`) from the
//! disc in its bind pose, in an eframe window, drawn
//! by `StageRenderer` inside an `egui::PaintCallback` with our own framing camera. Drag to turn,
//! scroll to zoom.
//!
//! `SVR_MELEE_ISO=<image.iso> cargo run -p svr-render3d-gl --example stage_view -- [GrIz.dat]
//!  [--model] [--all-meshes] [--anim <name>] [--parts 1,2,3] [--yaw <radians>] [--frame <n>]
//!  [--screenshot <out.ppm>]`
//!
//! `--frame` draws a stage as `StageScene` poses it at that replay frame (animations, materials,
//! lights and fog), not in its bind pose.
//!
//! A model shows the meshes its data file (`PlFx.dat` for `PlFxNr.dat`) shows by default;
//! `--all-meshes` draws every one. `--anim Wait1` plays that animation from the fighter's
//! animation file (`PlFxAJ.dat`) in a loop at 60 frames a second (implies `--model`).
//!
//! `--stadium <type>[:<scale>]` (with `--frame`, `GrPs.dat`) loads Pokémon Stadium's transformation
//! fields and shows the field of that event type (5 normal), its heights times `scale`.
//!
//! `--screenshot` saves the window `--delay` ms (default 800) after the start and exits. Never save it in the
//! repository: it shows game data.

use eframe::egui;
use eframe::egui_glow;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use svr_render3d::anim::{AnimationFile, FigaTree};
use svr_render3d::camera::{Bounds, Camera};
use svr_render3d::fighter::{FighterData, FighterModel, starting_parts};
use svr_render3d::iso::GameFiles;
use svr_render3d::material::Lighting;
use svr_render3d::model::PreparedModel;
use svr_render3d::model::{Textures, WorldMesh};
use svr_render3d::stage::StageFile;
use svr_render3d::stage_scene::{StageEvents, StageScene};
use svr_render3d_gl::{Frame, StageRenderer, Style};

struct Args {
    file: String,
    parts: Option<Vec<usize>>,
    model: bool,
    all_meshes: bool,
    anim: Option<String>,
    yaw: f32,
    screenshot: Option<PathBuf>,
    delay_ms: u64,
    frame: Option<i32>,
    stadium: Option<svr_render3d::stadium::Fields>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        file: "GrIz.dat".into(),
        parts: None,
        model: false,
        all_meshes: false,
        anim: None,
        yaw: 0.0,
        screenshot: None,
        delay_ms: 800,
        frame: None,
        stadium: None,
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
            "--anim" => {
                a.anim = Some(it.next().ok_or("--anim needs an animation name")?);
                a.model = true;
            }
            "--yaw" => {
                a.yaw = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--yaw needs radians")?
            }
            "--delay" => {
                a.delay_ms = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--delay needs milliseconds")?
            }
            "--frame" => {
                a.frame = Some(
                    it.next()
                        .and_then(|v| v.parse().ok())
                        .ok_or("--frame needs a frame index")?,
                )
            }
            "--stadium" => {
                let v = it.next().unwrap_or_default();
                let (k, d) = v.split_once(':').unwrap_or((&v, "1"));
                a.stadium = Some(svr_render3d::stadium::Fields {
                    up: svr_render3d::stadium::Field {
                        kind: k.parse().map_err(|_| "--stadium needs an event type")?,
                        scale: d.parse().map_err(|_| "--stadium's scale isn't a number")?,
                        lift: 0.0,
                        born: svr_render3d::stage_scene::FIRST_FRAME,
                    },
                    old: None,
                });
            }
            "--screenshot" => a.screenshot = Some(it.next().ok_or("--screenshot needs a path")?.into()),
            f if !f.starts_with("--") => a.file = f.to_owned(),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(a)
}

/// A fighter playing one animation.
struct Animated {
    model: FighterModel,
    prepared: PreparedModel,
    anim: FigaTree,
    name: String,
}

struct App {
    renderer: Arc<Mutex<Option<StageRenderer>>>,
    animated: Option<Animated>,
    lighting: Lighting,
    /// New vertices for the renderer, handed over to the paint callback.
    pending: Arc<Mutex<Option<Vec<WorldMesh>>>>,
    camera: Camera,
    focus: Bounds,
    scene: Bounds,
    framed_for: Option<f32>,
    yaw: f32,
    title: String,
    screenshot: Option<PathBuf>,
    delay_ms: u64,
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
                    view: self.camera.view(),
                    height: 480.0,
                };
                let mut label = self.title.clone();
                if let Some(a) = &self.animated {
                    let len = a.anim.frame_count.max(1.0);
                    let f = (self.started.elapsed().as_secs_f32() * 60.0) % len;
                    let f = f.floor();
                    let srt = a.anim.pose(&a.model.tree, f);
                    let meshes = a.model.posed(&a.prepared, &srt, glam::Mat4::IDENTITY);
                    if let Ok(mut p) = self.pending.lock() {
                        *p = Some(meshes);
                    }
                    label = format!("{label} · {} frame {f} of {len}", a.name);
                    ctx.request_repaint();
                }
                let renderer = self.renderer.clone();
                let pending = self.pending.clone();
                let lighting = self.lighting.clone();
                let cb = egui_glow::CallbackFn::new(move |_info, painter| {
                    if let Ok(mut r) = renderer.lock()
                        && let Some(r) = r.as_mut()
                    {
                        if let Some(m) = pending.lock().ok().and_then(|mut p| p.take()) {
                            r.update_vertices(painter.gl(), &m);
                        }
                        svr_render3d_gl::clear(painter.gl(), [0.08, 0.09, 0.12]);
                        r.paint_all(painter.gl(), &frame, &Style::lit(&lighting));
                    }
                });
                ui.painter().add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(cb),
                });
                ui.painter().text(
                    rect.left_top() + egui::vec2(8.0, 8.0),
                    egui::Align2::LEFT_TOP,
                    &label,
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
    let mut animated = None;
    let mut posed = None;
    let loaded = if let (Some(frame), false) = (args.frame, args.model) {
        StageFile::load(&mut files, &args.file)
            .map_err(|e| e.to_string())
            .and_then(|s| match args.stadium {
                None => StageScene::new(s).map_err(|e| e.to_string()),
                Some(_) => {
                    let mut forms = Vec::new();
                    for k in [3, 4, 6, 9] {
                        let name = svr_render3d::stadium::form_file(k).unwrap_or_default();
                        forms.push((k, StageFile::load(&mut files, name).map_err(|e| e.to_string())?));
                    }
                    StageScene::stadium(s, forms).map_err(|e| e.to_string())
                }
            })
            .map(|scene| {
                let events = StageEvents {
                    stadium: args.stadium,
                    ..StageEvents::default()
                };
                let p = scene.pose(frame, &events);
                let meshes = p.meshes.iter().cloned().map(|m| (0, m)).collect();
                let mut visible = p.visible.clone();
                for (v, g) in visible.iter_mut().zip(&p.part) {
                    *v &= args.parts.as_ref().is_none_or(|ps| ps.contains(g));
                }
                posed = Some((visible, scene.lighting(frame).stage));
                (meshes, scene.textures)
            })
    } else if args.model {
        // the meshes shown by default, from the fighter's data file (`PlFxNr.dat` -> `PlFx.dat`)
        let hidden = match args.file.get(..4).map(|f| format!("{f}.dat")) {
            Some(data) if !args.all_meshes => match FighterData::load(&mut files, &data)
                .map_err(|e| e.to_string())
                .and_then(|d| {
                    // Mr. Game & Watch's outline shells aren't told apart here (see `FighterData::outline_meshes`)
                    let outline = d.outline_meshes().unwrap_or_default();
                    d.visibility(0).map(|v| (v, outline)).map_err(|e| e.to_string())
                }) {
                Ok((v, outline)) => {
                    let mut h: std::collections::HashSet<usize> = v
                        .map(|v| v.hidden_from(starting_parts(args.file.get(2..4).unwrap_or(""), 0)))
                        .unwrap_or_default();
                    h.extend(outline.into_iter().flatten().flatten().map(usize::from));
                    h
                }
                Err(e) => {
                    eprintln!("{e}: drawing every mesh");
                    Default::default()
                }
            },
            _ => Default::default(),
        };
        let model = match FighterModel::load(&mut files, &args.file) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        };
        if let Some(name) = &args.anim {
            // `PlFxNr.dat` -> `PlFxAJ.dat`
            let aj = format!("{}AJ.dat", args.file.get(..4).unwrap_or(""));
            let anims = match files.read(&aj) {
                Ok(b) => AnimationFile::parse(&b),
                Err(e) => {
                    eprintln!("{aj}: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let Some(a) = anims.get(name) else {
                let names: Vec<&str> = anims.animations.iter().map(|a| a.name.as_str()).collect();
                eprintln!("{aj} has no {name}; it has {}", names.join(" "));
                return ExitCode::FAILURE;
            };
            let mut textures = Textures::default();
            let prepared = match model.prepare(&hidden, &mut textures) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            };
            let first = model.posed(&prepared, &a.tree.pose(&model.tree, 0.0), glam::Mat4::IDENTITY);
            println!("{name}: {} frames, looping", a.tree.frame_count);
            animated = Some(Animated {
                model: model.clone(),
                prepared,
                anim: a.tree.clone(),
                name: name.clone(),
            });
            Ok((first.into_iter().map(|m| (0, m)).collect(), textures))
        } else {
            model
                .bind_meshes(glam::Mat4::IDENTITY, &hidden)
                .map_err(|e| e.to_string())
                .map(|(m, t)| (m.into_iter().map(|m| (0, m)).collect(), t))
        }
    } else {
        StageFile::load(&mut files, &args.file)
            .map_err(|e| e.to_string())
            .and_then(|s| s.bind_meshes().map_err(|e| e.to_string()))
    };
    let (meshes, textures): (Vec<WorldMesh>, Textures) = match loaded {
        Ok((m, t)) => (
            m.into_iter()
                .filter(|(p, _)| posed.is_some() || args.parts.as_ref().is_none_or(|ps| ps.contains(p)))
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
        "{} · {} meshes · {tris} triangles{}",
        args.file,
        meshes.len(),
        if animated.is_some() { "" } else { " · bind pose" }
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
    let delay_ms = args.delay_ms;
    let result = eframe::run_native(
        "svr-render3d stage view",
        options,
        Box::new(move |cc| {
            let gl = cc.gl.as_ref().ok_or("no OpenGL context")?;
            let mut r = StageRenderer::new(gl, &meshes, &textures.images)?;
            let mut lighting = Lighting::default();
            if let Some((visible, l)) = posed {
                r.set_visible(&visible);
                lighting = l;
            }
            println!(
                "uploaded {} meshes, {} textures",
                r.mesh_count(),
                r.texture_count()
            );
            Ok(Box::new(App {
                renderer: Arc::new(Mutex::new(Some(r))),
                lighting,
                animated,
                pending: Arc::new(Mutex::new(None)),
                camera: Camera::framing(&focus, &scene, 16.0 / 9.0),
                focus,
                scene,
                framed_for: None,
                yaw,
                title,
                screenshot,
                delay_ms,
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
