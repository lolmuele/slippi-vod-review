//! The game's own HUD from `IfAll.dat` (from the Melee decompilation, `if/ifstatus.c`,
//! `ifstock.c`, `iftime.c`, `if_2F6E.c`, `ifnametag.c`, `ifmagnify.c`, `if_2FD9.c`; our own code):
//! each player's percent over the emblem of its series, the stock icons, the clock, "Ready" and
//! "GO!", the marks over the players' heads, and the lens with the arrow for who is out of the
//! picture.
//!
//! [`Hud`] holds the models of a match's players, always the same meshes in the same order;
//! [`Hud::pose`] shows what a [`Show`] says.

use crate::LoadError;
use crate::anim::rest_pose;
use crate::effects::{Changes, EffectModel, PosedEffect, PreparedEffect};
use crate::hsd::aobj::{load_anim_joint, load_mat_anim_joint, pointer_array};
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::load_joint;
use crate::iso::GameFiles;
use crate::model::{Textures, WorldMesh};
use crate::pose::pose;
use crate::stage::StageFile;
use glam::{Mat4, Vec2, Vec3};

pub const FILE: &str = "IfAll.dat";

/// The game's picture, which all places are given in (from the top left).
pub const PICTURE: [f32; 2] = [640.0, 480.0];
/// Players the HUD of a match has room for.
pub const SLOTS: u8 = 4;

/// The joints of the layout (`ScInfDmg_scene_data`'s model) that say where the four players'
/// percents and the clock go.
const FIRST_SPOT: usize = 2;
const CLOCK_SPOT: usize = 13;
/// The emblem is a little to the right of its percent.
const EMBLEM_RIGHT: f32 = 0.25;

/// The digits and the percent sign, by their joints.
const HUNDREDS: usize = 1;
const TENS: usize = 2;
const ONES: usize = 3;
const SIGN: usize = 4;
/// How far a 1 lets the others move up to it.
const NARROW: f32 = 0.5069;
/// The percent goes from white to this dark red at 300 %.
const DARKEST: [f32; 3] = [80.0 / 255.0, 0.0, 0.0];
const DARKEST_AT: f32 = 300.0;

/// A hit shakes the digits for so many frames...
pub const SHAKES: i32 = 9;
/// ...by this much per percent of damage, at least and at most this much, and this on top.
const SHAKE: f32 = 0.1014;
const SHAKE_MOST: f32 = 1.5207;
const SHAKE_ON_TOP: f32 = 0.2028;

/// A lost stock's percent bursts: the digits fly up and to the sides, and fall.
const FLY_SIDE: [f32; 2] = [0.3041, 0.6083];
const FLY_UP: [f32; 2] = [1.2165, 0.811];
const FALL: f32 = 0.2028;
const GONE_BELOW: f32 = -100.0;

/// The icons shown one by one; more stocks are one icon and a number.
const ICONS: usize = 5;
/// Icons there are for each costume.
const ICONS_EACH: u16 = 30;
const FIRST_ICON: usize = 1;
/// The coins (never shown here) and the number: "x", its last and its first digit.
const COINS: usize = 8;
const COUNT: [usize; 3] = [14, 15, 16];
/// The frame of a lost icon's animation it ends on.
const LOST: u8 = 10;
/// What bursts out of a lost icon (a particle generator of the common effects).
pub const LOST_SPARKS: u32 = 0xF7;

/// The clock's joints: hours (never shown), minutes, seconds, hundredths.
const HOURS: [usize; 3] = [1, 3, 4];
const CLOCK_DIGITS: [[usize; 2]; 3] = [[5, 6], [9, 10], [7, 8]];

/// Which of `ScInfCnt_scene_models` are "Ready" and "GO!".
const READY: usize = 3;
const GO: usize = 4;

/// How big the marks over the heads are.
const TAG_SCALE: f32 = 10.0;
/// How far below its height over a fighter's place a mark is.
pub const TAG_LOWER: f32 = 2.5;

/// How far from the middle of the picture the lens stays, in pixels, and what a pixel is there.
const LENS_AT: Vec2 = Vec2::new(252.7, 162.7);
const LENS_PIXEL: Vec2 = Vec2::new(0.09125, 0.1);
/// The lens shows this much to each side of a fighter whose camera box has a depth of
/// [`LENS_FOR`].
const LENS_REACH: f32 = 6.4;
const LENS_FOR: f32 = 8.0;
/// Where the arrows at the edges of the picture are, and how far apart.
const EDGE_X: f32 = 25.0;
const EDGE_APART: f32 = 2.6;

