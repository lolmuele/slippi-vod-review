//! How a fighter shakes in place: frozen by a hit, and while it holds a smash attack. The moves
//! are lists of offsets in the common data (`ftLoadCommonData` +0x24 and +0x2C), one a frame,
//! over and over (`ftCo_80090594`, `ftCo_800DEEE8`).

use crate::hsd::archive::Archive;

/// Which way a hit shakes, by the place in the file's list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shaking {
    /// Hit in the air: up and down.
    Air,
    /// Hit on the ground: back and forth.
    Ground,
    /// Hit by electricity.
    Electric,
}

/// More offsets than this in a list is a damaged file.
const MAX_OFFSETS: u32 = 64;

/// The lists, as the user's file has them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shakes {
    hits: [Vec<[f32; 2]>; 3],
    charge: Vec<[f32; 2]>,
    /// The frames a hit shakes: its hitlag times the first, plus the second.
    frames: [f32; 2],
}

fn offsets(a: &Archive, at: u32) -> Option<Vec<[f32; 2]>> {
    let list = a.ptr(at).ok()??;
    let n = a.u32(at.checked_add(4)?).ok().filter(|n| *n <= MAX_OFFSETS)?;
    (0..n)
        .map(|i| {
            let f = |o: u32| a.f32(list + 8 * i + o).ok().filter(|v| v.is_finite());
            Some([f(0)?, f(4)?])
        })
        .collect()
}

impl Shakes {
    /// Read from `PlCo.dat`, whose `ftLoadCommonData` is at `root`; `None` when it has none.
    pub fn parse(a: &Archive, root: u32) -> Option<Shakes> {
        let hits = a.ptr(root.checked_add(0x24)?).ok()??;
        let charge = a.ptr(root + 0x2c).ok()??;
        let data = a.ptr(root).ok()??;
        let f = |o: u32| a.f32(data + o).ok().filter(|v| v.is_finite());
        Some(Shakes {
            hits: [offsets(a, hits)?, offsets(a, hits + 8)?, offsets(a, hits + 16)?],
            charge: offsets(a, charge)?,
            frames: [f(0x168)?, f(0x16c)?],
        })
    }

    /// The offset (x along the way the fighter faces, y) `since` frames after a hit that froze it
    /// for `hitlag` frames.
    pub fn hit(&self, kind: Shaking, hitlag: f32, since: i32) -> [f32; 2] {
        let frames = (self.frames[0] * hitlag + self.frames[1]) as i32;
        if since < 0 || since >= frames {
            return [0.0; 2];
        }
        nth(&self.hits[kind as usize], since)
    }

    /// The offset `since` frames after it started holding a smash attack.
    pub fn charge(&self, since: i32) -> [f32; 2] {
        nth(&self.charge, since)
    }
}

fn nth(list: &[[f32; 2]], since: i32) -> [f32; 2] {
    let n = usize::try_from(since)
        .ok()
        .and_then(|s| s.checked_rem(list.len()));
    n.and_then(|n| list.get(n)).copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::Builder;

    #[test]
    fn a_hit_shakes_as_long_as_its_hitlag_says() {
        let s = Shakes {
            hits: [vec![[0.0, 1.0], [0.0, 2.0]], vec![[3.0, 0.0]], Vec::new()],
            charge: vec![[-1.0, 0.0], [1.0, 0.0]],
            frames: [1.0, 1.0],
        };
        let y: Vec<f32> = (-1..5).map(|n| s.hit(Shaking::Air, 3.0, n)[1]).collect();
        assert_eq!(y, [0.0, 1.0, 2.0, 1.0, 2.0, 0.0]);
        assert_eq!(s.hit(Shaking::Ground, 3.0, 2), [3.0, 0.0]);
        assert_eq!(s.hit(Shaking::Electric, 3.0, 0), [0.0; 2]);
        assert_eq!([s.charge(0), s.charge(3)], [[-1.0, 0.0], [1.0, 0.0]]);
    }

    #[test]
    fn reads_the_common_lists() {
        let mut b = Builder::default();
        let root = b.alloc(0x40);
        let data = b.alloc(0x200);
        b.put_f32(data + 0x168, 0.5);
        b.put_f32(data + 0x16c, 2.0);
        b.put_ptr(root, data);
        let list = b.alloc(16);
        b.put_f32(list + 4, -3.0);
        b.put_f32(list + 8, 1.5);
        let hits = b.alloc(24);
        for i in 0..3 {
            b.put_ptr(hits + 8 * i, list);
            b.put_u32(hits + 8 * i + 4, 2);
        }
        b.put_ptr(root + 0x24, hits);
        b.put_ptr(root + 0x2c, hits);
        b.publics.push(("ftLoadCommonData".into(), root));
        let a = Archive::parse(&b.build()).unwrap();
        let s = Shakes::parse(&a, root).unwrap();
        assert_eq!(s.hit(Shaking::Air, 4.0, 0), [0.0, -3.0]);
        assert_eq!(s.hit(Shaking::Air, 4.0, 3), [1.5, 0.0]);
        assert_eq!(s.hit(Shaking::Air, 4.0, 4), [0.0; 2]);
        // a count no list has
        b.put_u32(hits + 4, 1000);
        let a = Archive::parse(&b.build()).unwrap();
        assert_eq!(Shakes::parse(&a, root), None);
    }
}
