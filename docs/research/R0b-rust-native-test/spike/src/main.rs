//! R0b spike: Rust native (eframe/egui + libmpv render API) video test.
//! Same checks as R0: exact random seeks, ±1 frame steps, playback smoothness with a heavy
//! overlay, playback rates. The shown frame is verified by decoding the binary barcode burned
//! into the top-left of the test video from the pixels mpv actually rendered.
//!
//! Usage: spike <video> <results.json>

use eframe::egui;
use eframe::glow::{self, HasContext};
use libmpv2::render::{mpv_render_update, OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType};
use libmpv2::Mpv;
use std::ffi::{c_void, CString};
use std::sync::Arc;
use std::time::{Duration, Instant};

const FPS: f64 = 60.0;
const VW: i32 = 1440;
const VH: i32 = 1080;

type Gpa = Arc<dyn Fn(&core::ffi::CStr) -> *const c_void + Send + Sync>;

fn gpa(ctx: &Gpa, name: &str) -> *mut c_void {
    let c = CString::new(name).unwrap();
    ctx(&c) as *mut c_void
}

#[derive(Default)]
struct PlayStats {
    rate: f64,
    overlay: bool,
    start: Option<Instant>,
    first_frame: i64,
    last_frame: i64,
    presented: u32,
    repeats: u32,
    skips: u32,
    backwards: u32,
    ui_intervals: Vec<f64>,
    last_ui: Option<Instant>,
    timer_thread_ms: Option<Arc<std::sync::Mutex<Option<f64>>>>,
}

enum Phase {
    Loading,
    Seeks { i: usize, target: i64, sent: Option<Instant> },
    Steps { i: usize, target: i64, sent: Option<Instant> },
    Play { idx: usize, stats: PlayStats },
    Done,
}

struct App {
    mpv: &'static Mpv,
    rctx: RenderContext<'static>,
    gl: Arc<glow::Context>,
    fbo: glow::Framebuffer,
    tex_id: egui::TextureId,
    shown: i64,
    phase: Phase,
    seek_targets: Vec<i64>,
    seek_lat: Vec<f64>,
    seek_exact: u32,
    step_lat: Vec<f64>,
    step_exact: u32,
    step_mismatch: Vec<(i64, i64)>,
    plays: Vec<serde_json::Value>,
    out: String,
    t0: Instant,
    overlay_on: bool,
    frames_rendered: u64,
}

const PLAYS: [(f64, bool, f64); 3] = [(1.0, false, 4.0), (1.0, true, 5.0), (2.0, true, 3.0)];
const STEPS: usize = 60;

