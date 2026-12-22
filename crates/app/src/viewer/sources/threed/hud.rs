//! The game's HUD over the 3D view ([`svr_render3d::hud`]): what the replay says it shows on a
//! frame, the lens' pictures of who is out of the picture, and the players' names under their
//! percents as Slippi writes them.

use super::fighters::{Fighter, FighterGpu};
use super::screen::{fit, place};
use super::shade::Caster;
use crate::viewer::sources::twod::frames::{GameFrames, PlayerState, PlayerTrack};
use eframe::egui::{Color32, ColorImage, Painter, Rect, TextureHandle, TextureOptions, pos2, vec2};
use eframe::glow;
use glam::{Mat4, Vec3};
use svr_core::Frame;
use svr_render3d::big_screen;
use svr_render3d::effects::PosedEffect;
use svr_render3d::hsd::archive::Archive;
use svr_render3d::hud::{
    self, Backdrop, Digits, Hud, LENSES, MAIN, Player, Show, Status, TAGS, TagRules, TagTimer,
};
use svr_render3d::iso::GameFiles;
use svr_render3d::model::Pass;
use svr_render3d::shield::color_index;
use svr_render3d::sis::{self, Font, Strings};
use svr_render3d::stage::{Rect2, StageFile};
use svr_render3d_gl::{Canvas, Frame as GlFrame, Picture, Screen, StageRenderer, Style};

/// The frame "GO!" takes the place of "Ready" on (which begins with the scene, a frame before
/// the replay), how long it shows, and the height attribute of the marks over the heads.
const GO: Frame = -39;
const GO_SHOWS: f32 = 40.0;
const TAG_HEIGHT: u16 = 0xFC;
/// How far a percent's animation is on the frame it starts.
const FIRST_AGE: i32 = 2;
/// How many frames a percent takes to come in.
const COMES_IN: i32 = 30;
/// Coming back on the platform.
const REBIRTH: u16 = 12;
/// States in which nobody has a lens: dead, not in the game, and coming back on the platform.
const NO_LENS: std::ops::RangeInclusive<u16> = 0..=13;
/// The dead ones without a mark.
const NO_TAG: [std::ops::RangeInclusive<u16>; 2] = [0..=3, 11..=11];
/// The clock's last seconds are counted down in big numbers.
const LAST_SECONDS: u32 = 5;
/// How far a fighter's middle is above its feet, about.
const MIDDLE: f32 = 8.0;
/// The frames looked back for what a percent or an icon does.
const LOOK_BACK: i32 = 200;

/// The lens' picture in pixels (the game's is 64 square).
const LENS_SIZE: i32 = 256;

/// The HUD of a match and what it needs from the disc.
pub struct Program {
    hud: Hud,
    /// By the HUD's players: their track, and on which frames the mark over the head shows.
    tracks: Vec<(usize, Vec<bool>)>,
    backdrop: Backdrop,
    limits: Rect2,
    names: Vec<Option<ColorImage>>,
}

/// The HUD on a frame, ready to draw.
pub struct View {
    posed: PosedEffect,
    lenses: Vec<Lens>,
    fit: [f32; 2],
}

/// How the scene is seen: by this frame's camera and the last's, in a viewport of `aspect`.
#[derive(Clone, Copy)]
pub struct Seen {
    pub now: Mat4,
    pub last: Mat4,
    pub aspect: f32,
}

/// Someone out of the picture: the HUD's player, the model shown, and where from.
struct Lens {
    player: usize,
    fighter: usize,
    at: Vec3,
    reach: f32,
    behind: [f32; 3],
}

impl Program {
    /// Read the disc for the match `game` (on the loader thread); `None` (and a message) when it
    /// has no HUD we can show.
    pub fn load(
        files: &mut GameFiles,
        game: &GameFrames,
        stage: &StageFile,
        limits: Rect2,
    ) -> Option<Program> {
        let leaders = || {
            game.players
                .iter()
                .enumerate()
                .filter(|(_, t)| !t.follower && t.port < hud::SLOTS)
        };
        let players = leaders().map(|(_, t)| Player {
            port: t.port,
            color: color_index(t.port, t.team, !t.cpu),
            team: t.team,
            human: !t.cpu,
            emblem: t
                .first_state()
                .and_then(|s| hud::icon(emblem_of(s.character), 0))
                .unwrap_or_default(),
        });
        let made = Hud::load(files, players.collect());
        let hud = made
            .inspect_err(|e| eprintln!("3D view: not the game's HUD: {e}"))
            .ok()?;
        let common = files.read(svr_render3d::thrown::COMMON_FILE).ok();
        let rules = common.and_then(|b| TagRules::read(&Archive::parse(&b).ok()?));
        let tracks = leaders().map(|(k, t)| (k, tags(rules.as_ref(), t, game.first)));
        Some(Program {
            hud,
            tracks: tracks.collect(),
            backdrop: Backdrop::read(stage).unwrap_or(Backdrop::BLACK),
            limits,
            names: Names::load(files).map_or_else(Vec::new, |n| {
                leaders().map(|(_, t)| n.picture(t.name.as_deref()?)).collect()
            }),
        })
    }

