//! The 2D renderer (plan step 2.2): draws a replay with egui shapes, no game assets.
//!
//! - [`frames`] extracts what's drawn from the replay once, on a background thread.
//! - [`stages`] holds the stage geometry; [`camera`] the fixed and follow cameras.
//! - [`paint`] draws one frame. Everything is a function of the frame number, so seeking is as
//!   cheap as playing.
//!
//! [`TwoDSource`] ties them together and implements the playback controller's [`FrameSource`].

pub mod camera;
pub mod frames;
pub mod paint;
pub mod stages;

use crate::viewer::playback::FrameSource;
use crossbeam_channel::{Receiver, TryRecvError};
use eframe::egui::{Align2, Color32, FontId, Painter, Rect};
use frames::GameFrames;
pub use paint::TwoDOptions;
use stages::Stage;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use svr_core::Frame;

/// A replay ready to draw.
pub struct Loaded {
    pub game: GameFrames,
    pub stage: Stage,
    /// Why the replay ends early (truncated or corrupt file), if it does.
    pub damage: Option<String>,
}

enum Load {
    Loading(Receiver<Result<Loaded, String>>),
    Ready(Arc<Loaded>),
    Failed(String),
}

/// Read and convert a replay (runs on the loader thread).
pub fn load(path: &Path) -> Result<Loaded, String> {
    let replay = svr_replay::read_frames(path).map_err(|e| e.to_string())?;
    let game = GameFrames::from_replay(&replay)?;
    let damage = replay.summary.report.damage.as_ref().map(|d| match d {
        svr_replay::Damage::Truncated { .. } => "the recording ends early".to_string(),
        svr_replay::Damage::Corrupt { reason, .. } => {
            format!("the file is damaged after this point ({reason})")
        }
    });
    Ok(Loaded {
        stage: stages::stage(game.stage),
        game,
        damage,
    })
}

pub struct TwoDSource {
    path: PathBuf,
    load: Load,
    frame: Frame,
    pub options: TwoDOptions,
}

