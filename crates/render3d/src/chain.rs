//! Chains of links between a fighter's hand and a thing at the far end: Samus's Grapple Beam,
//! the Links' hookshots, Sheik's Chain, Ness's yo-yo and the Ice Climbers' rope.
//!
//! The replay has the item and its state, not its links. The game moves them by a few rules
//! each frame, which this follows: the end flies, falls or is held somewhere, links come out of
//! the hand as it gets away, each no farther from the next than a link is long, and they are
//! taken back in from the hand's side. How many, how long, how heavy: the item's own attributes
//! in the user's files.
//!
//! Links are counted from the hand; the last one is the end.

use crate::look::{Change, Look, original};
use crate::stage::StageFile;
use glam::{Mat4, Vec3};

/// Which chain an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Beam,
    Hook,
    Whip,
    Yoyo,
    Rope,
}

/// Where the animation of one of a chain's models is in the article's own attributes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Animated {
    No,
    /// Of its joints and its materials, from the root's first child on; each a list of one.
    Below([u32; 2]),
    /// Of its materials, from the root on.
    Materials(u32),
}

/// The chain items of type `kind` are, if they are one.
pub fn of(kind: u16) -> Option<Kind> {
    Some(match original(kind) {
        0x3e | 0x3f => Kind::Hook,
        0x60 => Kind::Beam,
        0x61 => Kind::Whip,
        0x66 => Kind::Yoyo,
        0x71 => Kind::Rope,
        _ => return None,
    })
}

impl Kind {
    /// The joint trees of its links in its article's own attributes.
    pub fn models(self) -> &'static [(u32, Animated)] {
        use Animated::*;
        match self {
            Kind::Beam => &[
                (0x64, Below([0x74, 0x78])),
                (0x68, Below([0x80, 0x84])),
                (0x6c, Below([0x8c, 0x90])),
                (0x70, Below([0x98, 0x9c])),
            ],
            Kind::Hook => &[(0x54, No), (0x58, No), (0x5c, No)],
            Kind::Whip => &[(0x64, No), (0x68, No)],
            Kind::Yoyo => &[(0x50, No), (0x54, Materials(0x58))],
            Kind::Rope => &[(0x24, No), (0x28, No)],
        }
    }

    /// The animation of the item's own model, which it holds in the hand.
    pub fn in_hand(self) -> Animated {
        match self {
            Kind::Beam => Animated::Below([0xa4, 0xa8]),
            _ => Animated::No,
        }
    }

    /// Which of [`Kind::models`] link `i` of `n` is.
    fn model(self, i: usize, n: usize) -> u8 {
        let end = i + 1 == n;
        match self {
            Kind::Beam if end => 3,
            Kind::Beam => (i % 3) as u8,
            Kind::Hook if end => 2,
            Kind::Hook => u8::from(i.is_multiple_of(2)),
            _ => u8::from(end),
        }
    }

    /// Whether the change from state `from` to `to` was made by the chain's own code as it ran:
    /// that frame still went by the rules of the state before. (The others are made by the
    /// fighter's animation before it runs.) A grab (state 5) is noticed after everything moved.
    fn by_itself(self, from: u8, to: u8) -> bool {
        match self {
            Kind::Beam | Kind::Hook => {
                matches!((from, to), (1 | 2, 2 | 3) | (1, 6) | (6..=8, _) | (_, 0 | 5))
            }
            Kind::Whip => matches!((from, to), (1 | 2, 2 | 3) | (4, 0)),
            Kind::Yoyo => (from, to) == (3, 1),
            Kind::Rope => (from, to) == (3, 0),
        }
    }

    /// The state whose rules moved the chain on a frame that ended in state `to`, after one that
    /// ended in `from`.
    pub fn ran(self, from: u8, to: u8) -> u8 {
        if from != to && self.by_itself(from, to) {
            from
        } else {
            to
        }
    }
}

/// A straight piece of the ground: from one end to the other (x, y).
type Line = [[f32; 2]; 2];

/// The ground of a stage that doesn't move, for chains to lie on and catch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ground {
    /// Left to right.
    pub floors: Vec<Line>,
    pub walls: Vec<Line>,
}

impl Ground {
    /// The ground in a stage's file (`coll_data`: its corners, its lines, and its groups, each
    /// with where its floors, ceilings and walls are). Of stages whose groups move or change only
    /// the biggest.
    pub fn of(stage: &StageFile) -> Ground {
        Ground::read(stage).unwrap_or_default()
    }