/// How the meshes are seen ([`Hud::groups`]): the marks through [`tag_view`], the rest through
/// [`view`]; each lens is a group of its own from [`LENSES`] on (it shows a picture of its own).
pub const MAIN: u8 = 0;
pub const TAGS: u8 = 1;
pub const LENSES: u8 = 2;

/// Where the game's camera for the HUD stands and what it sees through.
const EYE: f32 = 64.0;
const FOV: f32 = 41.539;
const ASPECT: f32 = 1.216_667;

/// World to camera space, and to a viewport the game's picture takes `fit` of (across, down).
pub fn view(fit: [f32; 2]) -> (Mat4, Mat4) {
    let view = crate::camera::look_at(Vec3::new(0.0, 0.0, EYE), Vec3::ZERO, Vec3::Y);
    let seen = crate::camera::perspective(FOV.to_radians(), ASPECT, 1.0, 3500.0) * view;
    (view, fitted(fit) * seen)
}

/// The same for the marks, whose places are the picture's pixels (y up, below 0).
pub fn tag_view(fit: [f32; 2]) -> (Mat4, Mat4) {
    let half = Vec2::from(PICTURE) / 2.0;
    let middle = Mat4::from_translation(Vec3::new(-half.x, half.y, 0.0));
    let flat = Mat4::from_scale(Vec3::new(1.0 / half.x, 1.0 / half.y, -1.0 / 1000.0));
    (middle, fitted(fit) * flat * middle)
}

fn fitted([x, y]: [f32; 2]) -> Mat4 {
    Mat4::from_scale(Vec3::new(x, y, 1.0))
}

/// The icon and emblem of a character (its character select id) in a costume.
pub fn icon(character: u8, costume: u8) -> Option<u16> {
    let own = match character {
        0..=18 => character,
        // (Sheik's is the last one)
        19 => 25,
        20..=25 => character - 1,
        _ => return None,
    };
    Some(u16::from(own) + u16::from(costume) * ICONS_EACH)
}

/// Which picture the mark over a head is: "P1" to "P4" in the colour of the port or team
/// (0 red, 1 blue, 2 green), "CP" for the computer.
fn tag_frame(port: u8, team: Option<u8>, human: bool) -> f32 {
    // (red, blue, yellow, green)
    let color = match (team, human) {
        (Some(0), _) => 0,
        (Some(1), _) => 1,
        (Some(2), _) => 3,
        (_, false) => 2,
        _ => port.min(SLOTS - 1),
    };
    let row = if human { port.min(SLOTS - 1) } else { SLOTS };
    f32::from(row * 4 + color)
}

/// The players' colours in the executable (`gm_80160968`), by [`crate::shield::color_index`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors([[f32; 3]; 9]);

impl Colors {
    const AT: u32 = 0x803B_7864;

    pub fn from_dol(dol: &[u8]) -> Option<Colors> {
        let secs = crate::motion::sections(dol).ok()?;
        let c = crate::motion::read(dol, &secs, Colors::AT, 36)?
            .as_chunks::<4>()
            .0;
        let unit = |v: u8| f32::from(v) / 255.0;
        Some(Colors(std::array::from_fn(|k| {
            c.get(k)
                .map_or([1.0; 3], |c| [unit(c[0]), unit(c[1]), unit(c[2])])
        })))
    }
}

/// A player of the match.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Player {
    pub port: u8,
    /// Its colour ([`crate::shield::color_index`]).
    pub color: u8,
    pub team: Option<u8>,
    pub human: bool,
    /// The emblem's picture ([`icon`] in the first costume).
    pub emblem: u16,
}

/// How a player's percent shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Digits {
    /// It comes in (0) or is healed (1), so many frames ago.
    Shown { animation: usize, age: f32 },
    /// Burst with a lost stock, so many frames ago.
    Flying(i32),
}

/// What the HUD shows of a player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    pub percent: u16,
    /// What the digits say: a frame behind the number itself, whose colour and spacing show at
    /// once.
    pub written: u16,
    pub digits: Digits,
    /// A hit of so many percent shakes it.
    pub shake: Option<f32>,
    /// The dice of the shaking and flying (the game's own aren't in the replay).
    pub seed: u32,
    pub icon: u16,
    pub stocks: u8,
    /// How many frames ago each of the first icons' stock was lost, if it was.
    pub lost: [Option<i32>; ICONS],
    /// Where the mark over its head points, in the picture.
    pub tag: Option<[f32; 2]>,
    /// Where it is when it is out of the picture.
    pub lens: Option<[f32; 2]>,
    /// Where it was a frame ago, if it was out of the picture then: the arrows at the picture's
    /// sides are that far behind.
    pub edge: Option<[f32; 2]>,
}

