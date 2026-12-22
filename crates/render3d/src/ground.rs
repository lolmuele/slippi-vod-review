//! The ground of a stage, from its collision data (`coll_data` in its file): what chains lie on
//! and catch, and which way the floor under a fighter leans.

use crate::stadium;
use crate::stage::StageFile;
use glam::{Vec2, Vec3};

/// How much higher than they are floors stop what hangs on fighters.
const RAISED: f32 = 0.1;

/// How near its floor a fighter is that stands on it.
const NEAR: f32 = 0.5;

/// The height of `line` at `x`.
fn height([a, b]: &Line, x: f32) -> f32 {
    let t = ((x - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0);
    a[1] + (b[1] - a[1]) * t
}

/// The direction up from a floor.
fn up([a, b]: &Line) -> Vec2 {
    Vec2::new(a[1] - b[1], b[0] - a[0]).normalize_or(Vec2::Y)
}

/// A straight piece of the ground: from one end to the other (x, y).
type Line = [[f32; 2]; 2];

/// The ground of a stage that doesn't move.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ground {
    /// Left to right.
    pub floors: Vec<Line>,
    pub walls: Vec<Line>,
    /// Every floor that isn't an ordinary one.
    pub special: Vec<Special>,
    /// What shallow water splashes as.
    pub splashes: Splashes,
}

/// A floor that isn't an ordinary one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Special {
    pub line: Line,
    pub material: u8,
    /// Which of Pokémon Stadium's fields it comes up with (its type in replays). `None`: always
    /// there.
    pub field: Option<u16>,
}

/// The material of a floor under shallow water.
pub const WATER: u8 = 10;

/// What a fighter does on the floor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Touch {
    Step,
    Land,
    /// Knocked down on it.
    Fall,
}

/// The generators a stage's water starts, of its own particle bank, by [`Touch`] (none: as on
/// other floors).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Splashes([Option<u32>; 3]);

impl Splashes {
    /// Those of a stage's file (the game's material tables: `mpLib_80056A54` and beside).
    fn of(name: &str) -> Splashes {
        Splashes(match name {
            "GrIz.dat" => [Some(0x7537), Some(0x7538), Some(0x753B)],
            _ if name.starts_with("GrPs") => [Some(0x754A), Some(0x7539), None],
            _ => [None; 3],
        })
    }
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
        let material = |k: u16| -> u8 {
            let flags = a.u16(lines + 0x10 * u32::from(k) + 0xe);
            flags.map_or(0, |v| (v & 0xff) as u8)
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
        let mut special = Vec::new();
        let transforms = stage.name.starts_with("GrPs");
        for group in 0..count.clamp(0, 64) as u32 {
            let g = groups + 0x28 * group;
            let (first, n) = (a.u16(g).ok()?, a.u16(g + 2).ok()?);
            let other = (0..n.min(1024))
                .filter_map(|k| first.checked_add(k))
                .filter(|k| material(*k) != 0);
            special.extend(
                other
                    .filter_map(|k| {
                        Some(Special {
                            line: line(k)?,
                            material: material(k),
                            field: transforms.then(|| stadium::field_of(group)).flatten(),
                        })
                    })
                    .filter(|s| s.line[0][0] < s.line[1][0]),
            );
            let mut floors = list(g)?;
            floors.retain(|l| l[0][0] < l[1][0]);
            let walls = [list(g + 8)?, list(g + 12)?].concat();
            all.push(Ground {
                floors,
                walls,
                ..Ground::default()
            });
        }
        if matches!(
            stage.name.as_str(),
            "GrPs.dat" | "GrPs.usd" | "GrIz.dat" | "GrSt.dat"
        ) {
            let widest = |g: &Ground| g.floors.iter().map(|l| l[1][0] - l[0][0]).fold(0.0, f32::max);
            all.sort_by(|p, q| widest(q).total_cmp(&widest(p)));
            all.truncate(1);
        }
        let mut out = Ground {
            special,
            splashes: Splashes::of(&stage.name),
            ..Ground::default()
        };
        for g in all {
            out.floors.extend(g.floors);
            out.walls.extend(g.walls);
        }
        Some(out)
    }

