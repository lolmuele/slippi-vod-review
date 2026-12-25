//! The game's match camera (its "standard" mode), ported from the Melee decompilation
//! (`doldecomp/melee`: `src/melee/cm/camera.c`, the fighter side in `ft/ftcamera.c`, the stage
//! side in `gr/stage.c` and `gr/ground.c`). The owner allowed the decompilation for the camera
//! on 2026-12-11 (plan.md's decision log); this is our own code written from it, with the
//! camera's tuning constants restated below. The per-stage values (`grGroundParam`, the camera
//! points) and the per-fighter camera boxes are read from the user's files at run time.
//!
//! Each frame the game moves every fighter's *subject* (a point and a box around it), frames
//! the subjects' boxes, works out where it would like to look from and at, keeps that view
//! inside the stage's camera limits, and then moves a share of the way there. [`GameCamera`]
//! does the same, one [`GameCamera::step`] a frame.
//!
//! Screen shakes ("quakes") play the stage's `quake_model_set` ([`QuakeModel`]). Left out: the
//! pause and 1P-mode cameras, items with a camera box.

use crate::script::Event;
use crate::stage::Rect2;
use glam::{Vec2, Vec3};

/// The aspect ratio the game's projection uses (its 640 × 480 picture is shown as 4:3).
pub const GAME_ASPECT: f32 = 1.217_333_3;
/// The aspect ratio the game's picture is shown at.
pub const SCREEN_ASPECT: f32 = 4.0 / 3.0;

/// The camera's tuning constants (the decompilation's `cm_803BCCA0`, by its field offsets).
mod k {
    /// Added to the framed box's height before it turns the camera up or down (+0x08).
    pub const PITCH_BASE: f32 = -30.0;
    /// The up/down turn's limits, degrees (+0x0C, +0x10).
    pub const PITCH_MAX: f32 = 5.0;
    pub const PITCH_MIN: f32 = -7.0;
    /// The sideways turn's limits, degrees (+0x14, +0x18).
    pub const YAW_MAX: f32 = 17.5;
    pub const YAW_MIN: f32 = -17.5;
    /// How far the up/down turn looks at the box's top rather than its middle: this share below
    /// a spread of `BIAS_NEAR`, that share above `BIAS_FAR`, in between in proportion
    /// (+0x1C, +0x20, +0x24, +0x28).
    pub const BIAS_LOW: f32 = 0.0;
    pub const BIAS_HIGH: f32 = 0.0682;
    pub const BIAS_NEAR: f32 = 60.0;
    pub const BIAS_FAR: f32 = 120.0;
    /// The share of the way the look-at point moves a frame: `FOLLOW_SLOW` below a spread of
    /// `FOLLOW_NEAR`, `FOLLOW_FAST` above `FOLLOW_FAR` (+0x2C, +0x30, +0x34, +0x38).
    pub const FOLLOW_SLOW: f32 = 0.05;
    pub const FOLLOW_FAST: f32 = 0.1;
    pub const FOLLOW_NEAR: f32 = 120.0;
    pub const FOLLOW_FAR: f32 = 900.0;
    /// The share of the way the eye moves a frame (+0x3C).
    pub const EYE_SPEED: f32 = 0.15;
    /// The share of the way the field of view moves a frame (+0x44).
    pub const FOV_SPEED: f32 = 0.1;
    /// How much a framed subject's box grows or shrinks a frame, per side.
    pub const BOX_SPEED: f32 = 0.5;
    /// Box sizes are multiplied by this for 1, 2, 3 and 4 framed subjects (more: 1).
    pub const CROWD: [f32; 5] = [0.0, 1.5, 1.32, 1.16, 1.0];
    /// The framed box's bottom is lowered by `LOWER + LOWER_FAR × t`, `t` going 0 → 1 as the
    /// eye's distance goes `LOWER_NEAR` → `LOWER_NEAR + LOWER_SPAN`.
    pub const LOWER: f32 = 10.0;
    pub const LOWER_FAR: f32 = 390.0;
    pub const LOWER_NEAR: f32 = 80.0;
    pub const LOWER_SPAN: f32 = 4920.0;
    /// Half the box framed when no subject is (around the stage's camera centre).
    pub const EMPTY_HALF: f32 = 40.0;
    /// Where the camera starts before its first frame (`Camera_Init`'s perspective description).
    pub const START_INTEREST: [f32; 3] = [0.0, 10.0, 0.0];
    pub const START_EYE: [f32; 3] = [0.0, 40.241_425, 300.241];
    pub const START_FOV: f32 = 30.0;
    /// A quake's offset is multiplied by this, then by the size of a pixel at the camera's
    /// distance (`Camera_ApplyQuake`).
    pub const QUAKE_SCALE: f32 = 10.0;
    /// ...and by a share that goes `QUAKE_NEAR` → `QUAKE_FAR` as the distance goes from the
    /// stage's nearest to its farthest (+0x54..+0x60).
    pub const QUAKE_NEAR: f32 = 1.0;
    pub const QUAKE_FAR: f32 = 0.6;
    /// The game's picture in pixels (its viewport).
    pub const VIEW_W: f32 = 640.0;
    pub const VIEW_H: f32 = 480.0;
}

/// A screen shake: the quake model's animations 1, 2 and 3, or the stage's own looping one
/// (animation 0), which a stage asks for on every frame it should shake (Pokémon Stadium while
/// its fields change).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quake {
    Small,
    Medium,
    Large,
    Loop,
}

impl Quake {
    /// The shake a script's command `e` asks for: three effects are no effects but these.
    pub fn asked(e: &Event) -> Option<Quake> {
        match e {
            Event::Gfx { id: 0x513, .. } => Some(Quake::Small),
            Event::Gfx { id: 0x514, .. } => Some(Quake::Medium),
            Event::Gfx { id: 0x515, .. } => Some(Quake::Large),
            _ => None,
        }
    }

    /// The shake of an explosion grown to `share` of its full size: PK Flash's and Din's Fire's
    /// (`din`), by how long they were held.
    pub fn of_blast(share: f32, din: bool) -> Option<Quake> {
        let (small, medium) = if din { (0.625, 0.8125) } else { (0.65, 0.85) };
        if share > medium || din && share == medium {
            Some(Quake::Medium)
        } else if share > small || din && share == small {
            Some(Quake::Small)
        } else {
            None
        }
    }
}

