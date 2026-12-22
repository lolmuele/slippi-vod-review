//! Pokémon Stadium's big screen: what it shows over the match (worked out once, on the loader
//! thread, by the game's rules in [`svr_render3d::big_screen`]) and the pictures it shows. Its
//! views of the match are the frame before, as in the game: the screen in the screen shows an
//! older one again.

use super::follow::{self, CameraSetup};
use super::{fighters, puppets};
use crate::viewer::sources::twod::frames::GameFrames;
use eframe::glow;
use glam::{Mat3, Mat4, Vec3};
use svr_core::Frame;
use svr_render3d::big_screen::{self, Letters, Match, Now, Rules, Shows};
use svr_render3d::camera::{Bounds, Camera};
use svr_render3d::gamecam::{SCREEN_ASPECT, projection_for};
use svr_render3d::gx::texture::Rgba;
use svr_render3d::hsd::archive::Archive;
use svr_render3d::stadium::{Event, NORMAL};
use svr_render3d_gl::{Picture, Screen};

/// Action states of a dead fighter (`DeadDown` to the last `DeadUp...`).
const DEAD: std::ops::RangeInclusive<u16> = 0..=10;
/// Where a fighter's camera bone is while planning is looked up every so many frames.
const LOOKED_UP: usize = 8;
/// A picture this many frames old is still taken for the frame before (when frames are skipped).
const STILL_NEW: Frame = 10;

/// What the screen shows over the whole match.
pub struct Program {
    rules: Rules,
    letters: Letters,
    cues: Vec<(i32, Shows)>,
}

/// The replay's transformation events.
pub fn events(game: &GameFrames) -> Vec<Event> {
    let e = game.stage_events.stadium.iter();
    e.map(|s| (s.frame, s.event, s.kind)).collect()
}

impl Program {
    /// Plan the match `game` (Pokémon Stadium, seen by the camera of `setup`).
    pub fn new(
        stage: &Archive,
        dol: &[u8],
        game: &GameFrames,
        setup: &CameraSetup,
        bounds: &Bounds,
    ) -> Option<Program> {
        let rules = Rules::read(stage)?;
        let letters = Letters::from_dol(dol)?;
        let players: Vec<_> = game
            .players
            .iter()
            .enumerate()
            .filter(|p| !p.1.follower)
            .collect();
        let ports: Vec<u8> = players.iter().map(|p| p.1.port).collect();
        let mut defeats = Vec::new();
        if players.len() > 2 {
            for (_, t) in &players {
                let out = (1..t.len()).find(|&i| {
                    let stocks = |i| t.at(i).map(|s| s.stocks);
                    stocks(i) == Some(0) && stocks(i - 1).is_some_and(|n| n > 0)
                });
                if let Some(f) = out.and_then(|i| i32::try_from(i).ok()) {
                    defeats.push((game.first + f, t.port));
                }
            }
        }
        // for every frame, a bit for each port that a close-up can show
        let mut seen = Vec::new();
        let mut above = vec![[0.0, 8.0]; players.len()];
        follow::run(setup, game, 0, game.index(game.last), |i, cam| {
            let (fov, aspect) = projection_for(cam.fov, SCREEN_ASPECT);
            let camera = Camera::looking(cam.shown_eye(), cam.shown_interest(), fov, bounds);
            let view_proj = camera.view_projection(aspect);
            let mut bits = 0u8;
            for ((track, t), above) in players.iter().zip(&mut above) {
                let Some(s) = t.at(i).filter(|s| !DEAD.contains(&s.state)) else {
                    continue;
                };
                if i % LOOKED_UP == 0
                    && let Some(at) = camera_bone(setup.fighters, game, *track, i)
                {
                    *above = [at.x - s.x, at.y - s.y];
                }
                let at = Vec3::new(s.x + above[0], s.y + above[1], 0.0);
                if place(view_proj, SCREEN_ASPECT, at)
                    .and_then(big_screen::close_up)
                    .is_some()
                {
                    bits |= 1 << (t.port & 7);
                }
            }
            seen.push(bits);
        });
        let cues = big_screen::cues(
            &rules,
            &Match {
                first: game.first,
                last: game.last,
                ports: &ports,
                transformations: &events(game),
                defeats: &defeats,
            },
            |frame, port| {
                seen.get(game.index(frame))
                    .is_some_and(|b| b & (1 << (port & 7)) != 0)
            },
        );
        Some(Program { rules, letters, cues })
    }