    /// The generator a fighter at (`x`, `y`) starts who steps, lands or falls on water while
    /// Pokémon Stadium's `field` is up: the game's effect id. `None` elsewhere.
    pub fn splash(&self, x: f32, y: f32, field: u16, how: Touch) -> Option<u32> {
        self.splashes.0[how as usize].filter(|_| self.material(x, y, field) == WATER)
    }

    /// What the floor a fighter at (`x`, `y`) stands on is made of while Pokémon Stadium's
    /// `field` is up (0: an ordinary one).
    pub fn material(&self, x: f32, y: f32, field: u16) -> u8 {
        let on = |l: &Line| (l[0][0]..=l[1][0]).contains(&x) && (height(l, x) - y).abs() < NEAR;
        let mut up = self.special.iter().filter(|s| s.field.is_none_or(|f| f == field));
        up.find(|s| on(&s.line)).map_or(0, |s| s.material)
    }

    /// The floor a fighter at (`x`, `y`) stands on.
    fn under(&self, x: f32, y: f32) -> Option<usize> {
        let far = |l: &Line| (height(l, x) - y).abs();
        let on = |(_, l): &(usize, &Line)| (l[0][0] - NEAR..=l[1][0] + NEAR).contains(&x) && far(l) < NEAR;
        let all = self.floors.iter().enumerate().filter(on);
        all.min_by(|(_, p), (_, q)| far(p).total_cmp(&far(q)))
            .map(|(i, _)| i)
    }

    /// The direction up from the floor under a fighter at (`x`, `y`): straight up when it isn't
    /// on one that is known (platforms that move are level).
    pub fn normal(&self, x: f32, y: f32) -> Vec2 {
        self.under(x, y).map_or(Vec2::Y, |i| up(&self.floors[i]))
    }

    /// The height and the direction up of the floor a fighter at `on` stands on, at `x`: the
    /// floors that go on from it count too. Past its ends the height of the nearest, and no
    /// direction. `None` when it isn't on one.
    pub fn along(&self, on: Vec2, x: f32) -> Option<(f32, Option<Vec2>)> {
        let mut i = self.under(on.x, on.y)?;
        // (no floor has more pieces)
        for _ in 0..self.floors.len() {
            let l = &self.floors[i];
            if (l[0][0]..=l[1][0]).contains(&x) {
                return Some((height(l, x), Some(up(l))));
            }
            let (end, side) = if x < l[0][0] { (l[0], 1) } else { (l[1], 0) };
            let next = self.floors.iter().position(|m| m[side] == end);
            let Some(n) = next else {
                return Some((end[1], None));
            };
            i = n;
        }
        None
    }

    /// How long the floor a fighter at `on` stands on is, and the directions up of those before
    /// and after it. `None` when it isn't on one.
    pub fn beside(&self, on: Vec2) -> Option<(f32, [Option<Vec2>; 2])> {
        let [a, b] = self.floors[self.under(on.x, on.y)?];
        let before = self.floors.iter().find(|m| m[1] == a).map(up);
        let after = self.floors.iter().find(|m| m[0] == b).map(up);
        Some((Vec2::from(a).distance(Vec2::from(b)), [before, after]))
    }

    /// The height at which the way from `a` to `b` first goes down through a floor, each taken
    /// [`RAISED`] higher than it is (`mpCheckFloor`).
    pub fn crossed(&self, a: Vec2, b: Vec2) -> Option<f32> {
        let through = |l: &Line| {
            let slope = (l[1][1] - l[0][1]) / (l[1][0] - l[0][0]);
            let above = |p: Vec2| p.y - (l[0][1] + RAISED + slope * (p.x - l[0][0]));
            let (from, to) = (above(a), above(b));
            let t = from / (from - to);
            let at = a.lerp(b, t);
            let hit = from >= 0.0 && to < 0.0 && (l[0][0]..=l[1][0]).contains(&at.x);
            hit.then_some((t, at.y))
        };
        let first = self.floors.iter().filter_map(through);
        first.min_by(|p, q| p.0.total_cmp(&q.0)).map(|(_, y)| y)
    }