/// A stage's quake model (`quake_model_set`): per [`Quake`], the shake's offset on each frame
/// it lasts (its root joint's x and y); the looping one's frames repeat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuakeModel {
    pub small: Vec<Vec2>,
    pub medium: Vec<Vec2>,
    pub large: Vec<Vec2>,
    pub looping: Vec<Vec2>,
}

impl QuakeModel {
    fn shake(&self, q: Quake) -> &[Vec2] {
        match q {
            Quake::Small => &self.small,
            Quake::Medium => &self.medium,
            Quake::Large => &self.large,
            Quake::Loop => &self.looping,
        }
    }
}

/// Frames the looping quake goes on after the stage's last request (`Camera_RequestQuake`
/// sets 10 frames left, `Camera_UpdateQuakes` counts them down on the same frame).
const LOOP_FRAMES_LEFT: u32 = 10;

/// The looping quake while it plays.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Looping {
    /// Frames played.
    age: usize,
    /// Frames until it stops.
    left: u32,
}

/// A stage's camera settings: its camera limits and points, and `grGroundParam`'s camera
/// fields (named after what the game does with them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StageCamera {
    /// The box the camera keeps its subjects and its view inside.
    pub limits: Rect2,
    /// The camera's centre (point 148); the turns are measured from it.
    pub center: Vec2,
    /// The top blast zone (subjects of fighters in a star or screen KO are lifted to it).
    pub blast_top: f32,
    /// Vertical field of view, degrees (+0x08, a 16-bit integer).
    pub fov: f32,
    /// The camera's fixed look-down, degrees (+0x14, an integer; -10 on the legal stages).
    pub pan: f32,
    /// Degrees of up/down turn per unit the framed box is above the centre (+0x18).
    pub turn_y: f32,
    /// Degrees of sideways turn per unit the framed box is right of the centre (+0x1C).
    pub turn_x: f32,
    /// Subject boxes are multiplied by this (+0x20).
    pub track_ratio: f32,
    /// The front of a fighter's box is multiplied by this (+0x24).
    pub fixed_zoom: f32,
    /// The camera's speeds are multiplied by this (+0x28).
    pub track_smooth: f32,
    /// The eye stays this far from the stage plane, at least and at most (+0x0C, +0x10;
    /// integers).
    pub min_distance: f32,
    pub max_distance: f32,
}

impl StageCamera {
    /// The camera limits the game falls back to when a stage file lacks the camera points
    /// (`Ground_801C39C0`'s default; Pokémon Stadium's file has no centre point).
    pub const FALLBACK_LIMITS: Rect2 = Rect2 {
        left: -170.0,
        right: 170.0,
        top: 120.0,
        bottom: -60.0,
    };
    /// The top blast zone the game falls back to (`Ground_801C3BB4`'s default).
    pub const FALLBACK_BLAST_TOP: f32 = 200.0;

    /// Every value finite and in a sane range, the limits non-empty.
    pub fn sane(mut self) -> StageCamera {
        let d = StageCamera::default();
        let fix = |v: f32, lo: f32, hi: f32, or: f32| if v.is_finite() { v.clamp(lo, hi) } else { or };
        let l = self.limits;
        // (no stage is anywhere near this big)
        if ![l.left, l.right, l.top, l.bottom].iter().all(|v| v.abs() < 1e4)
            || l.right <= l.left
            || l.top <= l.bottom
        {
            self.limits = d.limits;
        }
        if !self.center.is_finite() {
            self.center = d.center;
        }
        self.blast_top = fix(self.blast_top, self.limits.top + 1.0, 1e5, self.limits.top + 80.0);
        self.fov = fix(self.fov, 5.0, 90.0, d.fov);
        self.pan = fix(self.pan, -45.0, 45.0, d.pan);
        self.turn_x = fix(self.turn_x, -10.0, 10.0, d.turn_x);
        self.turn_y = fix(self.turn_y, -10.0, 10.0, d.turn_y);
        self.track_ratio = fix(self.track_ratio, 0.01, 100.0, 1.0);
        self.fixed_zoom = fix(self.fixed_zoom, 0.01, 100.0, 1.0);
        self.track_smooth = fix(self.track_smooth, 0.01, 100.0, 1.0);
        self.min_distance = fix(self.min_distance, 1.0, 1e5, d.min_distance);
        self.max_distance = fix(
            self.max_distance,
            self.min_distance,
            1e5,
            d.max_distance.max(self.min_distance),
        );
        self
    }
}

impl Default for StageCamera {
    /// The values the game starts from before a stage sets its own (`Ground_801BFFB0`), with
    /// the fallback limits.
    fn default() -> Self {
        StageCamera {
            limits: StageCamera::FALLBACK_LIMITS,
            center: Vec2::ZERO,
            blast_top: StageCamera::FALLBACK_BLAST_TOP,
            fov: 30.0,
            pan: -10.0,
            turn_x: 0.2,
            turn_y: 0.2,
            track_ratio: 1.0,
            fixed_zoom: 1.0,
            track_smooth: 1.0,
            min_distance: 82.0,
            max_distance: 1000.0,
        }
    }
}

/// A fighter's camera box, from its data file (`ftData` +0x3C: six floats).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SubjectBox {
    /// How far above the fighter's position the subject's point is.
    pub y_offset: f32,
    /// How far the box reaches in front of the fighter, and behind (negative).
    pub front: f32,
    pub back: f32,
    /// How far it reaches up, and down (negative).
    pub up: f32,
    pub down: f32,
}

impl Default for SubjectBox {
    /// Most fighters' box.
    fn default() -> Self {
        SubjectBox {
            y_offset: 10.0,
            front: 22.0,
            back: -9.0,
            up: 16.0,
            down: -9.0,
        }
    }
}

impl SubjectBox {
    /// `None` for values a fighter file can't mean.
    pub fn checked(self) -> Option<SubjectBox> {
        let v = [self.y_offset, self.front, self.back, self.up, self.down];
        v.iter()
            .all(|x| x.is_finite() && x.abs() < 1000.0)
            .then_some(self)
    }
}

/// A subject's box around its point: left, right, up and down of it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Extents {
    left: f32,
    right: f32,
    up: f32,
    down: f32,
}