    /// The HUD on `frame` over the scene as `seen`; `casters`: where the models shown are.
    pub fn view(
        &self,
        fighters: &[Fighter],
        game: &GameFrames,
        frame: Frame,
        seen: Seen,
        casters: &[(usize, Caster)],
    ) -> View {
        let i = game.index(frame);
        let aspect = seen.aspect;
        let fit = fit(aspect);
        let mut lenses = Vec::new();
        let mut players = Vec::new();
        // where a fighter with its middle at `at` in action `state` is seen, if out of the picture
        let away = |at: Vec3, state: u16| {
            let seen = place(seen.now, aspect, at).filter(|p| outside(*p, fit));
            seen.filter(|_| !NO_LENS.contains(&state))
        };
        let lens_from = GO + GO_SHOWS as i32;
        for (n, (track, tags)) in self.tracks.iter().enumerate() {
            let status = game.players.get(*track).and_then(|t| {
                let (mut status, s) = status(t, i, self.hud.players().get(n)?.port)?;
                let Some(s) = s else { return Some(status) };
                let model = |f: usize| fighters.get(f).is_some_and(|f| f.track == *track);
                let shown = casters.iter().find(|(f, _)| model(*f));
                if tags.get(i) == Some(&true) && s.stocks > 0 {
                    let f = fighters
                        .iter()
                        .find(|f| f.track == *track && f.character == s.character);
                    let up = f.and_then(|f| f.assets.attribute(TAG_HEIGHT)).unwrap_or(15.0);
                    // (the marks move before the camera does and before the fighters say where
                    // they are: both are the last frame's)
                    let b = i.checked_sub(1).and_then(|b| t.at(b)).unwrap_or(s);
                    let head = Vec3::new(b.x, b.y + up - hud::TAG_LOWER, 0.0);
                    status.tag = place(seen.last, aspect, head);
                }
                if frame - 1 > lens_from
                    && let Some(b) = i.checked_sub(1).and_then(|b| t.at(b))
                {
                    let middle = shown.map_or(Vec3::Y * MIDDLE, |(_, c)| c.at - Vec3::new(s.x, s.y, 0.0));
                    status.edge = away(middle + Vec3::new(b.x, b.y, 0.0), b.state);
                }
                if frame > lens_from
                    && let Some(&(fighter, c)) = shown
                    && let Some(at) = away(c.at, s.state)
                {
                    status.lens = Some(at);
                    lenses.push(Lens {
                        player: n,
                        fighter,
                        at: c.at,
                        // (the shadow reaches 1.2 times as far as the box is deep)
                        reach: hud::lens_reach(c.reach / 1.2),
                        behind: self.backdrop.color(c.at.truncate(), &self.limits),
                    });
                }
                Some(status)
            });
            players.push(status);
        }
        let (clock, countdown) = clock(game.time_limit, frame);
        let since = |start: Frame| (frame - start) as f32;
        let show = Show {
            players,
            clock,
            countdown,
            ready: (frame < GO).then(|| since(game.first - 1)),
            go: (frame >= GO).then(|| since(GO)).filter(|t| *t < GO_SHOWS),
            age: since(game.first),
        };
        View {
            posed: self.hud.pose(&show),
            lenses,
            fit,
        }
    }

    /// The icons lost lately: where each was, and how many frames ago.
    pub fn sparks(&self, game: &GameFrames, frame: Frame) -> Vec<(Vec3, i32)> {
        let i = game.index(frame);
        let mut out = Vec::new();
        for (n, (track, _)) in self.tracks.iter().enumerate() {
            let Some(t) = game.players.get(*track) else {
                continue;
            };
            for (icon, since) in lost(t, i).into_iter().enumerate() {
                // (made as the frame's particles had moved already: they show from the next)
                let since = since.map(|s| s - 1).filter(|s| *s >= 0);
                if let Some((since, at)) = since.zip(self.hud.icon_place(n, icon)) {
                    out.push((at, since));
                }
            }
        }
        out
    }