impl App {
    fn new(cc: &eframe::CreationContext, video: &str, out: String) -> Self {
        let gl = cc.gl.clone().expect("glow backend");
        let gpa_fn: Gpa = cc.get_proc_address.clone().expect("get_proc_address");

        let mpv = Mpv::with_initializer(|init| {
            init.set_property("vo", "libmpv")?;
            init.set_property("hwdec", "auto-safe")?;
            init.set_property("hr-seek", "yes")?;
            init.set_property("keep-open", "yes")?;
            init.set_property("mute", "yes")?;
            init.set_property("pause", "yes")?;
            Ok(())
        })
        .expect("mpv init");
        let mpv: &'static Mpv = Box::leak(Box::new(mpv));
        let mut rctx = mpv
            .create_render_context(vec![
                RenderParam::ApiType(RenderParamApiType::OpenGl),
                RenderParam::InitParams(OpenGLInitParams { get_proc_address: gpa, ctx: gpa_fn }),
            ])
            .expect("render ctx");
        let ectx = cc.egui_ctx.clone();
        rctx.set_update_callback(move || ectx.request_repaint());

        let (fbo, tex) = unsafe {
            let tex = gl.create_texture().unwrap();
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, VW, VH, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            let fbo = gl.create_framebuffer().unwrap();
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex), 0);
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            (fbo, tex)
        };
        let tex_id = egui_glow_register(cc, tex);

        mpv.command("loadfile", &[video]).expect("loadfile");

        let mut rng = rand::rng();
        let seek_targets = (0..20).map(|_| rand::RngExt::random_range(&mut rng, 30..3500i64)).collect();

        App {
            mpv, rctx, gl, fbo, tex_id, shown: -1, phase: Phase::Loading, seek_targets,
            seek_lat: vec![], seek_exact: 0, step_lat: vec![], step_exact: 0, step_mismatch: vec![],
            plays: vec![], out, t0: Instant::now(), overlay_on: false, frames_rendered: 0,
        }
    }

    /// Render the newest mpv frame into our FBO (if any) and decode its barcode.
    fn pump_video(&mut self) -> bool {
        let flags = self.rctx.update().unwrap_or(0);
        if flags & mpv_render_update::Frame == 0 {
            return false;
        }
        let fbo_id = self.fbo.0.get() as i32;
        self.rctx.render::<Gpa>(fbo_id, VW, VH, false).expect("render");
        let mut buf = vec![0u8; 640 * 4];
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl.read_pixels(0, 20, 640, 1, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut buf)));
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        let mut n = 0i64;
        for bit in 0..16 {
            let x = bit * 40 + 20;
            if buf[x * 4 + 1] > 128 {
                n |= 1 << bit;
            }
        }
        self.shown = n;
        self.frames_rendered += 1;
        true
    }

    fn seek_frame(&self, f: i64) { seek_exact(self.mpv, f) }
    #[allow(dead_code)]
    fn _old_seek(&self, f: i64) {
        let t = format!("{:.6}", f as f64 / FPS + 0.0005);
        self.mpv.command("seek", &[&t, "absolute+exact"]).ok();
    }

    fn step(&mut self, ctx: &egui::Context, new_frame: bool) {
        let now = Instant::now();
        let mpv = self.mpv;
        match &mut self.phase {
            Phase::Loading => {
                let dur: f64 = self.mpv.get_property("duration").unwrap_or(0.0);
                if dur > 0.0 && new_frame {
                    let t = self.seek_targets[0];
                    self.seek_frame(t);
                    self.phase = Phase::Seeks { i: 0, target: t, sent: Some(now) };
                }
            }
            Phase::Seeks { i, target, sent } => {
                let el = sent.map(|s| now.duration_since(s).as_secs_f64() * 1000.0).unwrap_or(0.0);
                let hit = new_frame && self.shown == *target;
                if hit || el > 3000.0 {
                    if hit { self.seek_exact += 1; }
                    self.seek_lat.push(el);
                    *i += 1;
                    if *i < self.seek_targets.len() {
                        *target = self.seek_targets[*i];
                        let t = *target;
                        *sent = Some(now);
                        self.seek_frame(t);
                    } else {
                        // settle on a known frame before stepping
                        self.seek_frame(1000);
                        self.phase = Phase::Steps { i: 0, target: 1000, sent: None };
                    }
                }
            }
            Phase::Steps { i, target, sent } => {
                match sent {
                    None => {
                        if new_frame && self.shown == *target {
                            let fwd = *i < STEPS / 2;
                            *target += if fwd { 1 } else { -1 };
                            *sent = Some(now);
                            if fwd { self.mpv.command("frame-step", &[]).ok(); } else { seek_exact(mpv, *target); }
                        }
                    }
                    Some(s) => {
                        let el = now.duration_since(*s).as_secs_f64() * 1000.0;
                        let dir = if *i < STEPS / 2 { 1 } else { -1 };
                        // ignore redraws of the frame we stepped from
                        if (new_frame && self.shown != *target - dir) || el > 3000.0 {
                            if new_frame && self.shown == *target { self.step_exact += 1; }
                            else { self.step_mismatch.push((*target, self.shown)); *target = self.shown; }
                            self.step_lat.push(el);
                            *i += 1;
                            if *i >= STEPS {
                                self.start_play(0);
                                return;
                            }
                            let fwd = *i < STEPS / 2;
                            *target += if fwd { 1 } else { -1 };
                            *s = now;
                            if fwd { self.mpv.command("frame-step", &[]).ok(); } else { seek_exact(mpv, *target); }
                        }
                    }
                }
            }
            Phase::Play { idx, stats } => {
                if let Some(l) = stats.last_ui { stats.ui_intervals.push(now.duration_since(l).as_secs_f64() * 1000.0); }
                stats.last_ui = Some(now);
                if new_frame && (stats.start.is_some() || (600..=602).contains(&self.shown)) {
                    if stats.start.is_none() { stats.start = Some(now); stats.first_frame = self.shown; stats.last_frame = self.shown - 1; }
                    let d = self.shown - stats.last_frame;
                    if d == 0 { stats.repeats += 1 } else if d < 0 { stats.backwards += 1 } else if d > 1 { stats.skips += (d - 1) as u32 }
                    if d != 0 { stats.presented += 1; }
                    stats.last_frame = self.shown;
                }
                let dur = PLAYS[*idx].2;
                if let Some(st) = stats.start {
                    if now.duration_since(st).as_secs_f64() >= dur {
                        self.mpv.set_property("pause", true).ok();
                        let mut iv = stats.ui_intervals.clone();
                        iv.sort_by(|a, b| a.partial_cmp(b).unwrap());
                        let pct = |p: f64| iv.get(((iv.len() as f64 - 1.0) * p) as usize).copied().unwrap_or(0.0);
                        let timer = stats.timer_thread_ms.as_ref().and_then(|m| *m.lock().unwrap());
                        let advanced = stats.last_frame - stats.first_frame;
                        self.plays.push(serde_json::json!({
                            "rate": stats.rate, "overlay": stats.overlay, "seconds": dur,
                            "expectedFrames": (dur * FPS * stats.rate).round(),
                            "advanced": advanced, "presented": stats.presented,
                            "repeats": stats.repeats, "skips": stats.skips, "backwards": stats.backwards,
                            "uiFrameP50ms": pct(0.5), "uiFrameP95ms": pct(0.95), "uiFrameMaxms": pct(1.0),
                            "uiFramesOver25ms": iv.iter().filter(|x| **x > 25.0).count(),
                            "uiFps": iv.len() as f64 / dur,
                            "threadSleep4000ms_took": timer,
                        }));
                        let next = *idx + 1;
                        if next < PLAYS.len() { self.start_play(next) } else { self.finish(ctx) }
                    }
                }
            }
            Phase::Done => {}
        }
    }

    fn start_play(&mut self, idx: usize) {
        let (rate, overlay, _) = PLAYS[idx];
        self.overlay_on = overlay;
        self.seek_frame(600);
        self.mpv.set_property("speed", rate).ok();
        self.mpv.set_property("pause", false).ok();
        // timer accuracy check on a plain thread while the UI renders
        let cell = Arc::new(std::sync::Mutex::new(None));
        let c2 = cell.clone();
        std::thread::spawn(move || {
            let s = Instant::now();
            std::thread::sleep(Duration::from_millis(4000));
            *c2.lock().unwrap() = Some(s.elapsed().as_secs_f64() * 1000.0);
        });
        self.phase = Phase::Play { idx, stats: PlayStats { rate, overlay, timer_thread_ms: Some(cell), ..Default::default() } };
    }

    fn finish(&mut self, ctx: &egui::Context) {
        let pct = |v: &Vec<f64>, p: f64| {
            let mut s = v.clone();
            s.sort_by(|a, b| a.partial_cmp(b).unwrap());
            s.get(((s.len() as f64 - 1.0) * p) as usize).copied().unwrap_or(0.0)
        };
        let hwdec: String = self.mpv.get_property("hwdec-current").unwrap_or_default();
        let res = serde_json::json!({
            "engine": "rust-egui-libmpv",
            "hwdecCurrent": hwdec,
            "randomSeek": {"n": self.seek_targets.len(), "exact": self.seek_exact,
                "p50": pct(&self.seek_lat, 0.5), "p95": pct(&self.seek_lat, 0.95), "max": pct(&self.seek_lat, 1.0)},
            "frameStep": {"n": STEPS, "exact": self.step_exact, "mismatches": self.step_mismatch,
                "p50": pct(&self.step_lat, 0.5), "p95": pct(&self.step_lat, 0.95), "max": pct(&self.step_lat, 1.0)},
            "play": self.plays,
            "totalSeconds": self.t0.elapsed().as_secs_f64(),
        });
        std::fs::write(&self.out, serde_json::to_string_pretty(&res).unwrap()).unwrap();
        println!("{}", serde_json::to_string_pretty(&res).unwrap());
        self.phase = Phase::Done;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

fn seek_exact(mpv: &Mpv, f: i64) {
    let t = format!("{:.6}", f as f64 / FPS + 0.0005);
    mpv.command("seek", &[&t, "absolute+exact"]).ok();
}

fn egui_glow_register(_cc: &eframe::CreationContext, tex: glow::Texture) -> egui::TextureId {
    // eframe exposes registration on Frame, not CreationContext; defer by stashing the id.
    PENDING_TEX.with(|p| *p.borrow_mut() = Some(tex));
    egui::TextureId::User(u64::MAX)
}
thread_local! { static PENDING_TEX: std::cell::RefCell<Option<glow::Texture>> = const { std::cell::RefCell::new(None) }; }

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        if let Some(t) = PENDING_TEX.with(|p| p.borrow_mut().take()) {
            self.tex_id = frame.register_native_glow_texture(t);
        }
        let new_frame = self.pump_video();
        self.step(ctx, new_frame);

        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            let rect = ui.max_rect();
            let painter = ui.painter_at(rect);
            painter.image(self.tex_id, rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), egui::Color32::WHITE);
            if self.overlay_on {
                // heavy animated overlay: 3000 strokes + 300 circles
                let t = ctx.input(|i| i.time) as f32;
                for k in 0..3000 {
                    let a = k as f32 * 0.37 + t;
                    let p = rect.center() + egui::vec2(a.cos() * (k % 400) as f32, (a * 1.3).sin() * (k % 300) as f32);
                    painter.line_segment([p, p + egui::vec2(12.0, 8.0)], egui::Stroke::new(2.0, egui::Color32::from_rgba_unmultiplied(255, (k % 255) as u8, 40, 160)));
                }
                for k in 0..300 {
                    let a = k as f32 * 0.11 + t * 0.7;
                    painter.circle_stroke(rect.center() + egui::vec2(a.sin() * 500.0, a.cos() * 300.0), 20.0, egui::Stroke::new(3.0, egui::Color32::LIGHT_BLUE));
                }
            }
            painter.text(rect.left_bottom() + egui::vec2(10.0, -30.0), egui::Align2::LEFT_BOTTOM,
                format!("R0b spike: shown frame {}  rendered {}", self.shown, self.frames_rendered),
                egui::FontId::monospace(24.0), egui::Color32::YELLOW);
        });
        ctx.request_repaint();
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let video = args.get(1).cloned().expect("video path");
    let out = args.get(2).cloned().unwrap_or("results.json".into());
    let opts = eframe::NativeOptions {
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default().with_title("R0b spike").with_app_id("r0b-spike").with_inner_size([1440.0, 1080.0]),
        ..Default::default()
    };
    eframe::run_native("R0b spike", opts, Box::new(move |cc| Ok(Box::new(App::new(cc, &video, out)))))
}