impl Extents {
    /// A fighter's box facing `facing` (the game tests for exactly +1).
    fn of(b: &SubjectBox, facing: f32, fixed_zoom: f32) -> Extents {
        let (left, right) = if facing == 1.0 {
            (b.back, b.front * fixed_zoom)
        } else {
            (-b.front * fixed_zoom, -b.back)
        };
        Extents {
            left,
            right,
            up: b.up,
            down: b.down,
        }
    }

    /// Each side moved [`k::BOX_SPEED`] toward `target`'s, or onto it when that close.
    fn ease(&mut self, target: &Extents) {
        let step = |v: &mut f32, t: f32| {
            let d = t - *v;
            if d > k::BOX_SPEED {
                *v += k::BOX_SPEED;
            } else if d < -k::BOX_SPEED {
                *v -= k::BOX_SPEED;
            } else {
                *v = t;
            }
        };
        step(&mut self.left, target.left);
        step(&mut self.right, target.right);
        step(&mut self.up, target.up);
        step(&mut self.down, target.down);
    }
}

/// What a fighter does to its subject on a frame (its action state's camera step).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Subject {
    /// Not framed: not in the game, or asleep between a KO and the respawn.
    Off,
    /// Left as it was (the blast-zone KO states: their camera step does nothing).
    Frozen,
    /// Follows the fighter at `pos` facing `facing` (+1 right).
    Track { pos: Vec2, facing: f32 },
    /// A star or screen KO: followed, then lifted to the top blast zone (`ftCamera_80076320`).
    Lifted { pos: Vec2, facing: f32 },
    /// The fighter appears (the match's start, a respawn): its box takes its full size at once.
    Spawn { pos: Vec2, facing: f32 },
    /// Only the subject's point moves, to `pos` (on the respawn platform: where it stops).
    Placed { pos: Vec2 },
    /// A stage's own subject at `point`, its box reaching `left` and `right` of it (negative
    /// left) and `up` and `down` (negative down); the box grows to that size like a fighter's.
    Area {
        point: Vec2,
        left: f32,
        right: f32,
        up: f32,
        down: f32,
    },
}

/// One subject's state.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SubjectState {
    framed: bool,
    point: Vec2,
    ext: Extents,
    target: Extents,
}

/// An item the camera frames on a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemSubject {
    /// The same for one item on all its frames.
    pub id: u32,
    pub pos: Vec2,
    /// Framed only near the middle of the camera's limits ([`crate::item::Framed::Inside`]).
    pub inside: bool,
}

/// How long an item that left the middle stays out of the picture (frames; the game counts
/// 600 down three times a frame).
const ITEM_LOCKOUT: u32 = 200;
/// The middle of the camera's limits where such an item is framed, as shares of their size.
const ITEM_INSIDE: std::ops::RangeInclusive<f32> = 0.35..=0.65;

/// An item's subject.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ItemState {
    id: u32,
    state: SubjectState,
    /// Frames until it may be framed again.
    lockout: u32,
}

impl ItemState {
    /// The item is at `it`'s place this frame (`Camera_8002928C`).
    fn follow(&mut self, it: &ItemSubject, l: &Rect2) {
        self.state.point = it.pos;
        if !it.inside {
            self.state.framed = true;
            return;
        }
        self.lockout = self.lockout.saturating_sub(1);
        if self.lockout > 0 {
            self.state.framed = false;
            return;
        }
        let x = (it.pos.x - l.left) / (l.right - l.left);
        let y = (it.pos.y - l.bottom) / (l.top - l.bottom);
        let inside = ITEM_INSIDE.contains(&x) && ITEM_INSIDE.contains(&y);
        if self.state.framed && !inside {
            self.lockout = ITEM_LOCKOUT;
        }
        self.state.framed = inside;
    }
}

impl Default for SubjectState {
    /// A new subject: its box one unit each way (`Camera_80028F5C`).
    fn default() -> Self {
        let ext = Extents {
            left: -1.0,
            right: 1.0,
            up: 1.0,
            down: -1.0,
        };
        SubjectState {
            framed: false,
            point: Vec2::ZERO,
            ext,
            target: ext,
        }
    }
}

/// The box the camera frames on a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Framed {
    min: Vec2,
    max: Vec2,
    subjects: usize,
}

impl Framed {
    fn spread(&self) -> f32 {
        let d = self.max - self.min;
        d.x.max(d.y)
    }
}

/// The match camera: where it looks from and at, and with what field of view.
#[derive(Clone, Debug, PartialEq)]
pub struct GameCamera {
    pub stage: StageCamera,
    subjects: Vec<SubjectState>,
    items: Vec<ItemState>,
    /// Where the camera looks at and from, and where it is heading.
    pub interest: Vec3,
    pub eye: Vec3,
    target_interest: Vec3,
    target_eye: Vec3,
    /// Vertical field of view, degrees.
    pub fov: f32,
    /// How far a quake moves the eye and what it looks at this frame (x and y).
    pub shake: Vec2,
    quake_model: QuakeModel,
    /// The quakes playing: kind and frames played.
    quakes: Vec<(Quake, usize)>,
    looping: Option<Looping>,
}

impl GameCamera {
    /// The camera as the game makes it, before its first frame.
    pub fn new(stage: StageCamera, subjects: usize) -> GameCamera {
        let interest = Vec3::from(k::START_INTEREST);
        let eye = Vec3::from(k::START_EYE);
        GameCamera {
            stage: stage.sane(),
            subjects: vec![SubjectState::default(); subjects],
            items: Vec::new(),
            interest,
            eye,
            target_interest: interest,
            target_eye: eye,
            fov: k::START_FOV,
            shake: Vec2::ZERO,
            quake_model: QuakeModel::default(),
            quakes: Vec::new(),
            looping: None,
        }
    }

    /// The camera shaken by `model`'s quakes.
    pub fn with_quakes(mut self, model: QuakeModel) -> GameCamera {
        self.quake_model = model;
        self
    }

    /// The items the camera frames on the next [`GameCamera::step`], `size` around each.
    pub fn frame_items(&mut self, items: &[ItemSubject], size: &SubjectBox) {
        self.items.retain(|s| items.iter().any(|i| i.id == s.id));
        for it in items {
            let at = self.items.iter().position(|s| s.id == it.id).unwrap_or_else(|| {
                // (sides, not front and back: an item's subject faces nowhere)
                let state = SubjectState {
                    target: Extents::of(size, 1.0, 1.0),
                    ..SubjectState::default()
                };
                self.items.push(ItemState {
                    id: it.id,
                    state,
                    lockout: 0,
                });
                self.items.len() - 1
            });
            self.items[at].follow(it, &self.stage.limits);
        }
    }