    /// Write the players' names over the view in `rect`; `textures` keeps their pictures.
    pub fn write_names(&self, painter: &Painter, rect: Rect, textures: &mut Vec<Option<TextureHandle>>) {
        if textures.len() != self.names.len() {
            let load = |n: &Option<ColorImage>| {
                let n = n.clone()?;
                Some(
                    painter
                        .ctx()
                        .load_texture("threed-name", n, TextureOptions::LINEAR),
                )
            };
            *textures = self.names.iter().map(load).collect();
        }
        let [w, h] = fit(rect.width() / rect.height().max(1.0));
        let pixel = vec2(rect.width() * w / 640.0, rect.height() * h / 480.0);
        let left_top = rect.center() - vec2(320.0, 240.0) * pixel;
        for (p, texture) in self.hud.players().iter().zip(textures.iter()) {
            let Some(t) = texture else { continue };
            let size = t.resolution_vec2() / Names::SHARP;
            let x = Names::FIRST_X + Names::APART * f32::from(p.port) - size.x / 2.0;
            let at = left_top + vec2(x, Names::Y) * pixel;
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(t.id(), Rect::from_min_size(at, size * pixel), uv, Color32::WHITE);
        }
    }
}

/// Whether a place in the game's picture is outside the viewport the picture takes `fit` of.
fn outside([x, y]: [f32; 2], fit: [f32; 2]) -> bool {
    let beyond = |v: f32, size: f32, fit: f32| {
        let v = (v.trunc() - size / 2.0) * fit / (size / 2.0);
        !(-1.0..1.0).contains(&v)
    };
    beyond(x, 640.0, fit[0]) || beyond(y, 480.0, fit[1])
}

/// Whose emblem a character has (Sheik: Zelda's).
fn emblem_of(character: u8) -> u8 {
    if character == 19 { 18 } else { character }
}

/// The clock on `frame`, or the count of the last seconds: how many are over and the frames since.
fn clock(limit: Option<u32>, frame: Frame) -> (Option<[u32; 3]>, Option<(usize, f32)>) {
    let Some(limit) = limit else {
        return (None, None);
    };
    // (the frame the clock is at 5 seconds and 0 hundredths)
    let last = limit
        .checked_sub(LAST_SECONDS)
        .and_then(|s| i32::try_from(s * 60).ok());
    match last.map(|l| frame - l) {
        Some(since) if since >= 0 => {
            let second = (since / 60).min(LAST_SECONDS as i32 - 1);
            (None, Some((second as usize, (since - second * 60) as f32)))
        }
        _ => (Some(big_screen::clock(Some(limit), frame)), None),
    }
}

/// How many frames ago each of the first icons' stock was lost, of those lost lately.
fn lost(t: &PlayerTrack, i: usize) -> [Option<i32>; 5] {
    let mut out = [None; 5];
    let stocks = |j: usize| t.at(j).map(|s| s.stocks);
    for since in 0..=LOOK_BACK {
        let Some(j) = i.checked_sub(since as usize).filter(|j| *j > 0) else {
            break;
        };
        // (coming back they are made anew)
        let came = |j: usize| t.at(j).is_some_and(|s| s.state == REBIRTH);
        if let (Some(b), Some(a)) = (stocks(j - 1), stocks(j))
            && a < b
            && let Some(slot) = out.get_mut(usize::from(a))
        {
            slot.get_or_insert(since);
        }
        if came(j) && !came(j - 1) {
            break;
        }
    }
    out
}