/// What shows on a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Show {
    /// By the players the HUD was made for.
    pub players: Vec<Option<Status>>,
    /// Minutes, seconds, hundredths.
    pub clock: Option<[u32; 3]>,
    /// Frames since "Ready" and "GO!" began.
    pub ready: Option<f32>,
    pub go: Option<f32>,
    /// The last five seconds in place of the clock: how many of them are over, and the frames
    /// since the last.
    pub countdown: Option<(usize, f32)>,
    /// Frames since the match began (for what blinks).
    pub age: f32,
}

/// What a model is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Lens(usize),
    Ready,
    Clock,
    Edge(usize),
    Emblem(usize),
    Percent(usize),
    Stocks(usize),
    Go,
    Countdown,
    Tag(usize),
}

/// A model with each of its animations.
#[derive(Debug)]
struct Piece {
    part: Part,
    animations: Vec<PreparedEffect>,
}

/// The HUD of a match.
#[derive(Debug)]
pub struct Hud {
    players: Vec<Player>,
    colors: Colors,
    pieces: Vec<Piece>,
    pub textures: Textures,
    spots: [Vec3; SLOTS as usize],
    clock: Vec3,
}

impl Hud {
    pub fn load(files: &mut GameFiles, players: Vec<Player>) -> std::result::Result<Hud, LoadError> {
        let bytes = files.read(FILE).map_err(|e| LoadError::read(FILE, e))?;
        let colors = files.read_dol().ok().and_then(|d| Colors::from_dol(&d));
        let colors = colors.unwrap_or(Colors([[1.0; 3]; 9]));
        let made = Archive::parse(&bytes).and_then(|a| Hud::new(&a, players, colors));
        made.map_err(|source| LoadError::Damaged {
            file: FILE.to_owned(),
            source,
        })
    }

    pub fn new(a: &Archive, mut players: Vec<Player>, colors: Colors) -> Result<Hud> {
        players.retain(|p| p.port < SLOTS);
        let mut textures = Textures::default();
        let layout = models(a, None)?;
        let layout = load_joint(
            a,
            a.ptr(*layout.first().ok_or_else(missing)?)?.ok_or_else(missing)?,
        )?;
        let places = pose(&layout, &rest_pose(&layout), Mat4::IDENTITY);
        let spot = |j: usize| places.get(j).map(|m| m.w_axis.truncate()).ok_or_else(missing);
        let mut pieces = Vec::new();
        // in the order the game draws them
        let each = || 0..players.len();
        let count = "ScInfCnt_scene_models";
        let list = each()
            .map(|k| (Part::Lens(k), "lupe", 0))
            .chain([
                (Part::Ready, count, READY),
                (Part::Clock, "ScInfTim_scene_models", 0),
            ])
            .chain(each().map(|k| (Part::Edge(k), "Stc_rarwmdls", 0)))
            .chain(each().flat_map(|k| {
                [
                    (Part::Emblem(k), "DmgMrk_scene_models", 0),
                    (Part::Percent(k), "DmgNum_scene_models", 0),
                    (Part::Stocks(k), "Stc_scemdls", 0),
                ]
            }))
            .chain([(Part::Go, count, GO), (Part::Countdown, "tdsce", 0)])
            .chain(each().map(|k| (Part::Tag(k), "ScInfPnm_scene_models", 0)));
        for (part, name, n) in list {
            let at = *models(a, Some(name))?.get(n).ok_or_else(missing)?;
            let animations = animations(a, at, &mut textures)?;
            pieces.push(Piece { part, animations });
        }
        Ok(Hud {
            players,
            colors,
            pieces,
            textures,
            spots: [
                spot(FIRST_SPOT)?,
                spot(FIRST_SPOT + 1)?,
                spot(FIRST_SPOT + 2)?,
                spot(FIRST_SPOT + 3)?,
            ],
            clock: spot(CLOCK_SPOT)?,
        })
    }

    pub fn players(&self) -> &[Player] {
        &self.players
    }

    /// How each mesh is seen ([`MAIN`], [`TAGS`], [`LENSES`] and on).
    pub fn groups(&self) -> Vec<u8> {
        let of = |p: &Piece| match p.part {
            Part::Tag(_) => TAGS,
            Part::Lens(k) => LENSES + k as u8,
            _ => MAIN,
        };
        let each = self.pieces.iter();
        each.flat_map(|p| {
            let n = p.animations.first().map_or(0, |m| m.prepared.meshes.len());
            std::iter::repeat_n(of(p), n)
        })
        .collect()
    }