    fn read(stage: &StageFile) -> Option<Ground> {
        let a = &stage.archive;
        let at = a.public("coll_data")?;
        let (corners, lines) = (a.ptr(at).ok()??, a.ptr(at + 8).ok()??);
        let (groups, count) = (a.ptr(at + 0x24).ok()??, a.i32(at + 0x28).ok()?);
        let corner = |i: u16| -> Option<[f32; 2]> {
            let p = corners + 8 * u32::from(i);
            let p = [a.f32(p).ok()? * stage.scale, a.f32(p + 4).ok()? * stage.scale];
            p.iter().all(|v| v.is_finite()).then_some(p)
        };
        let line = |k: u16| -> Option<Line> {
            let l = lines + 0x10 * u32::from(k);
            Some([corner(a.u16(l).ok()?)?, corner(a.u16(l + 2).ok()?)?])
        };
        let list = |g: u32| -> Option<Vec<Line>> {
            let (first, n) = (a.u16(g).ok()?, a.u16(g + 2).ok()?);
            let all = (0..n.min(1024)).filter_map(|k| first.checked_add(k));
            Some(all.filter_map(line).collect())
        };
        let mut all: Vec<Ground> = Vec::new();
        for g in 0..count.clamp(0, 64) as u32 {
            let g = groups + 0x28 * g;
            let mut floors = list(g)?;
            floors.retain(|l| l[0][0] < l[1][0]);
            let walls = [list(g + 8)?, list(g + 12)?].concat();
            all.push(Ground { floors, walls });
        }
        if matches!(
            stage.name.as_str(),
            "GrPs.dat" | "GrPs.usd" | "GrIz.dat" | "GrSt.dat"
        ) {
            let widest = |g: &Ground| g.floors.iter().map(|l| l[1][0] - l[0][0]).fold(0.0, f32::max);
            all.sort_by(|p, q| widest(q).total_cmp(&widest(p)));
            all.truncate(1);
        }
        let mut out = Ground::default();
        for g in all {
            out.floors.extend(g.floors);
            out.walls.extend(g.walls);
        }
        Some(out)
    }

    /// Where something that reaches `r` down comes to lie on its way from `from` to `to`: how
    /// high.
    fn lies(&self, from: Vec3, to: Vec3, r: f32) -> Option<f32> {
        let height = |[a, b]: &Line, x: f32| {
            let t = ((x - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0);
            a[1] + (b[1] - a[1]) * t
        };
        self.floors
            .iter()
            .filter(|l| (l[0][0]..=l[1][0]).contains(&to.x))
            .filter(|l| from.y - r >= height(l, from.x) - 0.01 && to.y - r < height(l, to.x))
            .map(|l| height(l, to.x) + r)
            .max_by(f32::total_cmp)
    }

    /// Where something that reaches `r` ahead comes up against a wall on its way from `from` to
    /// `to`: how far to the side.
    fn meets(&self, from: Vec3, to: Vec3, r: f32) -> Option<f32> {
        let way = (to.x - from.x).signum();
        let side = |[a, b]: &Line| {
            let t = (to.y - a[1]) / (b[1] - a[1]);
            (0.0..=1.0).contains(&t).then(|| a[0] + (b[0] - a[0]) * t)
        };
        self.walls
            .iter()
            .filter_map(side)
            .filter(|x| (x - from.x) * way >= r - 0.01 && (x - to.x) * way < r)
            .map(|x| x - r * way)
            .min_by(|p, q| (p * way).total_cmp(&(q * way)))
    }
}

/// What the rules go by, from the item's own attributes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Numbers {
    count: usize,
    /// The farthest and the nearest two links are apart.
    long: f32,
    short: f32,
    /// How much faster they fall each frame.
    fall: f32,
    /// How much slower the end gets each frame.
    slow: f32,
    /// What is left of its speed when it hits something.
    bounce: f32,
    /// How fast it is thrown out, and taken in (in state 4 and after a grab).
    out: f32,
    reel: f32,
    grab: f32,
    /// The size links are drawn in.
    size: f32,
    /// How far down they reach.
    radius: f32,
}

/// What a chain goes by on one frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    /// The state whose rules move it ([`Kind::ran`]), and whether they do for the first time.
    pub state: u8,
    pub starts: bool,
    /// Its fighter is in hitlag.
    pub stopped: bool,
    /// The joint it comes out of.
    pub hand: Mat4,
    pub facing: f32,
    /// How far its fighter moved to the side the frame before.
    pub moved: f32,
    pub airborne: bool,
    pub stick: [f32; 2],
    /// Whether the stick is felt (Sheik holding it out).
    pub felt: bool,
    /// Where the end is, when the fighter's pose says so.
    pub end: Option<Vec3>,
    /// How many of its links come out at most (0: all).
    pub most: usize,
    /// The dice of this frame.
    pub dice: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Link {
    at: Vec3,
    vel: Vec3,
    out: bool,
}

/// A chain as it is on a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    kind: Kind,
    n: Numbers,
    /// The item's own attributes.
    own: Vec<f32>,
    links: Vec<Link>,
    /// How fast it is taken in (the yo-yo's: by how far it was).
    reel: f32,
    /// How the stick moved, now and the frames before.
    pulls: Vec<[f32; 2]>,
    stick: [f32; 2],
    /// Its end lies on the floor.
    lies: bool,
}

/// How links move by themselves before they are pulled along.
#[derive(Clone, Copy, PartialEq)]
enum Drift {
    Still,
    Falling,
    /// Now and then a bit up or down, at most this fast.
    Wobbling(f32),
}