/// What the HUD shows of the player of track `t` on frame index `i` (its mark and lens aside), and
/// its state then, if it is in the game.
fn status(t: &PlayerTrack, i: usize, port: u8) -> Option<(Status, Option<&PlayerState>)> {
    let s = t.at(i);
    // (who is out of the match leaves the emblem)
    let last = s.or_else(|| (0..i.min(t.len())).rev().find_map(|j| t.at(j)))?;
    let mut digits = None;
    let mut percent = last.percent;
    let mut written = percent;
    let mut shake = None;
    for since in 0..=LOOK_BACK {
        let Some(j) = i.checked_sub(since as usize) else {
            break;
        };
        let (Some(now), Some(before)) = (t.at(j), j.checked_sub(1).and_then(|b| t.at(b))) else {
            if t.at(j).is_some() {
                let age = (since + FIRST_AGE) as f32;
                digits.get_or_insert(Digits::Shown { animation: 0, age });
                break;
            }
            continue;
        };
        if now.stocks < before.stocks {
            digits = Some(Digits::Flying(since));
            percent = before.percent;
            written = percent;
            break;
        }
        if now.state == REBIRTH && before.state != REBIRTH {
            let age = (since + FIRST_AGE) as f32;
            digits.get_or_insert(Digits::Shown { animation: 0, age });
            break;
        }
        if since == 0 {
            written = before.percent;
        }
        let (a, b) = (whole(now.percent), whole(before.percent));
        if a > b && since < hud::SHAKES {
            shake.get_or_insert(f32::from(a - b));
        }
        if a < b && since < COMES_IN {
            let age = (since + 1) as f32;
            digits.get_or_insert(Digits::Shown { animation: 1, age });
        }
    }
    let flying = match digits {
        Some(Digits::Flying(since)) => since,
        _ => 0,
    };
    let status = Status {
        percent: whole(percent),
        written: whole(written),
        digits: digits.unwrap_or(Digits::Shown {
            animation: 0,
            age: LOOK_BACK as f32,
        }),
        shake,
        // (the same all through a fall, new on every frame of a shake)
        seed: (i as u32).wrapping_sub(flying as u32).wrapping_mul(8) + u32::from(port),
        icon: hud::icon(last.character, t.costume).unwrap_or_default(),
        stocks: last.stocks,
        lost: lost(t, i),
        tag: None,
        lens: None,
        edge: None,
    };
    Some((status, s))
}

fn whole(percent: f32) -> u16 {
    percent.clamp(0.0, 999.0) as u16
}

/// On which frames the mark over a fighter's head shows.
fn tags(rules: Option<&TagRules>, t: &PlayerTrack, first: Frame) -> Vec<bool> {
    let start = usize::try_from(GO - first).unwrap_or(0);
    let mut timer = TagTimer::default();
    let mut before: Option<PlayerState> = None;
    (0..t.len())
        .map(|i| {
            let Some(s) = t.at(i) else {
                before = None;
                return false;
            };
            let same = before.is_some_and(|b| b.state == s.state && b.state_age <= s.state_age);
            if let Some(r) = rules {
                // (a hit's action counts down its hitstun, .4 frames for a unit of knockback)
                let knockback = s.misc / 0.4;
                timer = r.step(timer, s.state, !same, knockback, i >= start && s.hitlag <= 0.0);
            }
            before = Some(*s);
            let hidden = NO_TAG.iter().any(|r| r.contains(&s.state));
            !hidden && (i < start || timer.shows())
        })
        .collect()
}

/// How Slippi writes names under the percents: in the game's font, on a dark box.
struct Names {
    font: Font,
    strings: Archive,
}

impl Names {
    /// A pixel of the game's picture is so many of a name's.
    const SHARP: f32 = 4.0;
    /// The middle of the first player's name and how far apart they are, and their top.
    const FIRST_X: f32 = 100.5;
    const APART: f32 = 151.5;
    const Y: f32 = 451.0;
    const HEIGHT: f32 = 14.0;
    /// The letters' size, and the longest a name gets.
    const SCALE: f32 = 0.35;
    const LONGEST: f32 = 97.0;
    /// What the first and the last letter's cells leave free, in the font's pixels.
    const EMPTY: f32 = 15.0;
    /// The box is so many times as wide as the name would be, and at most so wide.
    const BOX: f32 = 1.62;
    const WIDEST: f32 = 126.0;
    /// How dark the box is.
    const DARK: f32 = 0.5;

    fn load(files: &mut GameFiles) -> Option<Names> {
        Some(Names {
            font: Font::from_dol(&files.read_dol().ok()?)?,
            strings: Archive::parse(&files.read("SdIntro.dat").ok()?).ok()?,
        })
    }