    /// All its meshes, whatever shows of them, in [`Hud::pose`]'s order.
    pub fn meshes(&self) -> Vec<WorldMesh> {
        self.pose(&Show::default()).meshes
    }

    /// Player `k`'s place at the bottom of the picture.
    fn spot(&self, k: usize) -> Vec3 {
        let port = self.players.get(k).map_or(0, |p| usize::from(p.port));
        self.spots.get(port).copied().unwrap_or_default()
    }

    /// Where player `k`'s stock icon `n` is.
    pub fn icon_place(&self, k: usize, n: usize) -> Option<Vec3> {
        let piece = self.pieces.iter().find(|p| p.part == Part::Stocks(k))?;
        let at = Mat4::from_translation(self.spot(k));
        let joints = piece.animations.first()?.joints(0.0, at);
        Some(joints.get(FIRST_ICON + n)?.w_axis.truncate())
    }

    pub fn pose(&self, show: &Show) -> PosedEffect {
        let mut out = PosedEffect::default();
        for piece in &self.pieces {
            let one = self.shown(piece, show);
            let Some(first) = piece.animations.first() else {
                continue;
            };
            let one = one.unwrap_or_else(|| {
                let mut p = first.pose(0.0, Mat4::IDENTITY);
                p.visible.iter_mut().for_each(|v| *v = false);
                p
            });
            out.meshes.extend(one.meshes);
            out.visible.extend(one.visible);
        }
        out
    }

    /// `piece` as `show` has it, if it does.
    fn shown(&self, piece: &Piece, show: &Show) -> Option<PosedEffect> {
        let first = piece.animations.first()?;
        let status = |k: usize| *show.players.get(k)?;
        let color = |k: usize| {
            let c = self.players.get(k).map_or(0, |p| usize::from(p.color));
            self.colors.0.get(c).copied().unwrap_or([1.0; 3])
        };
        let at = Mat4::from_translation;
        match piece.part {
            Part::Ready => show.ready.map(|age| first.pose(age, Mat4::IDENTITY)),
            Part::Go => show.go.map(|age| first.pose(age, Mat4::IDENTITY)),
            Part::Clock => show.clock.map(|c| clock(first, c, at(self.clock))),
            Part::Countdown => {
                let (n, age) = show.countdown?;
                Some(piece.animations.get(n)?.pose(age, at(self.clock)))
            }
            Part::Emblem(k) => {
                status(k)?;
                let emblem = f32::from(self.players.get(k)?.emblem);
                let mut p = first.pose(emblem, at(self.spot(k) + Vec3::X * EMBLEM_RIGHT));
                paint(&mut p.meshes, color(k));
                Some(p)
            }
            Part::Percent(k) => percent(piece, &status(k)?, at(self.spot(k))),
            Part::Stocks(k) => Some(stocks(first, &status(k)?, at(self.spot(k)))),
            Part::Tag(k) => {
                let [x, y] = status(k)?.tag?;
                let p = self.players.get(k)?;
                let place = at(Vec3::new(x, -y, 0.0)) * Mat4::from_scale(Vec3::splat(TAG_SCALE));
                Some(first.pose(tag_frame(p.port, p.team, p.human), place))
            }
            Part::Lens(k) => {
                let (to, place, _) = lens_place(status(k)?.lens?);
                let turn = |j: usize, s: &mut crate::anim::Srt| {
                    if j == 1 {
                        s.rot[2] = to.y.atan2(to.x);
                    }
                };
                let changes = Changes {
                    joints: &turn,
                    ..Changes::default()
                };
                let mut p = first.pose_with(0.0, at(place), &changes);
                // (the picture in it is the second mesh of the lens)
                for m in &mut p.meshes {
                    let picture = m.material.textures.iter().any(Option::is_some);
                    m.material.screen = picture;
                    if !picture {
                        paint(std::slice::from_mut(m), color(k));
                    }
                }
                Some(p)
            }
            Part::Edge(k) => {
                let side = |k: usize| {
                    let human = self.players.get(k)?.human;
                    let (_, _, side) = lens_place(status(k)?.edge?);
                    side.filter(|_| human)
                };
                let mine = side(k)?;
                let same = |k: &usize| side(*k) == Some(mine);
                let n = (0..self.players.len()).filter(same).count();
                let above = (0..k).filter(same).count();
                let y = EDGE_APART * (above as f32 - (n as f32 - 1.0) / 2.0);
                let turn = if mine > 0.0 { std::f32::consts::PI } else { 0.0 };
                let place = at(Vec3::new(EDGE_X * mine, y, 0.0)) * Mat4::from_rotation_z(turn);
                let mut p = first.pose(show.age, place);
                paint(&mut p.meshes, color(k));
                Some(p)
            }
        }
    }
}