/// A link to draw: which of the item's link models, and where.
pub type Drawn = (u8, Mat4);

impl Chain {
    /// A chain of an item with the attributes `own` (as words), all of it in the hand.
    /// `reaching`: the longer one of a grab in the air. `size`: its fighter's.
    pub fn new(kind: Kind, own: &[u32], reaching: bool, size: f32) -> Option<Chain> {
        let f = |at: usize| {
            let v = own.get(at / 4).map(|w| f32::from_bits(*w))?;
            Some(if v.is_finite() { v } else { 0.0 })
        };
        let count = |at: usize| own.get(at / 4).map(|w| (*w).min(64) as usize);
        // (a big fighter's isn't as much longer as it is bigger)
        let links = |long: f32, more: f32| -> Option<usize> {
            let (n, t) = (count(0x0c)? as f32, f(0x08)?);
            let reach = if size > 1.0 {
                t * n * long * size + (1.0 - t) * n * long
            } else {
                n * long * size
            };
            Some((reach * more / (long * size)) as usize)
        };
        let n = match kind {
            Kind::Beam => {
                let (long, more) = (f(0x10)?, f(if reaching { 0x60 } else { 0x5c })?);
                Numbers {
                    count: links(long, more)?,
                    long: long * size,
                    short: f(0x14)? * size,
                    slow: f(0x30)? * size,
                    bounce: f(0x00)?,
                    out: more * f(0x18)? * size,
                    reel: more * f(0x24)? * size,
                    grab: more * f(0x2c)? * size,
                    size,
                    ..Numbers::default()
                }
            }
            Kind::Hook => {
                let (long, more) = (f(0x10)?, f(if reaching { 0x50 } else { 0x4c })?);
                Numbers {
                    count: links(long, more)?,
                    long: long * size,
                    fall: f(0x1c)? * size,
                    slow: f(0x28)? * size,
                    bounce: f(0x00)?,
                    out: more * f(0x18)? * size,
                    reel: more * f(0x20)? * size,
                    grab: more * f(0x24)? * size,
                    size,
                    radius: size,
                    ..Numbers::default()
                }
            }
            Kind::Whip => Numbers {
                count: count(0x00)?,
                long: f(0x04)?,
                fall: f(0x18)?,
                bounce: f(0x58)?,
                out: f(0x50)?,
                reel: f(0x54)?,
                size: f(0x04)?,
                radius: 1.0,
                ..Numbers::default()
            },
            Kind::Yoyo => Numbers {
                count: count(0x00)?,
                long: f(0x0c)? * size,
                short: f(0x10)? * size,
                fall: f(0x3c)?,
                size,
                radius: 1.0,
                ..Numbers::default()
            },
            Kind::Rope => Numbers {
                count: count(0x00)?,
                long: f(0x08)?,
                short: f(0x0c)?,
                fall: f(0x14)?,
                reel: 2.25,
                size: f(0x08)?,
                ..Numbers::default()
            },
        };
        if n.count < 2 || n.count > 128 || n.long <= 0.0 {
            return None;
        }
        Some(Chain {
            kind,
            n,
            own: (0..own.len()).map(|i| f(i * 4).unwrap_or(0.0)).collect(),
            links: vec![Link::default(); n.count],
            reel: n.reel,
            pulls: vec![[0.0; 2]; 15],
            stick: [0.0; 2],
            lies: false,
        })
    }

    /// The part of its links that are out (from the end on).
    pub fn share_out(&self) -> f32 {
        let out = self.links.iter().rev().take_while(|l| l.out).count();
        out as f32 / self.links.len() as f32
    }

    /// Where its end is.
    pub fn end(&self) -> Vec3 {
        self.links.last().map_or(Vec3::ZERO, |l| l.at)
    }

    fn last(&self) -> usize {
        self.links.len() - 1
    }

    /// The first link that is out, from the hand (the end if none is).
    fn first_out(&self) -> usize {
        self.links.iter().position(|l| l.out).unwrap_or(self.last())
    }

    /// Where links leave the hand.
    fn mouth(&self, hand: &Mat4) -> Vec3 {
        let ahead = match self.kind {
            Kind::Hook => 6.0,
            Kind::Whip => 0.1,
            _ => 0.0,
        };
        hand.transform_point3(Vec3::Z * ahead)
    }

    /// Link `i` moves by itself.
    fn drift(&mut self, i: usize, how: Drift, now: &Now, ground: &Ground) {
        let (fall, radius) = (self.n.fall, self.n.radius);
        let Some(l) = self.links.get_mut(i) else { return };
        match how {
            Drift::Still => {}
            Drift::Falling => l.vel.y -= fall,
            Drift::Wobbling(most) => {
                let roll = dice(now.dice, i as u32, 0);
                if roll > 0.9 {
                    let v = most * dice(now.dice, i as u32, 1);
                    l.vel.y = if l.vel.y < 0.0 { v } else { -v };
                }
            }
        }
        let from = l.at;
        l.at += l.vel;
        if radius > 0.0
            && let Some(y) = ground.lies(from, l.at, radius)
        {
            l.at.y = y;
        }
    }