    fn picture(&self, name: &str) -> Option<ColorImage> {
        let strings = Strings::new(&self.strings, "SIS_IntroData")?;
        let bytes = self.font.encode(name);
        let scale = Names::SCALE * Names::SHARP;
        let look = sis::Look {
            size: [4000.0, Names::HEIGHT * Names::SHARP],
            scale: [scale, scale],
            color: [255; 3],
            align: 0,
            kerning: true,
            fitting: false,
        };
        let mut glyphs = sis::made(&self.font, strings, &bytes, look, true);
        let ends = |k: usize| glyphs.iter().map(move |g| g.quad[k]);
        let (from, to) = (ends(0).reduce(f32::min)?, ends(2).reduce(f32::max)?);
        let (top, bottom) = (ends(1).reduce(f32::min)?, ends(3).reduce(f32::max)?);
        let long = (to - from - Names::EMPTY * scale).max(1.0);
        let squeeze = (Names::LONGEST * Names::SHARP / long).min(1.0);
        let width = (Names::BOX * long).min(Names::WIDEST * Names::SHARP).ceil();
        let side = (width - (to - from) * squeeze) / 2.0;
        let height = Names::HEIGHT * Names::SHARP;
        let down = (height - (bottom - top)) / 2.0 - top;
        for g in &mut glyphs {
            for x in [0, 2] {
                g.quad[x] = (g.quad[x] - from) * squeeze + side;
                g.quad[x + 1] += down;
            }
        }
        let (w, h) = (width as u32, height as u32);
        let drawn = sis::draw(&self.font, strings, &glyphs, w, h);
        let px = drawn.pixels.as_chunks::<4>().0.iter().map(|p| {
            let light = f32::from(p[0]) / 255.0;
            let alpha = light + Names::DARK * (1.0 - light);
            Color32::from_rgba_premultiplied(p[0], p[0], p[0], (alpha * 255.0).round() as u8)
        });
        Some(ColorImage::new([w as usize, h as usize], px.collect()))
    }
}

/// The HUD's GL objects.
#[derive(Default)]
pub struct HudGpu {
    renderer: Option<StageRenderer>,
    /// Where a lens' fighter is drawn, and by player what it shows.
    canvas: Option<Canvas>,
    lenses: Vec<Option<Picture>>,
    failed: bool,
}

impl HudGpu {
    pub fn take(&mut self) -> (Option<StageRenderer>, Option<Canvas>, Vec<Picture>) {
        self.failed = true;
        let lenses = std::mem::take(&mut self.lenses);
        (
            self.renderer.take(),
            self.canvas.take(),
            lenses.into_iter().flatten().collect(),
        )
    }

    fn make(&mut self, gl: &glow::Context, program: &Program) -> Result<(), String> {
        let hud = &program.hud;
        let mut r = StageRenderer::new(gl, &hud.meshes(), &hud.textures.images)?;
        r.set_groups(&hud.groups());
        self.renderer = Some(r);
        self.canvas = Some(Canvas::new(gl, LENS_SIZE, LENS_SIZE)?);
        for _ in hud.players() {
            self.lenses.push(Some(Picture::new(gl)?));
        }
        Ok(())
    }

    /// Draw `view` over the scene; `lit` lights who is in a lens, `sprites` draws the sparks
    /// with the HUD's camera.
    pub fn draw(
        &mut self,
        gl: &glow::Context,
        program: &Program,
        view: &View,
        (fighters, lit): (Option<&FighterGpu>, &Style),
        height: f32,
        sprites: impl FnOnce(&GlFrame),
    ) {
        if self.renderer.is_none()
            && !self.failed
            && let Err(e) = self.make(gl, program)
        {
            eprintln!("3D view: can't draw the HUD: {e}");
            self.failed = true;
        }
        let (Some(r), Some(canvas)) = (&mut self.renderer, &self.canvas) else {
            return;
        };
        r.update_vertices(gl, &view.posed.meshes);
        r.update_materials(&view.posed.meshes.iter().map(|m| m.material).collect::<Vec<_>>());
        r.set_visible(&view.posed.visible);
        for l in &view.lenses {
            let Some(Some(picture)) = self.lenses.get_mut(l.player) else {
                continue;
            };
            let outer = canvas.begin(gl, l.behind);
            if let Some(f) = fighters {
                let frame = l.frame();
                for pass in Pass::ALL {
                    f.paint_one(gl, &frame, pass, lit, l.fighter);
                }
            }
            picture.copy(gl, [0, 0, LENS_SIZE, LENS_SIZE]);
            canvas.end(gl, outer);
        }
        svr_render3d_gl::clear_depth(gl);
        let seen = |(view, view_proj)| GlFrame {
            view,
            view_proj,
            height,
        };
        let (tags, main) = (seen(hud::tag_view(view.fit)), seen(hud::view(view.fit)));
        let style = Style::lit(lit.lighting);
        r.paint_group(gl, &tags, &style, TAGS);
        for (n, picture) in self.lenses.iter().enumerate() {
            let screen = picture.as_ref().map(|picture| Screen {
                picture,
                // (the copy's lowest row comes first)
                map: glam::Mat3::from_cols(Vec3::X, Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 1.0)),
                color: [1.0; 3],
            });
            r.paint_group(gl, &main, &Style { screen, ..style }, LENSES + n as u8);
        }
        r.paint_group(gl, &main, &style, MAIN);
        sprites(&main);
    }
}

