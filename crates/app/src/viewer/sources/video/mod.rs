//! HQ video source (6.3): a render from 6.2 played by libmpv, frame-synced with the playback
//! controller. [`sync`] holds the rules (pure, tested); [`VideoSource`] connects them to mpv and
//! implements [`FrameSource`], so the controller drives it like the 2D view, except that while
//! playing it follows mpv's pictures ([`FrameSource::clock`]).
//!
//! Every method must run on the UI thread with eframe's GL context current (in `App::ui`), and a
//! source must be dropped there too (or [`VideoSource::release`]d in `App::on_exit`).

pub mod check;
mod mpv_gl;
pub mod sync;

pub use mpv_gl::{GetProcAddress, MpvGl as VideoPlayer};

use crate::viewer::playback::{FrameSource, SourceClock};
use eframe::egui;
use eframe::glow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use svr_core::Frame;
use svr_core::msg::RenderInfo;
use sync::{Mapping, MpvCommand, Observed, VideoSync};

/// What a player needs from eframe: its GL context and loader (from the `CreationContext`).
#[derive(Clone)]
pub struct VideoGl {
    pub gl: Arc<glow::Context>,
    pub gpa: GetProcAddress,
}

/// The sound of the HQ video (I.1) and of the 3D view (6.8), kept in the settings for every tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound {
    /// Percent, 0–100.
    pub volume: u8,
    pub muted: bool,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            volume: 100,
            muted: false,
        }
    }
}

impl Sound {
    pub fn from_settings(s: &svr_core::settings::Settings) -> Self {
        Self {
            volume: s.video_volume.min(100),
            muted: s.video_muted,
        }
    }

    /// The same sound in `s` (to save it).
    pub fn store(self, s: &mut svr_core::settings::Settings) {
        s.video_volume = self.volume.min(100);
        s.video_muted = self.muted;
    }

    /// What a transport action makes of it, if it's a sound action. Moving the volume unmutes.
    pub fn after(self, action: crate::viewer::tab::transport::TransportAction) -> Option<Self> {
        use crate::viewer::tab::transport::TransportAction::*;
        match action {
            ToggleMute => Some(Self {
                muted: !self.muted,
                ..self
            }),
            SetVolume(v) => Some(Self {
                volume: v.min(100),
                muted: false,
            }),
            _ => None,
        }
    }
}

pub struct VideoSource {
    path: PathBuf,
    sync: VideoSync,
    /// Made on the first [`VideoSource::pump`].
    player: Option<VideoPlayer>,
    error: Option<String>,
    /// The start of the clock given to the sync logic.
    born: Instant,
    /// The sound asked for, and the one mpv has (`None` before the player exists).
    sound: Sound,
    sound_applied: Option<Sound>,
}

impl VideoSource {
    /// Play the render at `path` whose frames are described by `info` (its sidecar).
    pub fn new(path: PathBuf, info: &RenderInfo) -> Self {
        Self {
            path,
            sync: VideoSync::new(Mapping::from_info(info)),
            player: None,
            error: None,
            born: Instant::now(),
            sound: Sound::default(),
            sound_applied: None,
        }
    }

    /// Play with this sound from now on (applied on the next [`VideoSource::pump`]).
    pub fn set_sound(&mut self, sound: Sound) {
        self.sound = sound;
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Why the video can't be shown (mpv couldn't start or open the file).
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The frame of the picture on screen, once there is one.
    pub fn shown(&self) -> Option<Frame> {
        self.sync.shown()
    }

    /// Where the video's frames are in the replay.
    pub fn mapping(&self) -> Mapping {
        self.sync.mapping()
    }

    /// Pictures rendered so far.
    pub fn pictures(&self) -> u64 {
        self.player.as_ref().map_or(0, VideoPlayer::frames_rendered)
    }

    /// The picture shows `frame` (or the video's nearest frame) and no seek is in flight.
    pub fn is_settled(&self, frame: Frame) -> bool {
        self.sync.is_settled(frame)
    }