fn missing() -> HsdError {
    HsdError::Malformed("a part of the HUD is missing".into())
}

/// The models called `name` (`None`: the layout's).
fn models(a: &Archive, name: Option<&str>) -> Result<Vec<u32>> {
    match name {
        Some(name) => pointer_array(a, Some(a.public(name).ok_or_else(missing)?)),
        None => pointer_array(a, a.ptr(a.public("ScInfDmg_scene_data").ok_or_else(missing)?)?),
    }
}

/// A model (`DynamicModelDesc`: joints, then lists of joint and material animations) with each
/// of its animations.
fn animations(a: &Archive, at: u32, textures: &mut Textures) -> Result<Vec<PreparedEffect>> {
    let tree = load_joint(a, a.ptr(at)?.ok_or_else(missing)?)?;
    let joints = pointer_array(a, a.ptr(at + 4)?)?;
    let materials = pointer_array(a, a.ptr(at + 8)?)?;
    let n = joints.len().max(materials.len()).max(1);
    let one = |k: usize| {
        let model = EffectModel {
            index: 0,
            frames: 0.0,
            tree: tree.clone(),
            anims: match joints.get(k) {
                Some(&o) => load_anim_joint(a, o)?,
                None => Vec::new(),
            },
            mat_anims: match materials.get(k) {
                Some(&o) => load_mat_anim_joint(a, o)?,
                None => Vec::new(),
            },
            emits: Vec::new(),
        };
        PreparedEffect::new(a, model, textures)
    };
    (0..n).map(one).collect()
}

fn paint(meshes: &mut [WorldMesh], [r, g, b]: [f32; 3]) {
    for m in meshes {
        let a = m.material.diffuse[3];
        m.material.diffuse = [r, g, b, a];
    }
}

/// Digit `n` (from the last) of `v`.
fn digit(v: u32, n: u32) -> u32 {
    v / 10u32.pow(n) % 10
}

/// The colour a percent shows in.
fn percent_color(percent: u16) -> [f32; 3] {
    let t = (f32::from(percent) / DARKEST_AT).clamp(0.0, 1.0);
    DARKEST.map(|v| v * t + (1.0 - t))
}

/// How far each digit of `v` moves up to the ones beside it: by joint, hundreds first.
fn closer(v: u32) -> [f32; 4] {
    let narrow = |n| if digit(v, n) == 1 { NARROW } else { 0.0 };
    let (ones, tens, hundreds) = (narrow(0), narrow(1), narrow(2));
    [ones + 2.0 * tens + hundreds, ones + tens, 0.0, -ones]
}

/// Where digit `n` is `t` frames after the percent burst, from its place.
fn flown(seed: u32, n: u32, t: i32) -> Vec2 {
    let dice = |k| crate::chain::dice(seed, n, k);
    let side = if n.is_multiple_of(2) { 1.0 } else { -1.0 };
    let v = Vec2::new(
        side * (FLY_SIDE[0] + FLY_SIDE[1] * dice(0)),
        FLY_UP[0] + FLY_UP[1] * dice(1),
    );
    let t = t.clamp(0, 1000) as f32;
    v * t - Vec2::Y * (FALL * t * (t - 1.0) / 2.0)
}

/// How a hit of `damage` percent shakes digit `n`.
fn shaken(seed: u32, n: u32, damage: f32) -> Vec2 {
    let most = (SHAKE * damage).clamp(SHAKE, SHAKE_MOST);
    let one = |k| {
        let v = most * (2.0 * crate::chain::dice(seed, n, k) - 1.0);
        v + SHAKE_ON_TOP.copysign(v)
    };
    Vec2::new(one(2), one(3))
}

