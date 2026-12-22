//! Dev example: an effect file's models (`EfCoData.dat` by default) as a contact sheet, each
//! posed at one age, scaled to fit its cell and labelled with its index. For finding which model
//! is which effect by looking at it next to the game.
//!
//! `SVR_MELEE_ISO=<image.iso> cargo run -p svr-render3d-gl --example effect_view -- [EfCoData.dat]
//!  [--from <i>] [--count <n>] [--age <frames>] [--yaw <radians>] [--materials] [--ages]
//!  [--screenshot <out.ppm>]`
//!
//! Never save the screenshot in the repository: it shows game data.

use eframe::egui;
use eframe::egui_glow;
use glam::{Mat4, Vec3};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use svr_render3d::camera::Bounds;
use svr_render3d::effects::{EffectFile, PreparedEffect};
use svr_render3d::iso::GameFiles;
use svr_render3d::material::Lighting;
use svr_render3d::model::{Textures, WorldMesh};
use svr_render3d_gl::{Frame, StageRenderer, Style};

const COLS: usize = 8;

struct Args {
    file: String,
    from: usize,
    count: usize,
    age: f32,
    yaw: f32,
    screenshot: Option<PathBuf>,
    materials: bool,
    ages: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        file: "EfCoData.dat".into(),
        from: 0,
        count: 48,
        age: 4.0,
        yaw: 0.0,
        screenshot: None,
        materials: false,
        ages: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        let mut val = || it.next().ok_or(format!("{x} needs a value"));
        match x.as_str() {
            "--from" => a.from = val()?.parse().map_err(|e| format!("--from: {e}"))?,
            "--count" => a.count = val()?.parse().map_err(|e| format!("--count: {e}"))?,
            "--age" => a.age = val()?.parse().map_err(|e| format!("--age: {e}"))?,
            "--yaw" => a.yaw = val()?.parse().map_err(|e| format!("--yaw: {e}"))?,
            "--screenshot" => a.screenshot = Some(PathBuf::from(val()?)),
            "--materials" => a.materials = true,
            "--ages" => a.ages = true,
            f if !f.starts_with("--") => a.file = f.into(),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(a)
}

struct App {
    renderer: Arc<Mutex<Option<StageRenderer>>>,
    labels: Vec<(usize, String)>,
    rows: usize,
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
                let aspect = rect.width() / rect.height().max(1.0);
                // an orthographic view of the grid: x 0..COLS, y 0..-rows
                let (w, h) = (COLS as f32, self.rows as f32);
                let (w, h) = if w / h > aspect {
                    (w, w / aspect)
                } else {
                    (h * aspect, h)
                };
                // (x 0..w and y -h..0 to the screen; depth: nearer is larger z)
                let view_proj = Mat4::from_translation(Vec3::new(-1.0, 1.0, 0.0))
                    * Mat4::from_scale(Vec3::new(2.0 / w, 2.0 / h, -0.01));
                let frame = Frame {
                    view_proj,
                    view: Mat4::IDENTITY,
                    height: 480.0,
                };
                let renderer = self.renderer.clone();
                let cb = egui_glow::CallbackFn::new(move |_info, painter| {
                    if let Ok(r) = renderer.lock()
                        && let Some(r) = r.as_ref()
                    {
                        svr_render3d_gl::clear(painter.gl(), [0.25, 0.27, 0.3]);
                        r.paint_all(painter.gl(), &frame, &Style::lit(&Lighting::default()));
                    }
                });
                ui.painter().add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(cb),
                });
                let cell = rect.width() / w;
                for (k, label) in &self.labels {
                    let (c, r) = (k % COLS, k / COLS);
                    ui.painter().text(
                        rect.left_top() + egui::vec2(c as f32 * cell + 4.0, r as f32 * cell + 2.0),
                        egui::Align2::LEFT_TOP,
                        label,
                        egui::FontId::monospace(12.0),
                        egui::Color32::WHITE,
                    );
                }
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
    let file = match EffectFile::load(&mut files, &args.file) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "{}: {} models, particles {:?}, textures {:?}",
        args.file,
        file.models.len(),
        file.particles,
        file.textures
    );
    let mut textures = Textures::default();
    let mut meshes: Vec<WorldMesh> = Vec::new();
    let mut labels = Vec::new();
    let mut visible = Vec::new();
    for (k, m) in file.models.iter().skip(args.from).take(args.count).enumerate() {
        let i = args.from + k;
        let Some(m) = m else {
            labels.push((k, format!("{i} -")));
            continue;
        };
        let frames = m.frames;
        let p = match PreparedEffect::new(&file.archive, m.clone(), &mut textures) {
            Ok(p) => p,
            Err(e) => {
                labels.push((k, format!("{i} err")));
                eprintln!("model {i}: {e}");
                continue;
            }
        };
        if args.ages {
            // per age: each mesh's visibility and its extent (no window)
            for age in 0..=frames.ceil() as i32 {
                let posed = p.pose(age as f32, Mat4::IDENTITY);
                let cols: Vec<String> = posed
                    .meshes
                    .iter()
                    .zip(&posed.visible)
                    .map(|(m, v)| {
                        let size = Bounds::of_points(&m.pos).map_or(0.0, |b| b.size().max_element());
                        format!("{}{size:.0}", if *v { "+" } else { "-" })
                    })
                    .collect();
                println!("model {i} age {age}: {}", cols.join(" "));
            }
            continue;
        }
        let turn = Mat4::from_rotation_y(args.yaw);
        let posed = p.pose(args.age, turn);
        let pts: Vec<f32> = posed
            .meshes
            .iter()
            .zip(&posed.visible)
            .filter(|(_, v)| **v)
            .flat_map(|(m, _)| m.pos.iter().copied())
            .collect();
        let Some(b) = Bounds::of_points(&pts) else {
            labels.push((k, format!("{i} ({frames}) empty")));
            continue;
        };
        let size = b.size().max_element().max(1e-3);
        let s = 0.8 / size;
        let (c, r) = ((k % COLS) as f32, (k / COLS) as f32);
        let place = Mat4::from_translation(Vec3::new(c + 0.5, -r - 0.5, 0.0))
            * Mat4::from_scale(Vec3::splat(s))
            * Mat4::from_translation(-b.center())
            * turn;
        let posed = p.pose(args.age, place);
        println!(
            "model {i}: {frames} frames, {} meshes, size {size:.2}",
            posed.meshes.len()
        );
        if args.materials {
            for (m, v) in posed.meshes.iter().zip(&posed.visible) {
                println!(
                    "  joint {} dobj {} visible {v} verts {}: {:?}",
                    m.joint,
                    m.dobj,
                    m.pos.len() / 3,
                    m.material
                );
            }
        }
        labels.push((k, format!("{i} ({frames}) x{size:.1}")));
        visible.extend(posed.visible);
        meshes.extend(posed.meshes);
    }
    if args.ages {
        return ExitCode::SUCCESS;
    }
    let rows = args.count.div_ceil(COLS).max(1);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        viewport: egui::ViewportBuilder::default()
            .with_title("svr-render3d effect view")
            .with_inner_size([1200.0, 150.0 * rows as f32]),
        ..Default::default()
    };
    let screenshot = args.screenshot.clone();
    let result = eframe::run_native(
        "svr-render3d effect view",
        options,
        Box::new(move |cc| {
            let gl = cc.gl.as_ref().ok_or("no OpenGL context")?;
            let mut r = StageRenderer::new(gl, &meshes, &textures.images)?;
            r.set_visible(&visible);
            Ok(Box::new(App {
                renderer: Arc::new(Mutex::new(Some(r))),
                labels,
                rows,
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