    /// Once per UI frame, before the controller's tick: make the player (the first time), render
    /// mpv's newest picture and take in where mpv is. True when the picture changed.
    pub fn pump(&mut self, env: &VideoGl, ctx: &egui::Context) -> bool {
        if self.error.is_some() {
            return false;
        }
        if self.player.is_none() {
            let started = VideoPlayer::new(env.gl.clone(), env.gpa.clone(), ctx.clone()).and_then(|p| {
                if !self.path.is_file() {
                    return Err(format!("{} is missing", self.path.display()));
                }
                p.load(&self.path)?;
                Ok(p)
            });
            match started {
                Ok(p) => self.player = Some(p),
                Err(e) => {
                    self.error = Some(e);
                    return false;
                }
            }
        }
        let Some(p) = &mut self.player else { return false };
        if self.sound_applied != Some(self.sound) {
            let volume = p.set_property("volume", &self.sound.volume.min(100).to_string());
            let mute = p.set_property("mute", if self.sound.muted { "yes" } else { "no" });
            // Asked again next frame if mpv refused.
            if volume.is_ok() && mute.is_ok() {
                self.sound_applied = Some(self.sound);
            }
        }
        let rendered = p.update();
        // Nothing to go by before the file is open (`duration` appears with it).
        if p.property_f64("duration").is_none() {
            return rendered;
        }
        let o = Observed {
            rendered,
            time: p.property_f64("time-pos"),
            now: self.born.elapsed(),
            seeking: p.property_bool("seeking"),
            paused: p.property_bool("pause"),
            eof: p.property_bool("eof-reached"),
        };
        if std::env::var_os("SVR_VIDEO_DEBUG").is_some() {
            let bc = self.read_barcode();
            eprintln!(
                "{:>8.1} r={} t={:?} seeking={} paused={} bc={bc:?} shown={:?}",
                o.now.as_secs_f64() * 1000.0,
                o.rendered as u8,
                o.time.and_then(|t| self.sync.mapping().frame_at(t)),
                o.seeking as u8,
                o.paused as u8,
                self.sync.shown()
            );
        }
        self.sync.observe(o);
        if self.sync.confirming() {
            ctx.request_repaint_after(sync::CONFIRM_AFTER / 2);
        }
        rendered
    }

    /// Draw the picture into `view`, as large as fits with the video's aspect ratio, centred.
    pub fn paint(&self, painter: &egui::Painter, view: egui::Rect) {
        let Some(p) = &self.player else { return };
        let Some(size) = p.video_size() else { return };
        p.paint(painter, fit(view, size));
    }

    /// Stop playing now (the tab was hidden; the controller only reaches the source when shown).
    pub fn pause_now(&mut self) {
        if let Some(p) = &self.player
            && !p.property_bool("pause")
        {
            let _ = p.set_property("pause", "yes");
        }
    }

    /// Free mpv and its GL objects (in `App::on_exit`, while the GL context is still current).
    pub fn release(&mut self) {
        self.player = None;
    }

    /// The frame number burned into a test render as a barcode (plan.md's 6.3 notes): 16 white
    /// or black 32 px boxes from x = 8 in the top 24 rows, bit 0 first. For the sync self-check.
    pub fn read_barcode(&self) -> Option<u32> {
        let p = self.player.as_ref()?;
        let row = p.read_row(12, 0, BARCODE_X + 16 * BARCODE_BOX)?;
        Some(decode_barcode(&row))
    }

    /// Send what the sync logic asked for. A seek mpv refuses (no file yet) is asked again later.
    fn apply(&mut self) {
        let commands = self.sync.take_commands();
        let Some(p) = &self.player else {
            if commands.iter().any(|c| matches!(c, MpvCommand::Seek(_))) {
                self.sync.seek_failed();
            }
            return;
        };
        for c in commands {
            match c {
                MpvCommand::Seek(t) => {
                    if p.command("seek", &[&format!("{t:.6}"), "absolute+exact"])
                        .is_err()
                    {
                        self.sync.seek_failed();
                    }
                }
                MpvCommand::Pause(on) => {
                    let _ = p.set_property("pause", if on { "yes" } else { "no" });
                }
                MpvCommand::Speed(s) => {
                    let _ = p.set_property("speed", &format!("{s}"));
                }
            }
        }
    }
}

const BARCODE_X: i32 = 8;
const BARCODE_BOX: i32 = 32;

/// Read the barcode bits from a row of pixels starting at x = 0.
fn decode_barcode(row: &[[u8; 4]]) -> u32 {
    (0..16)
        .filter(|&bit| {
            let x = (BARCODE_X + bit * BARCODE_BOX + BARCODE_BOX / 2) as usize;
            row.get(x).is_some_and(|px| px[1] > 128)
        })
        .fold(0, |n, bit| n | (1 << bit))
}

/// The largest rect with `size`'s aspect ratio inside `view`, centred.
fn fit(view: egui::Rect, size: egui::Vec2) -> egui::Rect {
    if size.x <= 0.0 || size.y <= 0.0 {
        return view;
    }
    let scale = (view.width() / size.x).min(view.height() / size.y);
    egui::Rect::from_center_size(view.center(), size * scale)
}