fn percent(piece: &Piece, s: &Status, place: Mat4) -> Option<PosedEffect> {
    let v = u32::from(s.percent.min(999));
    let written = u32::from(s.written.min(999));
    let (animation, age) = match s.digits {
        Digits::Shown { animation, age } => (animation, age),
        Digits::Flying(_) => (0, f32::MAX),
    };
    let model = piece.animations.get(animation)?;
    let close = closer(v);
    let move_digit = |j: usize, srt: &mut crate::anim::Srt| {
        let Some(n) = j.checked_sub(HUNDREDS).filter(|n| *n < 4) else {
            return;
        };
        let by = match (s.digits, s.shake) {
            (Digits::Flying(t), _) => Vec2::X * close[n] + flown(s.seed, n as u32, t),
            (_, Some(damage)) => shaken(s.seed, n as u32, damage),
            _ => Vec2::X * close[n],
        };
        srt.trans[0] += by.x;
        srt.trans[1] += by.y;
    };
    let shown = |j: usize, shown: bool| match j {
        HUNDREDS => v >= 100,
        TENS => v >= 10,
        _ => shown,
    };
    let texture = |j: usize| match j {
        HUNDREDS => Some(2.0 * digit(written, 2) as f32),
        TENS => Some(2.0 * digit(written, 1) as f32),
        ONES => Some(2.0 * digit(written, 0) as f32),
        SIGN => Some(0.0),
        _ => None,
    };
    let changes = Changes {
        joints: &move_digit,
        shown: &shown,
        materials: &texture,
        clocks: &|_| None,
    };
    let mut p = model.pose_with(age, place, &changes);
    paint(&mut p.meshes, percent_color(s.percent));
    if matches!(s.digits, Digits::Flying(_)) {
        for (m, visible) in p.meshes.iter().zip(&mut p.visible) {
            *visible &= m.origin[1] > GONE_BELOW;
        }
    }
    Some(p)
}

fn stocks(model: &PreparedEffect, s: &Status, place: Mat4) -> PosedEffect {
    let many = usize::from(s.stocks) > ICONS;
    let left = u32::from(s.stocks.min(99));
    // (an icon going, by the frame of its animation)
    let gone = |n: usize| -> Option<f32> {
        let left = if many { 1 } else { usize::from(s.stocks) };
        if n < left {
            return Some(0.0);
        }
        let since = s.lost.get(n).copied().flatten().filter(|_| !many)?;
        (0..i32::from(LOST))
            .contains(&since)
            .then_some((since + 1) as f32)
    };
    let slot = |j: usize| j.checked_sub(FIRST_ICON);
    let clocks = |j: usize| slot(j).filter(|n| *n < ICONS).and_then(gone);
    let shown = |j: usize, _: bool| match j {
        0 => true,
        j if (FIRST_ICON..FIRST_ICON + ICONS).contains(&j) => slot(j).and_then(gone).is_some(),
        j if j == COUNT[0] || j == COUNT[2] => many,
        j if j == COUNT[1] => many && left >= 10,
        _ => false,
    };
    let (first, last) = if left >= 10 {
        (left / 10, left % 10)
    } else {
        (left, 0)
    };
    let materials = |j: usize| match j {
        j if j < COINS => Some(f32::from(s.icon)),
        j if j == COUNT[1] => Some(last as f32),
        j if j == COUNT[2] => Some(first as f32),
        _ => None,
    };
    let changes = Changes {
        joints: &|_, _| {},
        shown: &shown,
        materials: &materials,
        clocks: &clocks,
    };
    model.pose_with(0.0, place, &changes)
}

fn clock(model: &PreparedEffect, time: [u32; 3], place: Mat4) -> PosedEffect {
    let materials = |j: usize| {
        CLOCK_DIGITS.iter().zip(time).find_map(|(joints, v)| {
            let n = joints.iter().position(|k| *k == j)?;
            Some(digit(v, 1 - n as u32) as f32)
        })
    };
    let changes = Changes {
        shown: &|j, shown| shown && !HOURS.contains(&j),
        materials: &materials,
        ..Changes::default()
    };
    model.pose_with(0.0, place, &changes)
}

/// Which way who is at `at` in the picture lies from its middle (y up), where its lens goes,
/// and the side of the picture it is at (−1 left, 1 right).
fn lens_place(at: [f32; 2]) -> (Vec2, Vec3, Option<f32>) {
    let to = Vec2::new(at[0].trunc() - 320.0, 240.0 - at[1].trunc());
    let share = to.abs() / LENS_AT;
    let most = share.max_element();
    let edge = if most > 0.0 {
        to / most
    } else {
        Vec2::new(0.0, -LENS_AT.y)
    };
    let place = edge * LENS_PIXEL;
    let side = (share.x >= share.y && share.x > 0.0).then(|| to.x.signum());
    (to, place.extend(0.0), side)
}

/// How far to each side of a fighter its lens shows, by the depth of its camera box.
pub fn lens_reach(depth: f32) -> f32 {
    LENS_REACH * depth / LENS_FOR
}

/// What the lens has behind the fighter: nine colours over the camera's limits, from the top
/// left (`grGroundParam` +0xB8), mixed between the corners of the quarter it is in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Backdrop([[f32; 3]; 9]);

impl Backdrop {
    const AT: u32 = 0xB8;
    pub const BLACK: Backdrop = Backdrop([[0.0; 3]; 9]);