    /// Link `i` is pulled to within a link's length of `of`.
    fn tie(&mut self, i: usize, of: Vec3) {
        let (long, short) = (self.n.long, self.n.short);
        let Some(l) = self.links.get_mut(i) else { return };
        let (d, way) = apart(l.at, of);
        if d > long {
            l.at = of + way * long;
        } else if self.kind == Kind::Beam && d < short {
            l.at = of + way * short;
        }
    }

    /// From the end on, those that are out follow, and more come out of the hand. Whether all
    /// are.
    fn pay_out(&mut self, how: Drift, now: &Now, ground: &Ground) -> bool {
        let hand = self.mouth(&now.hand);
        for i in (0..self.last()).rev() {
            let next = self.links[i + 1].at;
            if self.links[i].out {
                if how != Drift::Still {
                    self.drift(i, how, now, ground);
                }
                self.tie(i, next);
                continue;
            }
            let (d, way) = apart(hand, next);
            if d > self.n.long {
                self.links[i].at = next + way * self.n.long;
                self.links[i].out = true;
            } else {
                // (the hook's next link shows in the hand already)
                if self.kind == Kind::Hook && matches!(now.state, 1 | 2) {
                    self.links[i].at = hand;
                    self.links[i].out = true;
                }
                return false;
            }
        }
        true
    }

    /// Link `from` is held `d` from the hand, and the others hang on it.
    fn pull(&mut self, from: usize, d: f32, how: Drift, now: &Now, ground: &Ground) {
        let hand = self.mouth(&now.hand);
        let (_, way) = apart(self.links[from].at, hand);
        self.links[from].at = hand + way * d;
        for i in from + 1..self.links.len() {
            if how != Drift::Still {
                self.drift(i, how, now, ground);
            }
            self.tie(i, self.links[i - 1].at);
        }
    }

    /// `by` of it goes back into the hand. Whether that was all.
    fn take_in(&mut self, by: f32, how: Drift, now: &Now, ground: &Ground) -> bool {
        let hand = self.mouth(&now.hand);
        let mut i = self.first_out();
        let mut d = apart(self.links[i].at, hand).0;
        while i < self.last() && by > d {
            self.links[i].out = false;
            i += 1;
            d = apart(self.links[i].at, hand).0;
        }
        self.pull(i, (d - by).min(self.n.long), how, now, ground);
        i == self.last()
    }

    /// It hangs from the hand.
    fn hang(&mut self, how: Drift, now: &Now, ground: &Ground) {
        let mut on = self.mouth(&now.hand);
        for i in self.first_out()..self.links.len() {
            self.drift(i, how, now, ground);
            if i > 0 && self.links[i - 1].out {
                self.tie(i, on);
            } else {
                // (the first one may be as near the hand as it likes)
                let (d, way) = apart(self.links[i].at, on);
                if d > self.n.long {
                    self.links[i].at = on + way * self.n.long;
                }
            }
            on = self.links[i].at;
        }
        self.slow_end();
    }

    fn slow_end(&mut self) {
        let slow = self.n.slow;
        if let Some(l) = self.links.last_mut() {
            l.vel.x = toward_zero(l.vel.x, slow);
        }
    }

    /// Go on by one frame.
    pub fn step(&mut self, now: &Now, ground: &Ground) {
        if now.state == 0 {
            self.links.iter_mut().for_each(|l| l.out = false);
            return;
        }
        if now.stopped {
            // the beam and the hook go along with the hand, the others stand still
            if matches!(self.kind, Kind::Beam | Kind::Hook) && self.links[self.last()].out {
                self.pay_out(Drift::Still, now, ground);
            }
            return;
        }
        match self.kind {
            Kind::Beam | Kind::Hook => self.step_grab(now, ground),
            Kind::Whip => self.step_whip(now, ground),
            Kind::Yoyo | Kind::Rope => self.step_string(now, ground),
        }
    }

    /// The end is thrown out of the hand.
    fn launch(&mut self, now: &Now, speed: f32) {
        let hand = self.mouth(&now.hand);
        if let Some(l) = self.links.last_mut() {
            *l = Link {
                at: hand,
                vel: Vec3::X * speed,
                out: true,
            };
        }
    }