    /// The subjects in the picture: the fighters', the stage's and the items'.
    fn shown(&self) -> impl Iterator<Item = &SubjectState> {
        let items = self.items.iter().map(|i| &i.state);
        self.subjects.iter().chain(items).filter(|s| s.framed)
    }

    /// Where the eye is, shaken.
    pub fn shown_eye(&self) -> Vec3 {
        self.eye + self.shake.extend(0.0)
    }

    /// What the camera looks at, shaken.
    pub fn shown_interest(&self) -> Vec3 {
        self.interest + self.shake.extend(0.0)
    }

    /// A quake asked for in the game's animation phase: it plays from this very frame, so before
    /// its [`GameCamera::step`]. (The game runs the quakes in the same phase, after the fighters
    /// and items; one asked for later in a frame starts with the next.)
    pub fn shake_now(&mut self, q: Quake) {
        self.quakes.push((q, 0));
    }

    /// One frame: the playing quakes move on, each subject's fighter moves it (`subjects[i]` with
    /// box `boxes[i]`; missing entries are [`Subject::Off`]) and asks for `quakes` (they shake
    /// from the next frame), then the camera follows.
    pub fn step(&mut self, subjects: &[Subject], boxes: &[SubjectBox], quakes: &[Quake]) {
        let st = self.stage;
        // each quake shows its next frame and stops after its last. Their objects run in order of
        // strength (the looping one, small, medium, large; `grLib_801C9CEC` creates them with
        // the kind as their priority), the newest last among equals, and the last one's wins.
        let mut offset = Vec2::ZERO;
        let model = &self.quake_model;
        if let Some(l) = &mut self.looping
            && !model.looping.is_empty()
        {
            if let Some(v) = model.looping.get(l.age % model.looping.len())
                && v.is_finite()
            {
                offset = *v;
            }
            l.age += 1;
        }
        for kind in [Quake::Small, Quake::Medium, Quake::Large] {
            for (q, age) in self.quakes.iter_mut().filter(|(q, _)| *q == kind) {
                if let Some(v) = model.shake(*q).get(*age)
                    && v.is_finite()
                {
                    offset = *v;
                }
                *age += 1;
            }
        }
        self.quakes.retain(|(q, age)| *age < model.shake(*q).len());
        for (i, s) in self.subjects.iter_mut().enumerate() {
            let b = boxes.get(i).copied().unwrap_or_default();
            match subjects.get(i).copied().unwrap_or(Subject::Off) {
                Subject::Off => s.framed = false,
                Subject::Frozen => {}
                Subject::Track { pos, facing } => track(s, &b, pos, facing, &st),
                Subject::Lifted { pos, facing } => {
                    track(s, &b, pos, facing, &st);
                    let c = st.center.y;
                    let span = st.blast_top - c;
                    if span != 0.0 {
                        s.point.x = s.point.x * (st.limits.top - c) / span;
                    }
                    s.point.y = st.blast_top;
                }
                Subject::Spawn { pos, facing } => {
                    track(s, &b, pos, facing, &st);
                    s.ext = s.target;
                }
                Subject::Placed { pos } => {
                    s.framed = true;
                    s.point = Vec2::new(pos.x, pos.y + b.y_offset);
                }
                Subject::Area {
                    point,
                    left,
                    right,
                    up,
                    down,
                } => {
                    s.framed = true;
                    s.point = point;
                    s.target = Extents {
                        left,
                        right,
                        up,
                        down,
                    };
                }
            }
        }
        let items = self.items.iter_mut().map(|i| &mut i.state);
        for s in self.subjects.iter_mut().chain(items).filter(|s| s.framed) {
            let t = s.target;
            s.ext.ease(&t);
        }
        let framed = self.framed();
        self.fov += (st.fov - self.fov) * k::FOV_SPEED;
        self.aim(&framed);
        self.keep_inside();
        // follow: the look-at point in x and y only
        let spread = if framed.subjects == 0 {
            99999.0
        } else {
            framed.spread()
        };
        let speed = between(
            spread,
            k::FOLLOW_NEAR,
            k::FOLLOW_FAR,
            k::FOLLOW_SLOW,
            k::FOLLOW_FAST,
        );
        let share = (speed * st.track_smooth).clamp(0.0001, 1.0);
        self.interest.x += (self.target_interest.x - self.interest.x) * share;
        self.interest.y += (self.target_interest.y - self.interest.y) * share;
        let share = (k::EYE_SPEED * st.track_smooth).min(1.0);
        self.eye += (self.target_eye - self.eye) * share;
        self.shake = self.shake_for(offset, &framed);
        for &q in quakes {
            if q == Quake::Loop {
                self.looping.get_or_insert_with(Looping::default).left = LOOP_FRAMES_LEFT;
            } else {
                self.quakes.push((q, 0));
            }
        }
        if let Some(l) = &mut self.looping {
            l.left = l.left.saturating_sub(1);
            if l.left == 0 {
                self.looping = None;
            }
        }
    }

    /// How far a quake offset moves the view (`Camera_ApplyQuake`): in pixels of the game's
    /// picture at the distance the framed box needs (`Camera_80029BC4`).
    fn shake_for(&self, offset: Vec2, f: &Framed) -> Vec2 {
        if offset == Vec2::ZERO {
            return Vec2::ZERO;
        }
        let st = &self.stage;
        let tan = st.fov.to_radians().tan();
        let size = f.max - f.min;
        let d = (size.y / tan).max(size.x / (GAME_ASPECT * tan));
        let d = if d < st.min_distance { st.min_distance } else { d };
        let d = if d > st.max_distance { st.max_distance } else { d };
        let half_h = d * (0.5 * self.fov.to_radians()).tan();
        let pixel = Vec2::new(
            GAME_ASPECT * half_h / (0.5 * k::VIEW_W),
            half_h / (0.5 * k::VIEW_H),
        );
        let span = st.max_distance - st.min_distance;
        let t = if span < 0.001 {
            0.5
        } else {
            (d - st.min_distance) / span
        };
        let share = t * (k::QUAKE_FAR - k::QUAKE_NEAR) + k::QUAKE_NEAR;
        let v = offset * k::QUAKE_SCALE * pixel * share;
        if v.is_finite() { v } else { Vec2::ZERO }
    }