    pub fn read(stage: &StageFile) -> Option<Backdrop> {
        let a = &stage.archive;
        let at = a.public("grGroundParam")? + Backdrop::AT;
        let mut out = [[0.0; 3]; 9];
        for (k, c) in out.iter_mut().enumerate() {
            let [r, g, b, _] = a.rgba(at + 4 * k as u32).ok()?;
            *c = [r, g, b];
        }
        Some(Backdrop(out))
    }

    /// The colour behind who is at `at`.
    pub fn color(&self, at: Vec2, limits: &crate::stage::Rect2) -> [f32; 3] {
        let share = |v: f32, from: f32, to: f32| {
            let s = 2.0 * (v - from) / (to - from);
            if s.is_finite() { s.clamp(0.0, 2.0) } else { 1.0 }
        };
        let (x, y) = (
            share(at.x, limits.left, limits.right),
            share(at.y, limits.top, limits.bottom),
        );
        let (i, j) = ((x as usize).min(1), (y as usize).min(1));
        let (u, v) = (x - i as f32, y - j as f32);
        let c = |i: usize, j: usize| Vec3::from(self.0[j * 3 + i]);
        let row = |j| c(i, j).lerp(c(i + 1, j), u);
        row(j).lerp(row(j + 1), v).to_array()
    }
}

/// When the mark over a fighter's head shows (`ftLib_80086F4C`): actions start a countdown and
/// it shows once that is over, until the next action.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TagRules {
    /// The launch speed of a unit of knockback, and the slowest that gets a mark.
    speed: f32,
    fast: f32,
    /// The countdown of a knockback that sends flying, and of standing, crouching and hanging
    /// from a ledge.
    flying: u32,
    still: u32,
}

/// A fighter's countdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TagTimer(u32);

impl TagRules {
    /// From the fighters' common data (`ftLoadCommonData` → +0x100, +0x5E8 to +0x5F0).
    pub fn read(plco: &Archive) -> Option<TagRules> {
        let data = plco.ptr(plco.public("ftLoadCommonData")?).ok()??;
        let count = |o: u32| plco.u32(data.checked_add(o)?).ok().filter(|n| *n < 10_000);
        let number = |o: u32| plco.f32(data.checked_add(o)?).ok().filter(|v| v.is_finite());
        Some(TagRules {
            speed: number(0x100)?,
            fast: number(0x5E8)?,
            flying: count(0x5EC)?,
            still: count(0x5F0)?,
        })
    }

    /// The frame after `t` in the action `state`, which began on it if `new`, by a hit of
    /// `knockback` if it was one. `runs`: neither in hitlag nor without control.
    pub fn step(&self, t: TagTimer, state: u16, new: bool, knockback: f32, runs: bool) -> TagTimer {
        if new {
            return match state {
                // star KOs, the respawn platform, in someone's egg, spat out as a star
                4..=6 | 9..=12 | 277 | 290 | 291 | 331 | 332 => TagTimer(1),
                87..=91 if knockback * self.speed >= self.fast => TagTimer(self.flying),
                14 | 39 | 252 => TagTimer(self.still),
                // waiting on the platform, second jumps, crouching on, lying, hanging, bouncing
                // off a wall
                13 | 27 | 28 | 40 | 183 | 184 | 191 | 192 | 247 | 248 | 253 => t,
                _ => TagTimer(0),
            };
        }
        if runs && t.0 > 1 { TagTimer(t.0 - 1) } else { t }
    }
}