    fn step_grab(&mut self, now: &Now, ground: &Ground) {
        let end = self.last();
        let hanging = match self.kind {
            Kind::Beam => Drift::Wobbling(0.6),
            _ => Drift::Falling,
        };
        match now.state {
            1 => {
                if now.starts {
                    let along = if now.airborne { now.moved } else { 0.0 };
                    self.launch(now, self.n.out * now.facing + along);
                }
                let l = &mut self.links[end];
                let (from, to) = (l.at, l.at + l.vel);
                l.at = to;
                if let Some(x) = ground.meets(from, to, self.n.size) {
                    l.at.x = x;
                }
                let how = match self.kind {
                    Kind::Beam => Drift::Wobbling(1.0),
                    _ => Drift::Still,
                };
                if self.pay_out(how, now, ground) {
                    self.pull(0, self.n.long, hanging, now, ground);
                }
            }
            2 => {
                if now.starts {
                    self.links[end].vel.x *= -self.n.bounce;
                }
                self.slow_end();
                self.drift(end, hanging, now, ground);
                if self.pay_out(hanging, now, ground) {
                    self.pull(0, self.n.long, hanging, now, ground);
                }
            }
            3 => self.hang(hanging, now, ground),
            4 => {
                let twice = self.kind == Kind::Beam && now.airborne;
                let by = self.n.reel * if twice { 2.0 } else { 1.0 };
                self.take_in(by, hanging, now, ground);
            }
            5 => {
                self.take_in(self.n.grab, hanging, now, ground);
            }
            // hanging on a wall by its end
            6 => {
                self.pay_out(hanging, now, ground);
            }
            _ => {
                let tip = self.links[end];
                let (from, long) = (self.first_out(), self.n.long);
                self.pull(from, long, hanging, now, ground);
                if now.state == 7 {
                    self.links[end] = tip;
                    self.take_in(self.n.reel, hanging, now, ground);
                }
                self.links[end] = tip;
                for i in (0..end).rev().take_while(|i| *i >= from) {
                    if !self.links[i].out {
                        break;
                    }
                    let next = self.links[i + 1].at;
                    if now.state == 8 && apart(self.links[i].at, next).0 <= long {
                        break;
                    }
                    self.tie(i, next);
                }
            }
        }
    }

    fn step_whip(&mut self, now: &Now, ground: &Ground) {
        let end = self.last();
        if now.felt {
            let mut moved = [now.stick[0] - self.stick[0], now.stick[1] - self.stick[1]];
            let least = self.own(0x48);
            if now.stick.iter().all(|s| s.abs() < least) {
                moved = moved.map(|m| m * 0.5);
            }
            self.pulls[14] = moved;
        }
        self.stick = now.stick;
        match now.state {
            1 | 2 => {
                if now.state == 1 && now.starts {
                    self.launch(now, self.n.out * now.facing);
                } else if now.state == 2 && now.starts {
                    self.links[end].vel.x *= -self.n.bounce;
                }
                let how = if now.state == 1 {
                    Drift::Still
                } else {
                    Drift::Falling
                };
                self.drift(end, how, now, ground);
                if self.pay_out(how, now, ground) {
                    self.pull(0, self.n.long, Drift::Falling, now, ground);
                }
            }
            3 => self.swing(now, ground),
            _ => {
                self.take_in(self.n.reel, Drift::Falling, now, ground);
            }
        }
    }

    fn own(&self, at: usize) -> f32 {
        self.own.get(at / 4).copied().unwrap_or(0.0)
    }

    /// Sheik's chain held out: jerks of the stick run along it (`it_802BC080`).
    fn swing(&mut self, now: &Now, ground: &Ground) {
        let moved = self.pulls[14];
        let far = (0.5 * self.links.len() as f32 - 1.0).clamp(0.0, 13.0) as usize;
        self.pulls[..=far].rotate_right(1);
        let least = self.own(0x48);
        let felt = |v: f32, by: f32| if v.abs() > least { v * by } else { 0.0 };
        let ahead = moved[0].signum() == now.facing.signum();
        self.pulls[0] = [
            felt(moved[0], self.own(if ahead { 0x38 } else { 0x3c })),
            felt(moved[1], self.own(if moved[1] < 0.0 { 0x44 } else { 0x40 })),
        ];
        let (jerk_x, jerk_y, fade) = (self.own(0x1c), self.own(0x20), self.own(0x34));
        let (slow, fall, lift) = (self.own(0x10), self.own(0x18), self.own(0x28));
        let (most_x, most_y) = (self.own(0x24), self.own(0x2c));
        let (rebounds, rebound, drag) = (self.own(0x60), self.own(0x5c), self.own(0x14));
        let free = if now.stick.iter().all(|s| s.abs() < least) {
            3
        } else if now.stick[1] < -0.5 {
            1
        } else {
            2
        };
        let was_lying = std::mem::take(&mut self.lies);
        let mut on = self.mouth(&now.hand);
        let mut by = 1.0;
        for (k, i) in (self.first_out()..self.links.len()).enumerate() {
            let pull = self.pulls[(k / 2).min(14)];
            let mut dx = by * pull[0] * jerk_x;
            if was_lying && k > 0 {
                dx *= self.own(0x30);
            }
            let l = &mut self.links[i];
            l.vel.x = toward_zero(l.vel.x + dx, slow * by).clamp(-most_x * by, most_x * by);
            l.vel.y += by * pull[1] * jerk_y;
            // (it settles at a steady fall)
            if l.vel.y > fall * by - lift {
                l.vel.y -= fall * by;
            } else if l.vel.y < -fall * by - lift {
                l.vel.y += fall * by;
            }
            l.vel.y = l.vel.y.clamp(-most_y * by, most_y * by);
            by *= fade;
            let from = l.at;
            l.at += l.vel;
            let floor = (k > free)
                .then(|| ground.lies(from, l.at, self.n.radius))
                .flatten();
            self.lies = floor.is_some();
            if let Some(y) = floor {
                l.at.y = y;
                if l.vel.y.abs() > rebounds {
                    l.vel.y *= -rebound;
                } else {
                    l.vel = Vec3::new(toward_zero(l.vel.x, drag), 0.0, l.vel.z);
                }
            }
            self.tie(i, on);
            on = self.links[i].at;
        }
    }

