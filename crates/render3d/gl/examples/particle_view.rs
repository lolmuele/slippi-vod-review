//! Dev example: an effect file's particle generators as a contact sheet, each started in its own
//! cell and run for some frames, labelled with its particle id; or one generator as a film strip
//! (one cell per age). For finding which generator the game shows on which occasion, by looking
//! at it next to the game in Dolphin.
//!
//! `SVR_MELEE_ISO=<image.iso> cargo run -p svr-render3d-gl --example particle_view -- [EfCoData.dat]
//!  [--from <i>] [--count <n>] [--age <frames>] [--cell <world units>] [--strip <id>]
//!  [--screenshot <out.ppm>]`
//!
//! Never save the screenshot in the repository: it shows game data.

use eframe::egui;
use eframe::egui_glow;
use glam::{Mat3, Mat4, Vec3};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use svr_render3d::effects::EffectFile;
use svr_render3d::iso::GameFiles;
use svr_render3d::particles::{ParticleBank, Sprite, System, sprites};
use svr_render3d_gl::{Frame, ParticleRenderer};

const COLS: usize = 8;

struct Args {
    file: String,
    from: usize,
    count: usize,
    age: u32,
    cell: f32,
    strip: Option<u32>,
    screenshot: Option<PathBuf>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        file: "EfCoData.dat".into(),
        from: 0,
        count: 48,
        age: 10,
        cell: 30.0,
        strip: None,
        screenshot: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        let mut val = || it.next().ok_or(format!("{x} needs a value"));
        match x.as_str() {
            "--from" => a.from = val()?.parse().map_err(|e| format!("--from: {e}"))?,
            "--count" => a.count = val()?.parse().map_err(|e| format!("--count: {e}"))?,
            "--age" => a.age = val()?.parse().map_err(|e| format!("--age: {e}"))?,
            "--cell" => a.cell = val()?.parse().map_err(|e| format!("--cell: {e}"))?,
            "--strip" => a.strip = Some(val()?.parse().map_err(|e| format!("--strip: {e}"))?),
            "--screenshot" => a.screenshot = Some(PathBuf::from(val()?)),
            f if !f.starts_with("--") => a.file = f.into(),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(a)
}

struct Gpu {
    renderer: Option<ParticleRenderer>,
}

struct App {
    gpu: Arc<Mutex<Gpu>>,
    sprites: Arc<Vec<Sprite>>,
    labels: Vec<(usize, String)>,
    rows: usize,
    cell: f32,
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
                let (w, h) = (COLS as f32 * self.cell, self.rows as f32 * self.cell);
                let (w, h) = if w / h > aspect {
                    (w, w / aspect)
                } else {
                    (h * aspect, h)
                };
                let view_proj = Mat4::from_translation(Vec3::new(-1.0, 1.0, 0.0))
                    * Mat4::from_scale(Vec3::new(2.0 / w, 2.0 / h, -0.001));
                let frame = Frame {
                    view_proj,
                    light: Vec3::new(0.3, 0.7, 0.6),
                    clear: Some([0.1, 0.11, 0.13, 1.0]),
                    clear_depth: true,
                };
                let (gpu, sprites) = (self.gpu.clone(), self.sprites.clone());
                let cb = egui_glow::CallbackFn::new(move |_info, painter| {
                    let gl = painter.gl();
                    if let Ok(g) = gpu.lock()
                        && let Some(r) = &g.renderer
                    {
                        use eframe::glow::HasContext;
                        // SAFETY: clearing the current framebuffer of the callback's context.
                        unsafe {
                            gl.clear_color(0.1, 0.11, 0.13, 1.0);
                            gl.clear(eframe::glow::COLOR_BUFFER_BIT | eframe::glow::DEPTH_BUFFER_BIT);
                        }
                        r.paint(gl, &frame, &sprites);
                    }
                });
                ui.painter().add(egui::PaintCallback {
                    rect,
                    callback: Arc::new(cb),
                });
                let cell = rect.width() / (w / self.cell);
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
        if let (Some(gl), Ok(mut g)) = (gl, self.gpu.lock())
            && let Some(mut r) = g.renderer.take()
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

/// Generator `id` started at `at` and run `age` frames.
fn run(bank: &ParticleBank, id: u32, at: Vec3, age: u32) -> Option<System<'_>> {
    let mut s = System::new(bank, u64::from(id));
    s.spawn(id, at, Mat3::IDENTITY)?;
    for _ in 0..age.max(1) {
        s.step();
    }
    Some(s)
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
    let Some(group) = file.particles else {
        eprintln!("{} has no particle bank", args.file);
        return ExitCode::FAILURE;
    };
    let bank = match ParticleBank::parse(&file.archive, group, file.textures) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "{}: bank {}, ids {}.., {} generators, {} texture groups, {} images",
        args.file,
        bank.bank,
        bank.id_start,
        bank.generators.len(),
        bank.tex_groups.len(),
        bank.images.len()
    );
    let view = Mat4::IDENTITY;
    let mut all = Vec::new();
    let mut labels = Vec::new();
    for k in 0..args.count {
        let (c, r) = ((k % COLS) as f32, (k / COLS) as f32);
        let at = Vec3::new((c + 0.5) * args.cell, -(r + 0.5) * args.cell, 0.0);
        let (id, age) = match args.strip {
            Some(id) => (id, k as u32 + 1),
            None => (bank.id_start + (args.from + k) as u32, args.age),
        };
        let Some(s) = run(&bank, id, at, age) else {
            labels.push((k, format!("{id} -")));
            continue;
        };
        let d = bank.generator(id);
        labels.push((
            k,
            match args.strip {
                Some(_) => format!("{id} @{age}: {}", s.particles.len()),
                None => format!(
                    "{id}: {} s{} l{}",
                    s.particles.len(),
                    d.map_or(0, |d| d.shape),
                    d.map_or(0, |d| d.life)
                ),
            },
        ));
        all.extend(sprites(&s.particles, &bank, view, view));
    }
    let rows = args.count.div_ceil(COLS).max(1);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        depth_buffer: 24,
        viewport: egui::ViewportBuilder::default()
            .with_title("svr-render3d particle view")
            .with_inner_size([1200.0, 150.0 * rows as f32]),
        ..Default::default()
    };
    let screenshot = args.screenshot.clone();
    let cell = args.cell;
    let images = bank.images.clone();
    let result = eframe::run_native(
        "svr-render3d particle view",
        options,
        Box::new(move |cc| {
            let gl = cc.gl.as_ref().ok_or("no OpenGL context")?;
            let r = ParticleRenderer::new(gl, &images)?;
            Ok(Box::new(App {
                gpu: Arc::new(Mutex::new(Gpu { renderer: Some(r) })),
                sprites: Arc::new(all),
                labels,
                rows,
                cell,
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