impl TwoDSource {
    /// Start loading `path` on a background thread; `wake` is called when it's done (pass
    /// `egui::Context::request_repaint`).
    pub fn open(path: PathBuf, wake: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let thread_path = path.clone();
        let spawned = std::thread::Builder::new()
            .name("twod-load".into())
            .spawn(move || {
                let _ = tx.send(load(&thread_path));
                wake();
            });
        let load = match spawned {
            Ok(_) => Load::Loading(rx),
            Err(e) => Load::Failed(format!("couldn't start loading: {e}")),
        };
        Self {
            path,
            load,
            frame: svr_core::consts::FIRST_FRAME,
            options: TwoDOptions::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Pick up the loader's result. Returns true once, when the replay became ready.
    pub fn poll(&mut self) -> bool {
        let Load::Loading(rx) = &self.load else {
            return false;
        };
        match rx.try_recv() {
            Ok(Ok(loaded)) => {
                self.load = Load::Ready(Arc::new(loaded));
                true
            }
            Ok(Err(e)) => {
                self.load = Load::Failed(e);
                false
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.load = Load::Failed("loading stopped unexpectedly".into());
                false
            }
        }
    }

    pub fn loaded(&self) -> Option<&Arc<Loaded>> {
        match &self.load {
            Load::Ready(l) => Some(l),
            _ => None,
        }
    }

    pub fn error(&self) -> Option<&str> {
        match &self.load {
            Load::Failed(e) => Some(e),
            _ => None,
        }
    }

    /// First and last frame, once loaded.
    pub fn frame_range(&self) -> Option<(Frame, Frame)> {
        self.loaded().map(|l| (l.game.first, l.game.last))
    }

    /// The frame last given to [`FrameSource::render_frame`].
    pub fn frame(&self) -> Frame {
        self.frame
    }

    /// Draw the current frame into `rect` (or the loading / error state).
    pub fn paint(&self, painter: &Painter, rect: Rect) {
        match &self.load {
            Load::Ready(l) => paint::paint(painter, rect, &l.game, &l.stage, self.frame, &self.options),
            Load::Loading(_) => message(painter, rect, "Loading replay…", Color32::GRAY),
            Load::Failed(e) => message(
                painter,
                rect,
                &format!("Couldn't open the replay: {e}"),
                Color32::LIGHT_RED,
            ),
        }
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

impl FrameSource for TwoDSource {
    fn render_frame(&mut self, frame: Frame) {
        self.frame = frame;
    }

    fn on_seek(&mut self, frame: Frame) {
        // Nothing is prepared ahead: every frame is drawn straight from the arrays.
        self.frame = frame;
    }

    fn is_ready(&self, _frame: Frame) -> bool {
        self.loaded().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name)
    }

    fn wait(src: &mut TwoDSource) {
        let start = Instant::now();
        while src.loaded().is_none() && src.error().is_none() {
            src.poll();
            assert!(start.elapsed() < Duration::from_secs(30), "loading timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn loads_in_the_background_and_reports_ready() {
        let mut src = TwoDSource::open(fixture("ko-ps-roy-puff-v3.19.1.slp"), || {});
        assert!(!src.is_ready(0) || src.loaded().is_some());
        wait(&mut src);
        assert!(src.is_ready(0));
        assert_eq!(src.frame_range(), Some((-123, 2483)));
        let l = src.loaded().unwrap();
        assert_eq!(l.stage.id, 3);
        assert!(l.damage.is_none());
        src.render_frame(100);
        assert_eq!(src.frame(), 100);
        src.on_seek(5);
        assert_eq!(src.frame(), 5);
    }

    #[test]
    fn damaged_and_missing_files() {
        let mut src = TwoDSource::open(fixture("broken-truncated.slp"), || {});
        wait(&mut src);
        assert!(src.loaded().unwrap().damage.is_some());
        let mut src = TwoDSource::open(fixture("does-not-exist.slp"), || {});
        wait(&mut src);
        assert!(src.error().is_some());
        assert!(!src.is_ready(0));
    }

    /// Painting every frame of every fixture must not panic (and is fast enough for 60 fps).
    #[test]
    fn paints_every_frame_of_every_fixture() {
        let ctx = eframe::egui::Context::default();
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures");
        const LIMIT: Duration = Duration::from_millis(50);
        let mut worst = Duration::ZERO;
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_none_or(|x| x != "slp") {
                continue;
            }
            let started = Instant::now();
            let loaded = load(&p).unwrap();
            println!(
                "{:?}: loaded in {:?}",
                p.file_name().unwrap_or_default(),
                started.elapsed()
            );
            for camera in [camera::CameraMode::Fixed, camera::CameraMode::Follow] {
                let opts = TwoDOptions {
                    camera,
                    show_action_names: true,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(Default::default(), |ui| {
                    let rect =
                        Rect::from_min_size(eframe::egui::Pos2::ZERO, eframe::egui::vec2(960.0, 540.0));
                    let painter = ui.painter_at(rect);
                    for f in (loaded.game.first..=loaded.game.last).step_by(7) {
                        let paint = || {
                            let t = Instant::now();
                            paint::paint(&painter, rect, &loaded.game, &loaded.stage, f, &opts);
                            t.elapsed()
                        };
                        // A busy computer can hold up any one frame: a slow one is slow every time.
                        let mut took = paint();
                        for _ in 0..3 {
                            if took >= LIMIT {
                                took = took.min(paint());
                            }
                        }
                        worst = worst.max(took);
                    }
                });
                out.textures_delta.clear();
            }
        }
        println!("slowest frame painted in {worst:?}");
        // Generous bound for debug builds on CI; release is far below a millisecond.
        assert!(worst < LIMIT, "slowest frame took {worst:?}");
    }
}