    /// The camera already where it is heading (for a run that doesn't start at the match's
    /// first frame: after a [`GameCamera::step`], it skips the easing in).
    pub fn settle(&mut self) {
        self.interest = self.target_interest;
        self.eye = self.target_eye;
        self.fov = self.stage.fov;
        let items = self.items.iter_mut().map(|i| &mut i.state);
        for s in self.subjects.iter_mut().chain(items) {
            s.ext = s.target;
        }
    }

    /// The box around the framed subjects (`Camera_8002958C`).
    fn framed(&self) -> Framed {
        let st = &self.stage;
        let l = &st.limits;
        let n = self.shown().count();
        let (mut min, mut max) = (Vec2::splat(f32::MAX), Vec2::splat(-f32::MAX));
        if n == 0 {
            min = st.center - k::EMPTY_HALF;
            max = st.center + k::EMPTY_HALF;
        } else {
            let mult = k::CROWD.get(n).copied().unwrap_or(1.0) * st.track_ratio;
            let cx = |x: f32| x.clamp(l.left, l.right);
            let cy = |y: f32| y.clamp(l.bottom, l.top);
            for s in self.shown() {
                let base = Vec2::new(cx(s.point.x), cy(s.point.y));
                for x in [base.x + s.ext.left * mult, base.x + s.ext.right * mult] {
                    min.x = min.x.min(cx(x));
                    max.x = max.x.max(cx(x));
                }
                for y in [base.y + s.ext.down * mult, base.y + s.ext.up * mult] {
                    min.y = min.y.min(cy(y));
                    max.y = max.y.max(cy(y));
                }
            }
        }
        let z = self.eye.z.abs();
        let far = ((z - k::LOWER_NEAR) / k::LOWER_SPAN).clamp(0.0, 1.0);
        min.y -= k::LOWER_FAR * far + k::LOWER;
        Framed {
            min,
            max,
            subjects: n,
        }
    }

    /// Where the camera would like to look from and at to show `f` (`Camera_80029CF8`).
    fn aim(&mut self, f: &Framed) {
        let st = &self.stage;
        let o = st.center;
        let half = 0.5 * self.fov.to_radians();
        let size = f.max - f.min;
        let bias = between(f.spread(), k::BIAS_NEAR, k::BIAS_FAR, k::BIAS_LOW, k::BIAS_HIGH);
        let base = ((f.min.y - o.y) + (f.max.y - o.y)) * (0.5 - bias) + o.y;
        let pitch = -((base + k::PITCH_BASE) * st.turn_y).to_radians();
        let pitch =
            clamp_game(pitch, k::PITCH_MIN.to_radians(), k::PITCH_MAX.to_radians()) + st.pan.to_radians();
        let (tan_u, tan_d) = ((half + pitch).tan(), (half - pitch).tan());
        let dist_y = size.y / (tan_u + tan_d);
        let y_off = dist_y * pitch.tan();
        let iy = y_off + (f.max.y - dist_y * tan_u);
        let mid_x = 0.5 * (f.min.x + f.max.x);
        let yaw = -((mid_x - o.x) * st.turn_x).to_radians();
        let yaw = clamp_game(yaw, k::YAW_MIN.to_radians(), k::YAW_MAX.to_radians());
        let tan_r = GAME_ASPECT * (half - yaw).tan();
        let tan_l = GAME_ASPECT * (half + yaw).tan();
        let dist_x = size.x / (tan_r + tan_l);
        let x_off = GAME_ASPECT * (dist_x * yaw.tan());
        let ix = (f.max.x - dist_x * tan_r) - x_off;
        let d = dist_y.max(dist_x);
        let d = if d < st.min_distance { st.min_distance } else { d };
        let d = if d > st.max_distance { st.max_distance } else { d };
        self.target_interest = Vec3::new(ix, iy, 0.0);
        self.target_eye = Vec3::new(ix + x_off, iy - y_off, d);
    }

    /// Moves the aim so that the view's corners, where they meet the stage plane, stay inside
    /// the camera limits (`Camera_8002A768`).
    fn keep_inside(&mut self) {
        let l = self.stage.limits;
        let eye = self.target_eye;
        let half = 0.5 * self.stage.fov.to_radians();
        let dir = (self.target_interest - eye).normalize_or(Vec3::NEG_Z);
        let pitch = dir.y.atan2(-dir.z);
        let yaw = (-dir.x).atan2(-dir.z);
        // where a corner's ray meets z = 0 (`None` when it doesn't, looking away)
        let corner = |up: f32, side: f32| -> Option<Vec2> {
            let mut v = rotate_y(rotate_x(Vec3::NEG_Z, up), side);
            v.x *= GAME_ASPECT;
            let v = rotate_y(rotate_x(v.normalize_or(Vec3::NEG_Z), pitch), yaw);
            (v.z < -0.001).then(|| {
                let p = eye + v * (-eye.z / v.z);
                Vec2::new(p.x, p.y)
            })
        };
        let (mut left, mut right, mut top, mut bottom) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let (mut l_hit, mut r_hit, mut t_hit, mut b_hit) = (false, false, false, false);
        let mut check = |p: Option<Vec2>, upper: bool, leftward: bool| {
            let Some(p) = p else { return };
            if leftward {
                if p.x < l.left && l.left - p.x > left {
                    left = l.left - p.x;
                    l_hit = true;
                }
            } else if p.x > l.right && l.right - p.x < right {
                right = l.right - p.x;
                r_hit = true;
            }
            if upper {
                if p.y > l.top && l.top - p.y < top {
                    top = l.top - p.y;
                    t_hit = true;
                }
            } else if p.y < l.bottom && l.bottom - p.y > bottom {
                bottom = l.bottom - p.y;
                b_hit = true;
            }
        };
        check(corner(half, half), true, true);
        check(corner(half, -half), true, false);
        check(corner(-half, half), false, true);
        check(corner(-half, -half), false, false);
        let dx = match (l_hit, r_hit) {
            (true, true) => 0.5 * (left + right),
            (true, false) => left,
            (false, true) => right,
            _ => 0.0,
        };
        let dy = match (t_hit, b_hit) {
            (true, true) => 0.5 * (bottom + top),
            (true, false) => top,
            (false, true) => bottom,
            _ => 0.0,
        };
        let shift = Vec3::new(dx, dy, 0.0);
        self.target_eye += shift;
        self.target_interest += shift;
    }
}

