//! The ground of a stage, from its collision data (`coll_data` in its file): what chains lie on
//! and catch, and which way the floor under a fighter leans.

use crate::stage::StageFile;
use glam::{Vec2, Vec3};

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
        }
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
