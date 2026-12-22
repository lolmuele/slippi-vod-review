//! Which animation each action state plays: the game's motion-state tables, read from the user's
//! own executable (`main.dol`) at run time.
//!
//! Each action state has a 0x20-byte entry; its first word is the index of the animation in the
//! fighter's action table (`PlXx.dat`, see [`crate::actions::ActionTable`]), `-1` for a state
//! that plays none. There is one table for the 341 states every fighter shares and one per fighter
//! for its own states (341 and up). The entry's layout is HSDLib's `MEX_MoveLogic` (MIT, Ploaj:
//! `AnimationID` at +0, then flags, attack id and five callbacks); where NTSC 1.02 keeps the tables
//! and how many states each has is a port of melee-3d-viewer's `src/render3d/dol.ts`
//! (`DOL_TABLES`, `motionTableFromDol`; MIT, see `THIRD_PARTY_NOTICES`). Nothing read from the
//! executable is kept or shipped.

use crate::LoadError;
use crate::hsd::archive::HsdError;
use crate::iso::GameFiles;

/// The number of action states every fighter shares; a fighter's own states come after them.
pub const COMMON_STATES: u16 = 341;

/// Bytes per motion-state entry (HSDLib's `MEX_MoveLogic`).
const ENTRY_SIZE: u32 = 0x20;

/// Where NTSC 1.02 keeps the common table and each fighter's (by file code), and how many
/// states each has: melee-3d-viewer's `DOL_TABLES`.
const COMMON_TABLE: (u32, u32) = (0x803c_2800, 341);
const FIGHTER_TABLES: [(&str, u32, u32); 27] = [
    ("Ca", 0x803c_72b8, 23),
    ("Cl", 0x803d_0fa0, 21),
    ("Dk", 0x803c_b838, 46),
    ("Dr", 0x803d_1498, 10),
    ("Fc", 0x803d_1848, 35),
    ("Fe", 0x803d_2e80, 32),
    ("Fx", 0x803c_7788, 35),
    ("Gn", 0x803d_29f8, 23),
    ("Gw", 0x803d_23e8, 40),
    ("Kb", 0x803c_8368, 203),
    ("Kp", 0x803c_edc0, 23),
    ("Lg", 0x803d_0628, 18),
    ("Lk", 0x803c_7e18, 21),
    ("Mr", 0x803c_7120, 10),
    ("Ms", 0x803c_f420, 32),
    ("Mt", 0x803d_0b00, 20),
    ("Nn", 0x803c_d838, 26),
    ("Ns", 0x803c_c650, 36),
    ("Pc", 0x803d_1ea8, 26),
    ("Pe", 0x803c_ccb8, 30),
    ("Pk", 0x803c_dd78, 26),
    ("Pp", 0x803c_d2d0, 26),
    ("Pr", 0x803c_fef0, 32),
    ("Sk", 0x803c_c060, 24),
    ("Ss", 0x803c_e2d0, 18),
    ("Ys", 0x803c_e6d0, 28),
    ("Zd", 0x803c_fa58, 18),
];

/// The animation index of every action state: the common table and each fighter's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MotionTables {
    pub common: Vec<i32>,
    /// By fighter file code (`"Fx"`).
    pub fighters: Vec<(&'static str, Vec<i32>)>,
}

/// One loadable section of a DOL: file offset, load address, size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Section {
    off: u32,
    addr: u32,
    size: u32,
}

pub(crate) fn be32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

/// The DOL's sections (7 text, 11 data): offsets at 0x00, addresses at 0x48, sizes at 0x90.
pub(crate) fn sections(dol: &[u8]) -> Result<Vec<Section>, HsdError> {
    if dol.len() < 0x100 {
        return Err(HsdError::Malformed("no executable to read".into()));
    }
    let mut out = Vec::new();
    for i in 0..18 {
        let (Some(off), Some(addr), Some(size)) =
            (be32(dol, 4 * i), be32(dol, 0x48 + 4 * i), be32(dol, 0x90 + 4 * i))
        else {
            continue;
        };
        if size > 0 {
            out.push(Section { off, addr, size });
        }
    }
    Ok(out)
}

/// `n` bytes at load address `va`, `None` when no section holds them all.
pub(crate) fn read<'a>(dol: &'a [u8], secs: &[Section], va: u32, n: u32) -> Option<&'a [u8]> {
    secs.iter().find_map(|s| {
        let end = va.checked_add(n)?;
        if s.addr <= va && end <= s.addr.checked_add(s.size)? {
            let at = (s.off as usize).checked_add((va - s.addr) as usize)?;
            dol.get(at..at.checked_add(n as usize)?)
        } else {
            None
        }
    })
}

impl MotionTables {
    /// Read the tables from Melee NTSC 1.02's executable; an error when it isn't that game's
    /// (its first two states, the deaths down and left, play no animation: `-1` there).
    pub fn from_dol(dol: &[u8]) -> Result<MotionTables, HsdError> {
        let secs = sections(dol)?;
        let column = |(va, count): (u32, u32)| -> Result<Vec<i32>, HsdError> {
            let b = read(dol, &secs, va, count * ENTRY_SIZE)
                .ok_or_else(|| HsdError::Malformed(format!("not Melee NTSC 1.02: nothing at {va:#010x}")))?;
            Ok(b.as_chunks::<{ ENTRY_SIZE as usize }>()
                .0
                .iter()
                .map(|e| i32::from_be_bytes([e[0], e[1], e[2], e[3]]))
                .collect())
        };
        let common = column(COMMON_TABLE)?;
        if common.first() != Some(&-1) || common.get(1) != Some(&-1) {
            return Err(HsdError::Malformed(
                "not Melee NTSC 1.02: its action tables are elsewhere".into(),
            ));
        }
        let fighters = FIGHTER_TABLES
            .iter()
            .map(|&(code, va, n)| Ok((code, column((va, n))?)))
            .collect::<Result<_, HsdError>>()?;
        Ok(MotionTables { common, fighters })
    }