/// A fighter's ordinary camera step (`ftCamera_UpdateCameraBox`).
fn track(s: &mut SubjectState, b: &SubjectBox, pos: Vec2, facing: f32, st: &StageCamera) {
    s.framed = true;
    s.target = Extents::of(b, facing, st.fixed_zoom);
    s.point = Vec2::new(pos.x, pos.y + b.y_offset);
}

/// `low` at or below `near`, `high` above `far`, in proportion between.
fn between(v: f32, near: f32, far: f32, low: f32, high: f32) -> f32 {
    if v > far {
        high
    } else if v < near {
        low
    } else {
        (v - near) / (far - near) * (high - low) + low
    }
}

/// The game's order of tests: above `max` → `max`, then below `min` → `min`.
fn clamp_game(v: f32, min: f32, max: f32) -> f32 {
    let v = if v > max { max } else { v };
    if v < min { min } else { v }
}

/// The game's sine for its vector turns (`lbvector_sin`: a fifth-order polynomial, about 0.5 %
/// off; the view's corners depend on it).
fn game_sin(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let a = if a > PI {
        a - TAU
    } else if a < -PI {
        a + TAU
    } else {
        a
    };
    0.987_862 * a - 0.155_271 * a * a * a + 0.005_643 * a * a * a * a * a
}

fn game_sin_cos(a: f32) -> (f32, f32) {
    (game_sin(a), game_sin(a + std::f32::consts::FRAC_PI_2))
}

fn rotate_x(v: Vec3, a: f32) -> Vec3 {
    let (s, c) = game_sin_cos(a);
    Vec3::new(v.x, v.y * c - v.z * s, v.y * s + v.z * c)
}

fn rotate_y(v: Vec3, a: f32) -> Vec3 {
    let (s, c) = game_sin_cos(a);
    Vec3::new(v.x * c + v.z * s, v.y, v.z * c - v.x * s)
}

/// How many frames after a screen KO's hit on the screen (states 7, 8, 10) the fighter drops
/// and the screen shakes again: `PlCo.dat`'s common data (`ftLoadCommonData` → +0x52C, +0x530,
/// the decompilation's `ftCo_DeadUpFall_Anim`). `None` when the file doesn't say.
pub fn screen_ko_quake_delay(plco: &crate::hsd::archive::Archive) -> Option<usize> {
    let data = plco.ptr(plco.public("ftLoadCommonData")?).ok()??;
    let a = plco.i32(data.checked_add(0x52c)?).ok()?;
    let b = plco.i32(data.checked_add(0x530)?).ok()?;
    usize::try_from(a.checked_add(b)?).ok().filter(|d| *d < 1000)
}

/// The field of view (radians) and aspect ratio to project with so that a viewport of
/// `viewport_aspect` (width / height) shows the game's picture for a field of view of `fov`
/// degrees: the game's 4:3 picture as big as fits, more of the scene around it.
pub fn projection_for(fov: f32, viewport_aspect: f32) -> (f32, f32) {
    let vp = if viewport_aspect.is_finite() && viewport_aspect > 0.0 {
        viewport_aspect
    } else {
        SCREEN_ASPECT
    };
    let fov = if fov.is_finite() {
        fov.clamp(1.0, 170.0)
    } else {
        30.0
    };
    let tan = (0.5 * fov.to_radians()).tan();
    // the 4:3 picture's height over the viewport's
    let fill = if vp >= SCREEN_ASPECT {
        1.0
    } else {
        vp / SCREEN_ASPECT
    };
    (2.0 * (tan / fill).atan(), vp * GAME_ASPECT / SCREEN_ASPECT)
}