    pub fn at(&self, frame: Frame) -> Shows {
        big_screen::at(&self.cues, frame)
    }

    /// The picture with text on `frame`, if that is what it shows.
    pub fn text(&self, stage: &Archive, game: &GameFrames, frame: Frame) -> Option<Rgba> {
        let i = game.index(frame);
        let field = events(game)
            .iter()
            .rfind(|e| e.0 <= frame && e.1 >= 5)
            .map_or(NORMAL, |e| e.2);
        let players = game.players.iter().filter(|t| !t.follower);
        let now = Now {
            field,
            players: players
                .filter_map(|t| t.at(i).map(|s| (t.port, s.character, s.stocks)))
                .collect(),
            clock: big_screen::clock(game.time_limit, frame),
        };
        big_screen::text(&self.letters, stage, self.at(frame), &now)
    }

    /// What to show on `frame`, seen through `view_proj` in a viewport of `aspect`; `bones`: where
    /// the ports' camera bones are.
    pub fn view(
        &self,
        stage: &Archive,
        game: &GameFrames,
        frame: Frame,
        (view_proj, aspect): (Mat4, f32),
        bones: &[(u8, Vec3)],
    ) -> View {
        let shows = self.at(frame);
        let live = match shows {
            Shows::Wide => Some(big_screen::WIDE),
            Shows::Close(port) => {
                let bone = bones.iter().find(|b| b.0 == port).map(|b| b.1);
                bone.and_then(|b| place(view_proj, aspect, b))
                    // (it may be a little nearer to the edge than planned)
                    .map(|[x, y]| [x.clamp(62.0, 578.0), y.clamp(40.0, 440.0)])
                    .and_then(big_screen::close_up)
            }
            _ => None,
        };
        View {
            frame,
            text: live.is_none().then(|| self.text(stage, game, frame)).flatten(),
            live,
            color: self.rules.tint,
        }
    }
}

/// Where fighter `track`'s camera bone is on frame index `i`.
fn camera_bone(fighters: &[fighters::Fighter], game: &GameFrames, track: usize, i: usize) -> Option<Vec3> {
    let t = game.players.get(track)?;
    let s = t.at(i)?;
    let f = fighters
        .iter()
        .find(|f| f.track == track && f.character == s.character)?;
    let puppet = puppets::puppet(f, t, game.first, i, &|_| None)?;
    let place =
        Mat4::from_translation(Vec3::new(s.x, s.y, 0.0)) * Mat4::from_rotation_y(puppets::turned(f, t, i));
    f.assets.camera_point(&f.assets.placed(&puppet, place))
}

/// Where `at` is in the game's picture (640 by 480, from the top left), which is as big as fits
/// in the middle of a viewport of `aspect`.
fn place(view_proj: Mat4, aspect: f32, at: Vec3) -> Option<[f32; 2]> {
    let p = view_proj * at.extend(1.0);
    if p.w <= 0.0 {
        return None;
    }
    let [w, h] = fit(aspect);
    Some([320.0 + 320.0 * p.x / p.w / w, 240.0 - 240.0 * p.y / p.w / h])
}

/// How much of a viewport of `aspect` the game's 4:3 picture takes, across and down.
fn fit(aspect: f32) -> [f32; 2] {
    let r = aspect.max(0.01) / SCREEN_ASPECT;
    [(1.0 / r).min(1.0), r.min(1.0)]
}

/// The screen on one frame.
#[derive(Clone, Debug)]
pub struct View {
    frame: Frame,
    text: Option<Rgba>,
    /// The part of the match's picture (640 by 480) it shows: left, top, width, height.
    live: Option<[f32; 4]>,
    color: [f32; 3],
}

/// The pictures' GL objects.
#[derive(Default)]
pub struct ScreenGpu {
    text: Option<Picture>,
    /// The match as it was before the frame shown, and that frame.
    before: Option<(Frame, Picture)>,
    /// The frame drawn last.
    drawn: Option<(Frame, Picture)>,
    failed: bool,
}

/// What must be drawn before the frame itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    /// Nothing: this frame was shown already, or its picture is at hand.
    Nothing,
    /// The frame drawn last becomes the picture.
    Last,
    /// The scene, for want of an older one.
    Scene,
}

fn need(frame: Frame, before: Option<Frame>, drawn: Option<Frame>) -> Need {
    if before == Some(frame) {
        Need::Nothing
    } else if drawn.is_some_and(|d| d < frame && frame - d <= STILL_NEW) {
        Need::Last
    } else {
        Need::Scene
    }
}