    /// The yo-yo and the rope: a line from the hand to what the pose holds, or hanging out.
    fn step_string(&mut self, now: &Now, ground: &Ground) {
        let end = self.last();
        let hand = self.mouth(&now.hand);
        let yoyo = self.kind == Kind::Yoyo;
        if now.state == 1 && now.starts {
            self.links[end].at = hand;
            self.links[end].out = true;
        }
        match now.state {
            1 => {
                if let Some(at) = now.end {
                    self.links[end].at = at;
                }
                self.links[end].vel = Vec3::ZERO;
                for i in (0..end).rev() {
                    let next = self.links[i + 1].at;
                    let (d, way) = apart(hand, next);
                    let was = self.links[i].out;
                    let l = &mut self.links[i];
                    l.at = hand;
                    if d > self.n.long {
                        l.at = next + way * self.n.long;
                        l.out = true;
                    } else if !was {
                        break;
                    } else if d < self.n.short {
                        l.out = false;
                    }
                }
            }
            2 => {
                if yoyo {
                    if now.starts {
                        self.links[end].vel = Vec3::new(self.own(0x24) * now.facing, self.own(0x30), 0.0);
                    }
                    let (pull, most) = (self.own(0x28), self.own(0x2c));
                    let (fall, fastest) = (self.own(0x34), self.own(0x38));
                    let l = &mut self.links[end];
                    l.vel.x = if l.vel.x.abs() < most {
                        l.vel.x + pull * now.facing
                    } else {
                        most * now.facing
                    };
                    l.vel.y = if l.vel.y.abs() < fastest {
                        l.vel.y - fall
                    } else {
                        -fastest
                    };
                    let from = l.at;
                    l.at += l.vel;
                    if let Some(y) = ground.lies(from, l.at, 2.0 * self.n.size) {
                        l.at.y = y;
                        l.vel.y = l.vel.y.max(0.0);
                    }
                } else {
                    let fall = self.n.fall;
                    let l = &mut self.links[end];
                    l.vel.y -= 0.9 * fall;
                    l.at = now.end.unwrap_or(l.at + l.vel);
                }
                self.string_out(now, ground);
                self.links[end].vel.x *= 0.9;
            }
            _ => {
                if yoyo && now.starts {
                    let d = self.links[end].at - hand;
                    self.reel = 0.1 * d.truncate().length();
                }
                let how = if yoyo { Drift::Still } else { Drift::Falling };
                self.take_in(self.reel, how, now, ground);
            }
        }
    }

    /// Links come out up to a number of them; then the end is held back by the hand.
    fn string_out(&mut self, now: &Now, ground: &Ground) {
        let end = self.last();
        let hand = self.mouth(&now.hand);
        let most = if now.most == 0 { end } else { now.most };
        for i in (0..end).rev() {
            let next = self.links[i + 1].at;
            if self.links[i].out {
                self.drift(i, Drift::Falling, now, ground);
                self.tie(i, next);
            } else if end - i > most {
                self.links[i].at = hand;
            } else {
                let (d, way) = apart(hand, next);
                if d <= self.n.long {
                    return;
                }
                self.links[i].at = next + way * self.n.long;
                self.links[i].out = true;
            }
        }
        let mut on = hand;
        for i in 0..=end {
            if i < end && !self.links[i].out {
                continue;
            }
            self.tie(i, on);
            on = self.links[i].at;
        }
    }

