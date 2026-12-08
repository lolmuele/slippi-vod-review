//! Aerial landing lag per character, for telling edge cancels from L-cancels.
//!
//! The numbers are slippi-js v9.1.3's (`src/common/melee/framedata.json`, read through
//! `framedataUtils.ts`), <https://github.com/project-slippi/slippi-js>, © Project Slippi contributors,
//! LGPL-3.0-or-later; distributed here under GPL-3.0-or-later.

/// The five aerials, in the column order of [`LANDING_LAG`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aerial {
    Nair = 0,
    Fair = 1,
    Bair = 2,
    Uair = 3,
    Dair = 4,
}

/// `(landing lag, L-cancelled landing lag)` in frames, by internal character id, then [`Aerial`].
const LANDING_LAG: [[(u32, u32); 5]; 27] = [
    /* 0x00 Mario */ [(16, 8), (21, 10), (15, 7), (15, 7), (23, 11)],
    /* 0x01 Fox */ [(15, 7), (22, 11), (20, 10), (18, 9), (18, 9)],
    /* 0x02 Captain Falcon */ [(15, 7), (19, 9), (18, 9), (15, 7), (24, 12)],
    /* 0x03 Donkey Kong */ [(20, 10), (30, 15), (15, 7), (25, 12), (31, 15)],
    /* 0x04 Kirby */ [(15, 7), (20, 10), (15, 7), (15, 7), (20, 10)],
    /* 0x05 Bowser */ [(30, 15), (30, 15), (35, 17), (30, 15), (40, 20)],
    /* 0x06 Link */ [(15, 7), (15, 7), (15, 7), (30, 15), (50, 25)],
    /* 0x07 Sheik */ [(16, 8), (16, 8), (16, 8), (24, 12), (20, 10)],
    /* 0x08 Ness */ [(22, 11), (18, 9), (18, 9), (18, 9), (28, 14)],
    /* 0x09 Peach */ [(17, 8), (25, 12), (15, 7), (15, 7), (15, 7)],
    /* 0x0a Popo */ [(20, 10), (20, 10), (20, 10), (32, 16), (25, 12)],
    /* 0x0b Nana */ [(20, 10), (20, 10), (20, 10), (32, 16), (25, 12)],
    /* 0x0c Pikachu */ [(15, 7), (20, 10), (30, 15), (26, 13), (40, 20)],
    /* 0x0d Samus */ [(15, 7), (15, 7), (15, 7), (15, 7), (15, 7)],
    /* 0x0e Yoshi */ [(15, 7), (21, 10), (15, 7), (19, 9), (26, 13)],
    /* 0x0f Jigglypuff */ [(20, 10), (20, 10), (20, 10), (20, 10), (30, 15)],
    /* 0x10 Mewtwo */ [(26, 13), (25, 12), (28, 14), (20, 10), (28, 14)],
    /* 0x11 Luigi */ [(15, 7), (25, 12), (15, 7), (15, 7), (18, 9)],
    /* 0x12 Marth */ [(15, 7), (15, 7), (24, 12), (15, 7), (32, 16)],
    /* 0x13 Zelda */ [(18, 9), (18, 9), (18, 9), (25, 12), (24, 12)],
    /* 0x14 Young Link */ [(15, 7), (15, 7), (15, 7), (30, 15), (50, 25)],
    /* 0x15 Dr. Mario */ [(18, 9), (25, 12), (18, 9), (18, 9), (24, 12)],
    /* 0x16 Falco */ [(15, 7), (22, 11), (20, 10), (18, 9), (18, 9)],
    /* 0x17 Pichu */ [(12, 6), (15, 7), (18, 9), (18, 9), (26, 13)],
    /* 0x18 Mr. Game & Watch */ [(15, 7), (25, 12), (18, 9), (15, 7), (20, 10)],
    /* 0x19 Ganondorf */ [(25, 12), (25, 12), (25, 12), (25, 12), (35, 17)],
    /* 0x1a Roy */ [(20, 10), (20, 10), (24, 12), (18, 9), (32, 16)],
];

/// `(landing lag, L-cancelled landing lag)` of `aerial` for internal character `character`.
pub fn landing_lag(character: u8, aerial: Aerial) -> Option<(u32, u32)> {
    LANDING_LAG
        .get(usize::from(character))
        .map(|row| row[aerial as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_by_internal_id() {
        assert_eq!(landing_lag(0x01, Aerial::Dair), Some((18, 9))); // Fox
        assert_eq!(landing_lag(0x12, Aerial::Dair), Some((32, 16))); // Marth
        assert_eq!(landing_lag(0x1b, Aerial::Nair), None);
    }
}