impl ScreenGpu {
    pub fn take(&mut self) -> Vec<Picture> {
        self.failed = true;
        let live = [self.before.take(), self.drawn.take()];
        let live = live.into_iter().flatten().map(|p| p.1);
        live.chain(self.text.take()).collect()
    }

    fn make(&mut self, gl: &glow::Context) -> Option<Picture> {
        if self.failed {
            return None;
        }
        Picture::new(gl)
            .inspect_err(|e| {
                eprintln!("3D view: nothing on the big screen: {e}");
                self.failed = true;
            })
            .ok()
    }

    /// Get the pictures for `view` ready. `viewport`: left, bottom, width and height in pixels;
    /// `paint` draws the scene there.
    pub fn prepare(
        &mut self,
        gl: &glow::Context,
        view: &View,
        viewport: [i32; 4],
        paint: impl FnOnce(Option<Screen>),
    ) {
        if let Some(text) = &view.text {
            if self.text.is_none() {
                self.text = self.make(gl);
            }
            if let Some(p) = &mut self.text {
                p.set(gl, text);
            }
        }
        if view.live.is_none() {
            return;
        }
        let of = |p: &Option<(Frame, Picture)>| p.as_ref().map(|p| p.0);
        match need(view.frame, of(&self.before), of(&self.drawn)) {
            Need::Nothing => {}
            Need::Last => {
                std::mem::swap(&mut self.before, &mut self.drawn);
                if let Some(b) = &mut self.before {
                    b.0 = view.frame;
                }
            }
            Need::Scene => {
                paint(None);
                let old = self.before.take().map(|p| p.1);
                if let Some(mut p) = old.or_else(|| self.make(gl)) {
                    p.copy(gl, middle(viewport));
                    self.before = Some((view.frame, p));
                }
            }
        }
    }

    pub fn screen(&self, view: &View) -> Option<Screen<'_>> {
        if let Some([x, y, w, h]) = view.live {
            let (_, picture) = self.before.as_ref()?;
            // (the copy's lowest row comes first)
            let map = Mat3::from_cols(
                Vec3::new(w / 640.0, 0.0, 0.0),
                Vec3::new(0.0, -h / 480.0, 0.0),
                Vec3::new(x / 640.0, 1.0 - y / 480.0, 1.0),
            );
            return Some(Screen {
                picture,
                map,
                color: view.color,
            });
        }
        view.text.as_ref()?;
        Some(Screen {
            picture: self.text.as_ref()?,
            map: Mat3::IDENTITY,
            color: [1.0; 3],
        })
    }

    /// Keep what was drawn for the next frame.
    pub fn keep(&mut self, gl: &glow::Context, view: &View, viewport: [i32; 4]) {
        if view.live.is_none() {
            return;
        }
        let old = self.drawn.take().map(|p| p.1);
        if let Some(mut p) = old.or_else(|| self.make(gl)) {
            p.copy(gl, middle(viewport));
            self.drawn = Some((view.frame, p));
        }
    }
}

/// The game's picture in a viewport.
fn middle([x, y, w, h]: [i32; 4]) -> [i32; 4] {
    let [fw, fh] = fit(w as f32 / h.max(1) as f32);
    let (pw, ph) = ((w as f32 * fw) as i32, (h as f32 * fh) as i32);
    [x + (w - pw) / 2, y + (h - ph) / 2, pw, ph]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_picture_is_in_the_middle() {
        assert_eq!(middle([10, 20, 640, 480]), [10, 20, 640, 480]);
        assert_eq!(middle([0, 0, 1000, 480]), [180, 0, 640, 480]);
        assert_eq!(middle([0, 0, 640, 600]), [0, 60, 640, 480]);
        // a point at the edge of the game's picture
        let p = place(Mat4::IDENTITY, 2.0 * SCREEN_ASPECT, Vec3::new(0.5, 0.0, 0.0)).unwrap();
        assert!((p[0] - 640.0).abs() < 0.01 && (p[1] - 240.0).abs() < 0.01);
    }

    #[test]
    fn the_picture_is_the_frame_before() {
        assert_eq!(need(100, None, None), Need::Scene);
        assert_eq!(need(100, None, Some(99)), Need::Last);
        assert_eq!(need(100, Some(100), Some(100)), Need::Nothing);
        // after a jump, forward or back
        assert_eq!(need(500, Some(100), Some(100)), Need::Scene);
        assert_eq!(need(50, Some(100), Some(100)), Need::Scene);
    }
}