    /// The links to draw on a frame that ended in state `state`.
    pub fn drawn(&self, state: u8, now: &Now) -> Vec<Drawn> {
        let n = self.links.len();
        let model = |i| self.kind.model(i, n);
        if !self.links[n - 1].out || state == 0 {
            // the end is in the hand
            let (ahead, size) = match self.kind {
                Kind::Beam => return Vec::new(),
                Kind::Hook => (6.0, 1.0),
                Kind::Whip => (0.1, 1.0),
                Kind::Yoyo => (1.8 * self.n.size, self.n.size),
                Kind::Rope => (0.0, 1.0),
            };
            let at = Mat4::from_translation(Vec3::Z * ahead) * Mat4::from_scale(Vec3::splat(size));
            return vec![(model(n - 1), now.hand * at)];
        }
        let hand = self.mouth(&now.hand);
        let side = Vec3::X * if now.facing < 0.0 { -1.0 } else { 1.0 };
        let mut out = Vec::new();
        for (i, l) in self.links.iter().enumerate().filter(|(_, l)| l.out) {
            let end = i + 1 == n;
            let near = match i.checked_sub(1).map(|k| self.links[k]) {
                Some(b) if b.out => b.at,
                _ => hand,
            };
            let far = self.links.get(i + 1).map_or(l.at, |l| l.at);
            let level = match self.kind {
                Kind::Yoyo => end,
                Kind::Hook => end && (6..=8).contains(&state),
                _ => false,
            };
            let way = if level { side } else { far - near };
            let size = match self.kind {
                Kind::Yoyo if !end => self.own(0x0c) * self.n.size,
                _ => self.n.size,
            };
            out.push((model(i), along(l.at, way) * Mat4::from_scale(Vec3::splat(size))));
        }
        out
    }
}

/// How a link model looks after `clock` frames: its root stands as the chain places it, and the
/// yo-yo (`turned`) has turned so far on its joint.
pub fn look(clock: f32, turned: Option<f32>) -> Look {
    let mut l = Look::plain(clock);
    l.size = Some(Vec3::ONE);
    l.changes.extend((0..3).map(|a| (0, Change::TurnTo(a, 0.0))));
    if let Some(t) = turned {
        l.changes.push((1, Change::Turn(0, t)));
    }
    l
}

/// How far `a` is from `b`, and the way there (zero when they are at one place).
fn apart(a: Vec3, b: Vec3) -> (f32, Vec3) {
    let d = (a - b).length();
    (d, if d == 0.0 { Vec3::ZERO } else { (a - b) / d })
}

fn toward_zero(v: f32, by: f32) -> f32 {
    v.signum() * (v.abs() - by).max(0.0)
}

/// A place turned so that its z axis goes along `way`, its y axis as far up as it can
/// (`it_802A6DC8`).
fn along(at: Vec3, way: Vec3) -> Mat4 {
    let z = way.normalize_or_zero();
    let up = if z.y > 0.9999 {
        Vec3::NEG_X
    } else if z.y < -0.9999 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let x = up.cross(z).normalize_or_zero();
    let y = z.cross(x).normalize_or_zero();
    Mat4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), at.extend(1.0))
}

