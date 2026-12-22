//! What floors sound like: stepping, landing and falling on wood, grass, water and so on (the
//! game's tables behind `mpLib_80056A1C` and beside, read from the user's executable).

use super::{SoundId, is_sound};
use crate::motion::{read, sections};

/// Where the table of the stages is (its number, and where its materials are), how many it has,
/// and how many materials each.
const STAGES_AT: u32 = 0x803B_F248;
const STAGES: usize = 0x47;
const MATERIALS: usize = 20;
/// The words of a material: a number of its friction, then for each of three touches four sounds
/// and three words more (whether the usual sound is heard too, a graphic effect, one unused).
const WORDS: usize = 22;

/// What is heard as a fighter touches a floor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Floor {
    /// The floor's own sound (of falling: from the hardest to the softest).
    pub own: [Option<SoundId>; 3],
    /// Whether the usual one is heard as well.
    pub usual: bool,
}

/// A floor like any other.
pub const PLAIN: Floor = Floor {
    own: [None; 3],
    usual: true,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Material {
    steps: Floor,
    lands: Floor,
    falls: Floor,
}

/// The floors of one stage, by material.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Floors(Vec<Material>);

impl Floors {
    /// Those of the stage with the replay's id `stage`.
    pub fn from_dol(dol: &[u8], stage: u16) -> Option<Floors> {
        // the game's own number of the stage
        let own: u32 = match stage {
            2 => 0x0C,
            3 => 0x10,
            8 => 0x0A,
            28 => 0x1C,
            31 => 0x24,
            32 => 0x25,
            _ => return None,
        };
        let secs = sections(dol).ok()?;
        let words = |at: u32, n: usize| -> Option<Vec<u32>> {
            let b = read(dol, &secs, at, u32::try_from(n * 4).ok()?)?;
            Some(
                b.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|w| u32::from_be_bytes(*w))
                    .collect(),
            )
        };
        let all = words(STAGES_AT, STAGES * 2)?;
        let of = all.as_chunks::<2>().0.iter().find(|s| s[0] == own)?[1];
        let each = words(of, MATERIALS)?;
        let materials = each.into_iter().map(|at| Some(material(&words(at, WORDS)?)));
        Some(Floors(materials.collect::<Option<_>>()?))
    }

    fn of(&self, material: u8, what: impl Fn(&Material) -> Floor) -> Floor {
        self.0.get(usize::from(material)).map_or(PLAIN, what)
    }

    pub fn step(&self, material: u8) -> Floor {
        self.of(material, |m| m.steps)
    }

    pub fn land(&self, material: u8) -> Floor {
        self.of(material, |m| m.lands)
    }

    pub fn fall(&self, material: u8) -> Floor {
        self.of(material, |m| m.falls)
    }
}

fn material(w: &[u32]) -> Material {
    let touch = |i: usize| {
        let word = |k: usize| w.get(1 + i * 7 + k).copied().unwrap_or(u32::MAX);
        let own = |k: usize| Some(word(k)).filter(|id| is_sound(*id));
        if own(0).is_none() {
            return PLAIN;
        }
        Floor {
            // (the third is never used)
            own: [own(0), own(1), own(3)],
            usual: word(4) != 0,
        }
    };
    Material {
        steps: touch(0),
        lands: touch(1),
        falls: touch(2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floors_have_sounds_of_their_own() {
        let mut w = vec![0u32; WORDS];
        w[1..5].fill(335);
        w[5] = 1;
        w[8..12].fill(526);
        w[15..19].fill(u32::MAX);
        let m = Floors(vec![material(&w)]);
        assert_eq!(m.step(0).own[0], Some(335));
        assert!(m.step(0).usual && !m.land(0).usual);
        assert_eq!(m.land(0).own[0], Some(526));
        assert_eq!((m.fall(0), m.step(7)), (PLAIN, PLAIN));
    }

    #[test]
    fn floors_of_the_disc() {
        let Some(iso) = crate::iso::env_iso() else {
            return;
        };
        let mut files = crate::iso::GameFiles::open_iso(&iso).unwrap();
        let dol = files.read_dol().unwrap();
        for stage in [2, 3, 8, 28, 31, 32] {
            let f = Floors::from_dol(&dol, stage).unwrap();
            assert_eq!(f.0.len(), MATERIALS);
            assert_eq!(f.step(0), PLAIN);
            // shallow water
            assert!(f.step(10).own[0].is_some() && !f.land(10).usual, "{stage}: {f:?}");
        }
        assert_eq!(Floors::from_dol(&dol, 999), None);
    }
}