/// What an action state does to the fighter's subject (`state`, the post-frame action state;
/// `pos` and `facing` this frame's; `stop`, for the respawn platform, the position where it
/// stops). `first` is true on the first frame of a run of frames in the same state.
pub fn subject_for(state: u16, first: bool, pos: Vec2, facing: f32, stop: Vec2) -> Subject {
    match state {
        // DeadDown, DeadLeft, DeadRight, DeadUp: no camera step
        0..=3 => Subject::Frozen,
        // DeadUpStar(Ice), DeadUpFall(HitCamera)(Flat)(Ice)
        4..=10 => Subject::Lifted { pos, facing },
        // Sleep: the subject is switched off
        11 => Subject::Off,
        // Rebirth: the fighter is spawned again, then its point waits where the platform stops
        12 if first => Subject::Spawn { pos: stop, facing },
        12 => Subject::Placed { pos: stop },
        _ => Subject::Track { pos, facing },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fd() -> StageCamera {
        StageCamera {
            limits: Rect2 {
                left: -170.0,
                right: 170.0,
                top: 114.0,
                bottom: -80.0,
            },
            center: Vec2::new(0.0, 12.0),
            blast_top: 188.0,
            fov: 30.0,
            pan: -10.0,
            turn_y: 0.05,
            turn_x: 0.05,
            track_ratio: 1.5,
            fixed_zoom: 1.5,
            track_smooth: 1.8,
            min_distance: 83.0,
            max_distance: 1000.0,
        }
    }

    fn run(cam: &mut GameCamera, frames: usize, subjects: &[Subject]) {
        let boxes = vec![SubjectBox::default(); subjects.len()];
        for _ in 0..frames {
            cam.step(subjects, &boxes, &[]);
        }
    }

    fn track(x: f32, y: f32, facing: f32) -> Subject {
        Subject::Track {
            pos: Vec2::new(x, y),
            facing,
        }
    }

    #[test]
    fn scripts_and_blasts_shake() {
        let gfx = |id| Event::Gfx {
            bone: 0,
            common_bone: false,
            ends_with_action: false,
            id,
            offset: Vec3::ZERO,
            range: Vec3::ZERO,
        };
        assert_eq!(Quake::asked(&gfx(0x514)), Some(Quake::Medium));
        assert_eq!(Quake::asked(&gfx(0x512)), None);
        assert_eq!(Quake::of_blast(0.65, false), None);
        assert_eq!(Quake::of_blast(0.66, false), Some(Quake::Small));
        assert_eq!(Quake::of_blast(0.8125, true), Some(Quake::Medium));
        assert_eq!(Quake::of_blast(0.62, true), None);
    }

    #[test]
    fn items_are_framed_and_let_go() {
        let st = fd();
        let size = SubjectBox {
            y_offset: 0.0,
            front: 15.0,
            back: -15.0,
            up: 20.0,
            down: 0.0,
        };
        let item = |x: f32, inside| {
            [ItemSubject {
                id: 7,
                pos: Vec2::new(x, 17.0),
                inside,
            }]
        };
        // a ball kept in the picture widens it, slowly at first
        let mut cam = GameCamera::new(st, 1);
        let mut alone = cam.clone();
        for _ in 0..200 {
            cam.frame_items(&item(120.0, false), &size);
            run(&mut cam, 1, &[track(-20.0, 0.0, 1.0)]);
            run(&mut alone, 1, &[track(-20.0, 0.0, 1.0)]);
        }
        assert!(cam.interest.x > alone.interest.x + 20.0, "{cam:?}");
        assert!(cam.eye.z > alone.eye.z + 20.0);
        assert_eq!(cam.items[0].state.ext.right, 15.0);
        // one that only counts near the middle: out of it, it is left out for 200 frames
        let mut cam = GameCamera::new(st, 1);
        let mut framed = |x| {
            cam.frame_items(&item(x, true), &size);
            cam.items[0].state.framed
        };
        assert!(!framed(100.0) && framed(0.0) && !framed(100.0));
        let back = (0..400).position(|_| framed(0.0));
        assert_eq!(back, Some(199));
        // and gone with the item
        cam.frame_items(&[], &size);
        assert!(cam.items.is_empty());
    }

    #[test]
    fn boxes_face_and_ease() {
        let b = SubjectBox::default();
        let r = Extents::of(&b, 1.0, 1.5);
        assert_eq!((r.left, r.right), (-9.0, 33.0));
        let l = Extents::of(&b, -1.0, 1.5);
        assert_eq!((l.left, l.right), (-33.0, 9.0));
        let mut e = r;
        e.ease(&l);
        assert_eq!((e.left, e.right), (-9.5, 32.5));
        for _ in 0..100 {
            e.ease(&l);
        }
        assert_eq!(e, l);
        assert!(SubjectBox { up: f32::NAN, ..b }.checked().is_none());
    }

    #[test]
    fn frames_two_fighters_and_settles() {
        let mut cam = GameCamera::new(fd(), 2);
        let s = [track(-40.0, 0.0, 1.0), track(40.0, 0.0, -1.0)];
        run(&mut cam, 600, &s);
        // symmetric fighters: looked at from straight in front, from above, through the middle
        assert!(cam.interest.x.abs() < 1e-3 && cam.eye.x.abs() < 1e-3, "{cam:?}");
        assert!(cam.eye.y > cam.interest.y && cam.eye.z > 83.0, "{cam:?}");
        assert!((cam.fov - 30.0).abs() < 1e-3);
        // settled: another frame changes nothing
        let before = cam.clone();
        run(&mut cam, 1, &s);
        assert!((cam.eye - before.eye).length() < 1e-3);
        // farther apart: farther back
        let mut wide = GameCamera::new(fd(), 2);
        run(
            &mut wide,
            600,
            &[track(-120.0, 0.0, 1.0), track(120.0, 0.0, -1.0)],
        );
        assert!(wide.eye.z > cam.eye.z + 50.0);
    }

    #[test]
    fn turns_toward_the_middle_and_stays_in_the_limits() {
        let mut cam = GameCamera::new(fd(), 1);
        run(&mut cam, 600, &[track(150.0, 0.0, 1.0)]);
        // right of the middle: the eye is left of what it looks at
        assert!(cam.eye.x < cam.interest.x, "{cam:?}");
        // the view's right edge on the stage plane doesn't pass the limits by much (the eye
        // turns, so the check is on the corners: here just the look-at point)
        assert!(cam.interest.x < 170.0);
        // past the limits a fighter is held at them
        let mut at = GameCamera::new(fd(), 1);
        run(&mut at, 600, &[track(170.0, 0.0, 1.0)]);
        let mut out = GameCamera::new(fd(), 1);
        run(&mut out, 600, &[track(400.0, 0.0, 1.0)]);
        assert!((out.interest - at.interest).length() < 1e-2, "{out:?} {at:?}");
        assert!((out.eye - at.eye).length() < 1e-2);
    }

    #[test]
    fn ko_states_freeze_lift_and_switch_off() {
        let p = Vec2::new(10.0, 5.0);
        let stop = Vec2::new(0.0, 50.0);
        assert_eq!(subject_for(1, true, p, 1.0, stop), Subject::Frozen);
        assert_eq!(
            subject_for(6, false, p, 1.0, stop),
            Subject::Lifted { pos: p, facing: 1.0 }
        );
        assert_eq!(subject_for(11, false, p, 1.0, stop), Subject::Off);
        assert_eq!(
            subject_for(12, true, p, -1.0, stop),
            Subject::Spawn {
                pos: stop,
                facing: -1.0
            }
        );
        assert_eq!(
            subject_for(12, false, p, -1.0, stop),
            Subject::Placed { pos: stop }
        );
        assert_eq!(
            subject_for(14, false, p, 1.0, stop),
            Subject::Track { pos: p, facing: 1.0 }
        );
        // a lifted subject sits at the top blast zone, x scaled toward the centre
        let mut cam = GameCamera::new(fd(), 1);
        cam.step(
            &[Subject::Lifted {
                pos: Vec2::new(100.0, 0.0),
                facing: 1.0,
            }],
            &[SubjectBox::default()],
            &[],
        );
        let s = cam.subjects[0];
        assert_eq!(s.point.y, 188.0);
        assert!((s.point.x - 100.0 * (114.0 - 12.0) / (188.0 - 12.0)).abs() < 1e-3);
        // with nobody framed the camera looks at the centre
        let mut empty = GameCamera::new(fd(), 1);
        run(&mut empty, 600, &[Subject::Off]);
        assert!(empty.interest.x.abs() < 1e-3);
    }

    #[test]
    fn the_looping_quake_repeats_until_ten_frames_after_the_last_request() {
        let model = QuakeModel {
            looping: vec![Vec2::new(1.0, 0.0), Vec2::new(-1.0, 0.0)],
            ..QuakeModel::default()
        };
        let mut cam = GameCamera::new(fd(), 1).with_quakes(model);
        let s = [Subject::Track {
            pos: Vec2::ZERO,
            facing: 1.0,
        }];
        let b = [SubjectBox::default()];
        cam.step(&s, &b, &[Quake::Loop]);
        assert_eq!(cam.shake, Vec2::ZERO);
        let mut signs = Vec::new();
        for _ in 0..3 {
            cam.step(&s, &b, &[Quake::Loop]);
            signs.push(cam.shake.x.signum());
        }
        assert_eq!(signs, [1.0, -1.0, 1.0]);
        // asked for last on the frame before: 9 more frames shake, then none
        for _ in 0..9 {
            cam.step(&s, &b, &[]);
            assert_ne!(cam.shake, Vec2::ZERO);
        }
        cam.step(&s, &b, &[]);
        assert_eq!(cam.shake, Vec2::ZERO);
    }

    #[test]
    fn the_strongest_quake_shakes() {
        let model = QuakeModel {
            small: vec![Vec2::new(0.0, 1.0); 4],
            large: vec![Vec2::new(0.0, -1.0); 2],
            looping: vec![Vec2::new(1.0, 0.0)],
            ..QuakeModel::default()
        };
        let mut cam = GameCamera::new(fd(), 1).with_quakes(model);
        let s = [Subject::Track {
            pos: Vec2::ZERO,
            facing: 1.0,
        }];
        let b = [SubjectBox::default()];
        cam.step(&s, &b, &[Quake::Large, Quake::Loop]);
        cam.step(&s, &b, &[Quake::Small, Quake::Loop]);
        // the large one, though the small one is newer
        assert!(cam.shake.y < 0.0);
        cam.step(&s, &b, &[Quake::Loop]);
        assert!(cam.shake.y < 0.0);
        // then the small one over the looping one
        cam.step(&s, &b, &[Quake::Loop]);
        assert!(cam.shake.y > 0.0 && cam.shake.x == 0.0);
        // and the looping one once the small one is over
        for _ in 0..2 {
            cam.step(&s, &b, &[Quake::Loop]);
        }
        assert!(cam.shake.x == 0.0);
        cam.step(&s, &b, &[Quake::Loop]);
        assert!(cam.shake.x > 0.0);
    }

    #[test]
    fn quakes_shake_from_the_next_frame_until_their_end() {
        let model = QuakeModel {
            large: vec![Vec2::new(1.0, 0.0), Vec2::new(0.0, -1.0), Vec2::ZERO],
            ..Default::default()
        };
        let mut cam = GameCamera::new(fd(), 1).with_quakes(model);
        let s = [track(0.0, 0.0, 1.0)];
        let b = [SubjectBox::default()];
        for _ in 0..300 {
            cam.step(&s, &b, &[]);
        }
        cam.step(&s, &b, &[Quake::Large]);
        assert_eq!(cam.shake, Vec2::ZERO);
        cam.step(&s, &b, &[]);
        assert!(cam.shake.x > 0.0 && cam.shake.y == 0.0, "{:?}", cam.shake);
        assert!((cam.shown_eye() - cam.eye - cam.shake.extend(0.0)).length() < 1e-4);
        cam.step(&s, &b, &[]);
        assert!(cam.shake.x == 0.0 && cam.shake.y < 0.0);
        cam.step(&s, &b, &[]);
        cam.step(&s, &b, &[]);
        assert_eq!(cam.shake, Vec2::ZERO);
        assert!(cam.quakes.is_empty());
        // a kind the model lacks does nothing
        cam.step(&s, &b, &[Quake::Small]);
        cam.step(&s, &b, &[]);
        assert_eq!(cam.shake, Vec2::ZERO);
    }

    #[test]
    fn game_sine_is_the_games_polynomial() {
        // close to the real thing, but not equal (the view's corners depend on the difference)
        for a in [-3.0f32, -1.0, -0.2, 0.0, 0.26, 1.0, 3.0] {
            assert!((game_sin(a) - a.sin()).abs() < 0.02, "{a}");
        }
        assert!((game_sin(0.2618) - 0.25584).abs() < 1e-4);
        let (_, c) = game_sin_cos(0.2618);
        assert!((c - 0.97135).abs() < 1e-3, "{c}");
        // wrapped into -π..π first
        assert!((game_sin(7.0) - game_sin(7.0 - std::f32::consts::TAU)).abs() < 1e-5);
    }

    #[test]
    fn projection_shows_the_game_picture() {
        // a 4:3 viewport: the game's field of view and its projection's aspect
        let (fov, aspect) = projection_for(30.0, SCREEN_ASPECT);
        assert!((fov - 30f32.to_radians()).abs() < 1e-6 && (aspect - GAME_ASPECT).abs() < 1e-6);
        // wider: same height, more at the sides
        let (fov, aspect) = projection_for(30.0, 2.0 * SCREEN_ASPECT);
        assert!((fov - 30f32.to_radians()).abs() < 1e-6 && (aspect - 2.0 * GAME_ASPECT).abs() < 1e-5);
        // narrower: same width, more above and below
        let (fov, aspect) = projection_for(30.0, 0.5 * SCREEN_ASPECT);
        let half = (0.5 * fov).tan();
        assert!((half - 2.0 * 15f32.to_radians().tan()).abs() < 1e-5);
        assert!((aspect * half - GAME_ASPECT * 15f32.to_radians().tan()).abs() < 1e-5);
        assert!(projection_for(f32::NAN, 0.0).0.is_finite());
    }

    #[test]
    fn broken_stage_values_stay_sane() {
        let odd = StageCamera {
            fov: f32::NAN,
            limits: Rect2 {
                left: 5.0,
                right: -5.0,
                top: 0.0,
                bottom: 0.0,
            },
            min_distance: f32::INFINITY,
            track_smooth: 0.0,
            ..fd()
        };
        let huge = Rect2 {
            top: 2e5,
            ..fd().limits
        };
        let limits = StageCamera { limits: huge, ..fd() }.sane().limits;
        assert_eq!(limits, StageCamera::FALLBACK_LIMITS);
        let mut cam = GameCamera::new(odd, 2);
        run(&mut cam, 10, &[track(0.0, 0.0, 1.0), track(f32::MAX, 0.0, 1.0)]);
        assert!(
            cam.eye.is_finite() && cam.interest.is_finite() && cam.fov.is_finite(),
            "{cam:?}"
        );
    }
}