impl Lens {
    /// Straight at the fighter, without perspective.
    fn frame(&self) -> GlFrame {
        let r = self.reach.max(0.1);
        let view = Mat4::from_translation(-Vec3::new(self.at.x, self.at.y, 300.0));
        let flat = Mat4::from_scale(Vec3::new(1.0 / r, 1.0 / r, -1.0 / 1000.0));
        GlFrame {
            view_proj: flat * view,
            view,
            height: LENS_SIZE as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(states: &[(u16, f32, u8)]) -> PlayerTrack {
        let one = |&(state, percent, stocks): &(u16, f32, u8)| PlayerState {
            present: true,
            state,
            percent,
            stocks,
            ..PlayerState::default()
        };
        PlayerTrack::for_tests(states.iter().map(one).collect())
    }

    #[test]
    fn percents_come_in_shake_and_burst() {
        let mut states = vec![(14, 0.0, 4); 60];
        states.extend([(88, 12.5, 4); 20]);
        states.extend([(0, 0.0, 3); 40]);
        states.extend([(12, 0.0, 3); 20]);
        let t = track(&states);
        let at = |i| status(&t, i, 0).unwrap().0;
        assert_eq!(
            at(0).digits,
            Digits::Shown {
                animation: 0,
                age: 2.0
            }
        );
        assert_eq!(at(59).shake, None);
        assert_eq!((at(60).shake, at(60).percent), (Some(12.0), 12));
        // (the digits themselves change a frame later)
        assert_eq!((at(60).written, at(61).written), (0, 12));
        assert_eq!((at(68).shake, at(69).shake), (Some(12.0), None));
        assert_ne!(at(60).seed, at(61).seed);
        // a lost stock: the last percent flies off, its icon goes
        assert_eq!((at(83).digits, at(83).percent), (Digits::Flying(3), 12));
        assert_eq!(at(83).lost, [None, None, None, Some(3), None]);
        assert_eq!(at(83).seed, at(90).seed);
        let back = at(121);
        assert_eq!(
            back.digits,
            Digits::Shown {
                animation: 0,
                age: 3.0
            }
        );
        assert_eq!((back.percent, back.lost), (0, [None; 5]));
    }

    #[test]
    fn who_is_out_keeps_the_emblem() {
        let mut states: Vec<_> = track(&[(14, 50.0, 1), (0, 0.0, 0)])
            .at(0)
            .copied()
            .into_iter()
            .collect();
        states.push(PlayerState {
            stocks: 0,
            state: 0,
            ..states[0]
        });
        states.push(PlayerState::default());
        let t = PlayerTrack::for_tests(states);
        let (s, now) = status(&t, 2, 1).unwrap();
        assert!(now.is_none() && s.stocks == 0);
        assert_eq!(s.digits, Digits::Flying(1));
    }

    #[test]
    fn the_last_seconds_are_counted_down() {
        assert_eq!(clock(None, 100), (None, None));
        assert_eq!(clock(Some(480), -50), (Some([8, 0, 0]), None));
        assert_eq!(clock(Some(480), 475 * 60 - 1).0, Some([0, 5, 2]));
        assert_eq!(clock(Some(480), 475 * 60), (None, Some((0, 0.0))));
        assert_eq!(clock(Some(480), 476 * 60 + 5), (None, Some((1, 5.0))));
        assert_eq!(clock(Some(480), 480 * 60).1, Some((4, 60.0)));
    }

    #[test]
    fn who_is_beyond_the_view_is_outside() {
        assert!(outside([-1.0, 100.0], [1.0, 1.0]) && !outside([0.0, 0.0], [1.0, 1.0]));
        // a wider view shows more at the sides
        assert!(!outside([-100.0, 100.0], [0.7, 1.0]) && outside([-150.0, 100.0], [0.7, 1.0]));
        assert!(outside([100.0, 480.0], [0.7, 1.0]));
    }

    #[test]
    fn marks_show_until_go() {
        let t = track(&[(14, 0.0, 4); 200]);
        let shown = tags(None, &t, -123);
        assert!(shown[0] && shown[83] && !shown[84]);
    }
}