    /// Whether a fighter at (`x`, `y`) stands on a floor that is known.
    pub fn holds(&self, x: f32, y: f32) -> bool {
        self.under(x, y).is_some()
    }

    /// Where something that reaches `r` down comes to lie on its way from `from` to `to`: how
    /// high.
    pub(crate) fn lies(&self, from: Vec3, to: Vec3, r: f32) -> Option<f32> {
        self.floors
            .iter()
            .filter(|l| (l[0][0]..=l[1][0]).contains(&to.x))
            .filter(|l| from.y - r >= height(l, from.x) - 0.01 && to.y - r < height(l, to.x))
            .map(|l| height(l, to.x) + r)
            .max_by(f32::total_cmp)
    }

    /// Where something that reaches `r` ahead comes up against a wall on its way from `from` to
    /// `to`: how far to the side.
    pub(crate) fn meets(&self, from: Vec3, to: Vec3, r: f32) -> Option<f32> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Level, then down to the right.
    fn hill() -> Ground {
        Ground {
            floors: vec![[[0.0, 0.0], [10.0, 0.0]], [[10.0, 0.0], [20.0, -5.0]]],
            walls: Vec::new(),
            ..Ground::default()
        }
    }

    #[test]
    fn water_splashes_only_where_it_is() {
        let g = Ground {
            special: vec![Special {
                line: [[-60.0, 0.0], [60.0, 0.0]],
                material: WATER,
                field: None,
            }],
            splashes: Splashes::of("GrIz.dat"),
            ..Ground::default()
        };
        assert_eq!(g.splash(10.0, 0.1, 5, Touch::Land), Some(0x7538));
        assert_eq!(g.splash(10.0, 28.0, 5, Touch::Land), None);
        assert_eq!(g.splash(70.0, 0.0, 5, Touch::Step), None);
        let mut stadium = Ground {
            splashes: Splashes::of("GrPs.usd"),
            ..g
        };
        stadium.special[0].field = Some(9);
        assert_eq!(stadium.splash(0.0, 0.0, 9, Touch::Step), Some(0x754A));
        assert_eq!(stadium.splash(0.0, 0.0, 9, Touch::Fall), None);
        // (another field is up)
        assert_eq!(stadium.splash(0.0, 0.0, 5, Touch::Step), None);
        assert_eq!(Splashes::of("GrSt.dat"), Splashes::default());
    }

    #[test]
    fn the_floor_under_a_fighter_leans() {
        let g = hill();
        assert_eq!(g.normal(5.0, 0.0), Vec2::Y);
        let n = g.normal(15.0, -2.5);
        assert!((n - Vec2::new(5.0, 10.0).normalize()).length() < 1e-6);
        // above it, beside it
        assert_eq!(g.normal(15.0, 10.0), Vec2::Y);
        assert_eq!(g.normal(30.0, -5.0), Vec2::Y);
    }

    #[test]
    fn what_goes_down_through_it_is_stopped() {
        let g = hill();
        let down = |x: f32, from: f32, to: f32| g.crossed(Vec2::new(x, from), Vec2::new(x, to));
        assert!((down(5.0, 1.0, -1.0).unwrap() - RAISED).abs() < 1e-5);
        assert!((down(15.0, 0.0, -9.0).unwrap() - (RAISED - 2.5)).abs() < 1e-5);
        // up through it, below it, beside it
        assert_eq!(down(5.0, -1.0, 1.0), None);
        assert_eq!(down(5.0, -1.0, -2.0), None);
        assert_eq!(down(-1.0, 1.0, -1.0), None);
        assert!(g.holds(5.0, 0.0) && !g.holds(5.0, -4.0));
    }

    #[test]
    fn it_is_followed_from_piece_to_piece() {
        let g = hill();
        let on = Vec2::new(9.0, 0.0);
        assert_eq!(g.along(on, 5.0), Some((0.0, Some(Vec2::Y))));
        let (y, up) = g.along(on, 12.0).unwrap();
        assert!((y + 1.0).abs() < 1e-5 && up.unwrap().x > 0.0);
        // past its end
        assert_eq!(g.along(on, 25.0), Some((-5.0, None)));
        assert_eq!(g.along(Vec2::new(9.0, 9.0), 5.0), None);
    }
}