    /// Read the executable from `files` and its tables.
    pub fn load(files: &mut GameFiles) -> Result<MotionTables, LoadError> {
        let dol = files.read_dol().map_err(|e| LoadError::read("main.dol", e))?;
        MotionTables::from_dol(&dol).map_err(|source| LoadError::Damaged {
            file: "main.dol".into(),
            source,
        })
    }

    /// The action-table index of the animation fighter `code` plays in action state `state`;
    /// `None` for a state that plays none or that the fighter doesn't have.
    pub fn animation_index(&self, code: &str, state: u16) -> Option<usize> {
        let id = if state < COMMON_STATES {
            *self.common.get(usize::from(state))?
        } else {
            let (_, own) = self.fighters.iter().find(|(c, _)| *c == code)?;
            *own.get(usize::from(state - COMMON_STATES))?
        };
        usize::try_from(id).ok()
    }

    /// The number of states fighter `code` has of its own (after the common ones).
    pub fn own_states(&self, code: &str) -> usize {
        self.fighters
            .iter()
            .find(|(c, _)| *c == code)
            .map_or(0, |(_, t)| t.len())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A DOL with one data section loaded at 0x803c0000 holding every table: the common one's
    /// state `s` names animation `s - 2` (`-1` for the first two), fighter tables `1000 + i`.
    pub(crate) fn synthetic_dol() -> Vec<u8> {
        let base = 0x803c_0000u32;
        let size = 0x2_0000u32;
        let off = 0x100u32;
        let mut dol = vec![0u8; (off + size) as usize];
        // data section 0 (header slot 7)
        dol[7 * 4..7 * 4 + 4].copy_from_slice(&off.to_be_bytes());
        dol[0x48 + 7 * 4..0x48 + 7 * 4 + 4].copy_from_slice(&base.to_be_bytes());
        dol[0x90 + 7 * 4..0x90 + 7 * 4 + 4].copy_from_slice(&size.to_be_bytes());
        let mut put = |va: u32, v: i32| {
            let at = (off + va - base) as usize;
            dol[at..at + 4].copy_from_slice(&v.to_be_bytes());
        };
        for s in 0..COMMON_TABLE.1 {
            put(
                COMMON_TABLE.0 + s * ENTRY_SIZE,
                if s < 2 { -1 } else { s as i32 - 2 },
            );
        }
        for &(_, va, n) in &FIGHTER_TABLES {
            for i in 0..n {
                put(va + i * ENTRY_SIZE, 1000 + i as i32);
            }
        }
        dol
    }

    #[test]
    fn reads_the_tables_by_address() {
        let t = MotionTables::from_dol(&synthetic_dol()).unwrap();
        assert_eq!(t.common.len(), 341);
        assert_eq!(t.animation_index("Fx", 0), None);
        assert_eq!(t.animation_index("Fx", 1), None);
        assert_eq!(t.animation_index("Fx", 14), Some(12));
        assert_eq!(t.animation_index("Fx", 341), Some(1000));
        assert_eq!(t.animation_index("Fx", 341 + 34), Some(1034));
        assert_eq!(t.animation_index("Fx", 341 + 35), None);
        assert_eq!(t.animation_index("Xx", 341), None);
        assert_eq!(t.own_states("Kb"), 203);
        assert_eq!(t.own_states("Xx"), 0);
    }

    #[test]
    fn other_executables_are_errors() {
        let mut dol = synthetic_dol();
        // the first state names an animation: not 1.02's table
        let at = 0x100 + (COMMON_TABLE.0 - 0x803c_0000) as usize;
        dol[at..at + 4].copy_from_slice(&0i32.to_be_bytes());
        assert!(MotionTables::from_dol(&dol).is_err());
        assert!(MotionTables::from_dol(&[]).is_err());
        assert!(MotionTables::from_dol(&[0u8; 0x100]).is_err());
    }

    #[test]
    fn damaged_executables_never_panic() {
        let good = synthetic_dol();
        let mut seed = 0x1234_5678u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for cut in [
            0,
            1,
            0x40,
            0xff,
            0x100,
            0x101,
            0x1000,
            good.len() / 2,
            good.len() - 1,
        ] {
            let _ = MotionTables::from_dol(&good[..cut]);
        }
        for _ in 0..500 {
            let mut d = good.clone();
            for _ in 0..8 {
                // mostly the header, where offsets, addresses and sizes are
                let at = if next() % 2 == 0 {
                    (next() % 0xd8) as usize
                } else {
                    (next() as usize) % d.len()
                };
                d[at] = next() as u8;
            }
            let _ = MotionTables::from_dol(&d);
        }
    }

    /// The real tables from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn real_tables_when_available() {
        let Some(mut files) = GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let t = MotionTables::load(&mut files).unwrap();
        let none = t.common.iter().filter(|&&i| i < 0).count();
        eprintln!("common: {none} of 341 states play no animation");
        assert!(t.animation_index("Fx", 14).is_some()); // Wait
        assert_eq!(t.own_states("Fx"), 35);
    }
}