impl TagTimer {
    pub fn shows(self) -> bool {
        self.0 == 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_by_character_and_costume() {
        assert_eq!(icon(2, 0), Some(2));
        assert_eq!(icon(20, 1), Some(49));
        assert_eq!(icon(19, 0), Some(25));
        assert_eq!(icon(18, 2), Some(78));
        assert_eq!(icon(33, 0), None);
    }

    #[test]
    fn marks_by_port_team_and_kind() {
        assert_eq!(tag_frame(0, None, true), 0.0);
        assert_eq!(tag_frame(1, None, true), 5.0);
        assert_eq!(tag_frame(3, None, true), 15.0);
        assert_eq!(tag_frame(2, Some(2), true), 11.0);
        assert_eq!(tag_frame(2, None, false), 18.0);
        assert_eq!(tag_frame(2, Some(1), false), 17.0);
    }

    #[test]
    fn percents_darken_and_ones_are_narrow() {
        assert_eq!(percent_color(0), [1.0; 3]);
        assert_eq!(percent_color(300), DARKEST);
        assert_eq!(percent_color(900), DARKEST);
        assert_eq!(closer(0), [0.0, 0.0, 0.0, -0.0]);
        assert_eq!(closer(111), [4.0 * NARROW, 2.0 * NARROW, 0.0, -NARROW]);
        assert_eq!(closer(17), [2.0 * NARROW, NARROW, 0.0, 0.0]);
    }

    #[test]
    fn digits_fly_up_and_fall_and_shakes_are_bounded() {
        for n in 0..4 {
            assert_eq!(flown(7, n, 0), Vec2::ZERO);
            assert!(flown(7, n, 3).y > 0.0 && flown(7, n, 60).y < GONE_BELOW);
            for damage in [1.0, 20.0, 200.0] {
                let s = shaken(3, n, damage).abs();
                assert!(s.min_element() >= SHAKE_ON_TOP && s.max_element() <= SHAKE_MOST + SHAKE_ON_TOP);
            }
        }
        assert!(flown(7, 0, 5).x > 0.0 && flown(7, 1, 5).x < 0.0);
    }

    #[test]
    fn the_lens_stays_at_the_edge() {
        let (to, at, side) = lens_place([-100.0, 240.0]);
        assert_eq!((to, side), (Vec2::new(-420.0, 0.0), Some(-1.0)));
        assert!((at.x + 252.7 * 0.09125).abs() < 1e-4 && at.y == 0.0);
        let (_, at, side) = lens_place([330.0, -500.0]);
        assert!(side.is_none() && (at.y - 16.27).abs() < 1e-4 && at.x > 0.0);
    }

    #[test]
    fn the_backdrop_is_mixed_between_its_corners() {
        let mut c = [[0.0; 3]; 9];
        c[0] = [1.0; 3];
        c[4] = [0.5; 3];
        let limits = crate::stage::Rect2 {
            left: -100.0,
            right: 100.0,
            top: 100.0,
            bottom: -100.0,
        };
        let at = |x, y| Backdrop(c).color(Vec2::new(x, y), &limits)[0];
        assert_eq!(at(-300.0, 300.0), 1.0);
        assert_eq!(at(0.0, 0.0), 0.5);
        assert_eq!(at(-50.0, 100.0), 0.5);
        assert_eq!(at(300.0, -300.0), 0.0);
    }

    #[test]
    fn marks_show_once_an_action_has_lasted() {
        let r = TagRules {
            speed: 0.03,
            fast: 3.0,
            flying: 4,
            still: 50,
        };
        let hit = |state, frames, from, knockback| {
            let start = r.step(from, state, true, knockback, true);
            (1..frames).fold(start, |t, _| r.step(t, state, false, knockback, true))
        };
        let run = |state, frames, from| hit(state, frames, from, 120.0);
        assert!(!run(14, 49, TagTimer(0)).shows());
        assert!(run(14, 50, TagTimer(0)).shows());
        let flying = run(88, 4, TagTimer(0));
        assert!(flying.shows());
        // but not after a weak hit
        assert!(!hit(88, 30, TagTimer(0), 80.0).shows());
        // kept by a second jump, not by an attack
        assert!(run(27, 3, flying).shows() && !run(65, 3, flying).shows());
        // hitlag holds it
        let held = r.step(TagTimer(2), 88, false, 120.0, false);
        assert_eq!(held, TagTimer(2));
    }

    #[test]
    fn the_disc_has_a_hud() {
        let Some(mut files) = GameFiles::from_env() else {
            return;
        };
        let player = |port| Player {
            port,
            color: port,
            team: None,
            human: true,
            emblem: 2,
        };
        let hud = Hud::load(&mut files, vec![player(0), player(1)]).unwrap();
        let hidden = hud.pose(&Show::default());
        assert_eq!(hidden.meshes.len(), hud.groups().len());
        assert!(hidden.visible.iter().all(|v| !v));
        let status = Status {
            percent: 42,
            written: 42,
            digits: Digits::Shown {
                animation: 0,
                age: 100.0,
            },
            shake: None,
            seed: 1,
            icon: 2,
            stocks: 4,
            lost: [None; ICONS],
            tag: None,
            lens: None,
            edge: None,
        };
        let shown = hud.pose(&Show {
            players: vec![Some(status), None],
            ..Show::default()
        });
        // the emblem, two digits and the sign, four icons
        assert_eq!(shown.visible.iter().filter(|v| **v).count(), 8);
        // in the picture's bottom left corner
        let (_, seen) = view([1.0; 2]);
        for (m, _) in shown.meshes.iter().zip(&shown.visible).filter(|(_, v)| **v) {
            let p = seen.project_point3(Vec3::from(m.origin));
            assert!((-1.0..0.0).contains(&p.x) && (-1.0..0.0).contains(&p.y), "{p}");
        }
        let at = hud.icon_place(1, 3).unwrap();
        assert!(at.x > hud.icon_place(0, 3).unwrap().x);
    }
}