/// A number in 0..1 for link `i` on the frame with the dice `seed` (the game's own aren't in the
/// replay).
fn dice(seed: u32, i: u32, k: u32) -> f32 {
    let mut h = seed ^ i.wrapping_mul(0x9E37_79B9) ^ k.wrapping_mul(0x85EB_CA6B);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Attributes with these numbers at these places.
    fn own(len: usize, whole: &[(usize, u32)], real: &[(usize, f32)]) -> Vec<u32> {
        let mut out = vec![0; len / 4];
        whole.iter().for_each(|(at, v)| out[at / 4] = *v);
        real.iter().for_each(|(at, v)| out[at / 4] = v.to_bits());
        out
    }

    fn hook() -> Chain {
        let real = [
            (0x00, 0.5),
            (0x08, 0.5),
            (0x10, 2.0),
            (0x18, 3.0),
            (0x1c, 0.1),
            (0x20, 4.0),
            (0x24, 5.0),
            (0x28, 0.05),
            (0x4c, 1.0),
            (0x50, 1.5),
        ];
        Chain::new(Kind::Hook, &own(0x60, &[(0x0c, 10)], &real), false, 1.0).unwrap()
    }

    fn at_hand(state: u8, starts: bool) -> Now {
        Now {
            state,
            starts,
            // (the hook leaves it 6 along its z axis)
            hand: Mat4::from_translation(Vec3::new(0.0, 10.0, -6.0)),
            facing: 1.0,
            ..Now::default()
        }
    }

    /// Every link is within a link's length of the next.
    fn holds_together(c: &Chain) {
        let out: Vec<_> = c.links.iter().filter(|l| l.out).collect();
        for w in out.windows(2) {
            assert!((w[0].at - w[1].at).length() <= c.n.long + 1e-3);
        }
    }

    #[test]
    fn links_come_out_as_the_end_flies() {
        let (mut c, none) = (hook(), Ground::default());
        c.step(&at_hand(1, true), &none);
        assert_eq!(c.end(), Vec3::new(3.0, 10.0, 0.0));
        for _ in 0..3 {
            c.step(&at_hand(1, false), &none);
            holds_together(&c);
        }
        assert_eq!(c.end().x, 12.0);
        // 2 long each: six, and the end
        assert_eq!(c.links.iter().filter(|l| l.out).count(), 7);
        assert_eq!(c.drawn(1, &at_hand(1, false)).len(), 7);
    }

    #[test]
    fn it_goes_no_farther_than_it_is_long_and_comes_back() {
        let (mut c, none) = (hook(), Ground::default());
        for i in 0..20 {
            c.step(&at_hand(1, i == 0), &none);
        }
        holds_together(&c);
        assert_eq!(c.share_out(), 1.0);
        assert!((c.end() - Vec3::new(0.0, 10.0, 0.0)).length() <= 20.0 + 1e-3);
        for i in 0..20 {
            c.step(&at_hand(4, i == 0), &none);
        }
        assert_eq!(c.links.iter().filter(|l| l.out).count(), 1);
        assert_eq!(c.drawn(0, &at_hand(0, false)).len(), 1);
    }

    #[test]
    fn it_falls_onto_the_floor() {
        let mut c = hook();
        let floor = Ground {
            floors: vec![[[-50.0, 0.0], [50.0, 0.0]]],
            walls: Vec::new(),
        };
        for i in 0..7 {
            c.step(&at_hand(1, i == 0), &floor);
        }
        for i in 0..80 {
            c.step(&at_hand(3, i == 0), &floor);
        }
        holds_together(&c);
        // (it reaches one down)
        assert!((c.end().y - 1.0).abs() < 1e-3, "{}", c.end());
        // beside the floor nothing stops it
        assert_eq!(
            floor.lies(Vec3::new(60.0, 5.0, 0.0), Vec3::new(60.0, -5.0, 0.0), 1.0),
            None
        );
    }

    #[test]
    fn it_stops_at_a_wall() {
        let mut c = hook();
        let wall = Ground {
            floors: Vec::new(),
            walls: vec![[[20.0, 0.0], [20.0, 30.0]], [[15.0, 0.0], [15.0, 5.0]]],
        };
        for i in 0..7 {
            c.step(&at_hand(1, i == 0), &wall);
        }
        // (it reaches one ahead)
        assert_eq!(c.end().x, 19.0);
        assert_eq!(
            wall.meets(Vec3::new(30.0, 3.0, 0.0), Vec3::new(10.0, 3.0, 0.0), 1.0),
            Some(21.0)
        );
        assert_eq!(wall.meets(Vec3::ZERO, Vec3::new(10.0, 3.0, 0.0), 1.0), None);
    }

    #[test]
    fn a_longer_one_reaches_out_of_the_air_and_holds_on() {
        let real = [(0x08, 0.5), (0x10, 2.0), (0x18, 3.0), (0x4c, 1.0), (0x50, 1.5)];
        let o = own(0x60, &[(0x0c, 10)], &real);
        let mut c = Chain::new(Kind::Hook, &o, true, 1.0).unwrap();
        assert_eq!(c.links.len(), 15);
        let none = Ground::default();
        for i in 0..4 {
            c.step(&at_hand(1, i == 0), &none);
        }
        let end = c.end();
        for state in [6, 6, 8, 8, 7] {
            c.step(&at_hand(state, false), &none);
            assert_eq!(c.end(), end);
        }
    }

    #[test]
    fn the_code_that_ran_is_the_one_before_its_own_change() {
        assert_eq!(Kind::Hook.ran(0, 1), 1);
        assert_eq!(Kind::Hook.ran(1, 3), 1);
        assert_eq!(Kind::Beam.ran(1, 5), 1);
        assert_eq!(Kind::Beam.ran(5, 5), 5);
        assert_eq!(Kind::Whip.ran(3, 4), 4);
        assert_eq!(Kind::Yoyo.ran(1, 2), 2);
    }

    #[test]
    fn a_string_runs_straight_from_the_hand_to_the_yoyo() {
        let o = own(
            0x60,
            &[(0x00, 20), (0x04, 9), (0x08, 11)],
            &[(0x0c, 1.0), (0x10, 0.7)],
        );
        let mut c = Chain::new(Kind::Yoyo, &o, false, 1.0).unwrap();
        let none = Ground::default();
        let at = Vec3::new(6.5, 10.0, 0.0);
        let now = |starts| Now {
            end: Some(at),
            hand: Mat4::from_translation(Vec3::Y * 10.0),
            ..at_hand(1, starts)
        };
        c.step(&now(true), &none);
        c.step(&now(false), &none);
        assert_eq!(c.end(), at);
        let out: Vec<Vec3> = c.links.iter().filter(|l| l.out).map(|l| l.at).collect();
        assert_eq!(out.len(), 7);
        assert!(out.iter().all(|p| p.y == 10.0 && (0.0..=6.5).contains(&p.x)));
        // the yo-yo itself is the other model, level
        let d = c.drawn(1, &now(false));
        assert_eq!((d[0].0, d[6].0), (0, 1));
        assert!((d[6].1.z_axis.truncate() - Vec3::X).length() < 1e-5);
    }

    #[test]
    fn broken_attributes_give_no_chain() {
        assert!(Chain::new(Kind::Hook, &[], false, 1.0).is_none());
        assert!(Chain::new(Kind::Whip, &[0; 27], false, 1.0).is_none());
        assert!(Chain::new(Kind::Rope, &[u32::MAX; 11], false, 1.0).is_none());
    }
}