impl FrameSource for VideoSource {
    fn render_frame(&mut self, frame: Frame) {
        self.sync.render_frame(frame);
        self.apply();
    }

    fn on_seek(&mut self, frame: Frame) {
        self.sync.on_seek(frame);
        self.apply();
    }

    fn is_ready(&self, _frame: Frame) -> bool {
        // Only asked while the controller plays on real time (past the end of the video).
        true
    }

    fn clock(&mut self, playing: bool, speed: f32) -> SourceClock {
        let clock = self.sync.clock(playing, speed);
        self.apply();
        clock
    }
}

/// The 2D source kept in step with the video (the tab still reads its frame, e.g. for the side
/// panel), while the video decides readiness and the clock.
pub struct WithVideo<'a> {
    pub base: &'a mut dyn FrameSource,
    pub video: &'a mut VideoSource,
}

impl FrameSource for WithVideo<'_> {
    fn render_frame(&mut self, frame: Frame) {
        self.base.render_frame(frame);
        self.video.render_frame(frame);
    }

    fn on_seek(&mut self, frame: Frame) {
        self.base.on_seek(frame);
        self.video.on_seek(frame);
    }

    fn is_ready(&self, frame: Frame) -> bool {
        self.video.is_ready(frame)
    }

    fn clock(&mut self, playing: bool, speed: f32) -> SourceClock {
        self.video.clock(playing, speed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn barcode_decodes_bits_from_box_centres() {
        let n: u32 = 0b1010_0000_0110_1101;
        let mut row = vec![[0u8, 0, 0, 255]; (BARCODE_X + 16 * BARCODE_BOX) as usize];
        for bit in 0..16 {
            if n & (1 << bit) != 0 {
                let x0 = (BARCODE_X + bit * BARCODE_BOX) as usize;
                for px in &mut row[x0..x0 + BARCODE_BOX as usize] {
                    *px = [250, 250, 250, 255];
                }
            }
        }
        assert_eq!(decode_barcode(&row), n);
        assert_eq!(decode_barcode(&[]), 0);
    }

    #[test]
    fn sound_actions_mute_and_set_the_volume() {
        use crate::viewer::tab::transport::TransportAction;
        let s = Sound::default();
        let muted = s.after(TransportAction::ToggleMute).unwrap();
        assert_eq!(
            muted,
            Sound {
                volume: 100,
                muted: true
            }
        );
        assert_eq!(muted.after(TransportAction::ToggleMute), Some(s));
        // Moving the volume unmutes; more than 100 is 100.
        assert_eq!(
            muted.after(TransportAction::SetVolume(40)),
            Some(Sound {
                volume: 40,
                muted: false
            })
        );
        assert_eq!(s.after(TransportAction::SetVolume(200)).unwrap().volume, 100);
        assert_eq!(s.after(TransportAction::TogglePlay), None);

        let mut settings = svr_core::settings::Settings::default();
        assert_eq!(Sound::from_settings(&settings), s);
        Sound {
            volume: 25,
            muted: true,
        }
        .store(&mut settings);
        assert_eq!((settings.video_volume, settings.video_muted), (25, true));
        settings.video_volume = 250;
        assert_eq!(Sound::from_settings(&settings).volume, 100);
    }

    #[test]
    fn fit_keeps_the_aspect_ratio() {
        let view = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 900.0));
        let r = fit(view, egui::vec2(584.0, 480.0));
        assert!((r.height() - 900.0).abs() < 0.01);
        assert!((r.width() / r.height() - 584.0 / 480.0).abs() < 0.001);
        assert_eq!(r.center(), view.center());
        assert_eq!(fit(view, egui::vec2(0.0, 1.0)), view);
    }

    #[test]
    fn a_missing_player_asks_for_its_seek_again() {
        let info = RenderInfo {
            start_frame: -123,
            frame_count: 100,
            fps: 60,
            verified: true,
            padded_head: 0,
            padded_tail: 0,
        };
        let mut v = VideoSource::new(PathBuf::from("/nowhere.mp4"), &info);
        v.clock(false, 1.0);
        v.render_frame(10);
        // No player: the seek was dropped, so the next tick asks for it again.
        v.render_frame(10);
        assert_eq!(v.sync.take_commands(), Vec::new());
        assert_eq!(v.shown(), None);
        assert!(!v.is_settled(10));
    }
}
