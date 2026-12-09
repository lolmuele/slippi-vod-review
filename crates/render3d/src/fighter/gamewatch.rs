//! Mr. Game & Watch's extras, from melee-3d-viewer's `fighter.ts` (MIT, see `THIRD_PARTY_NOTICES`):
//! his model holds a second, slightly larger copy of every part (his outline shells, the lookup
//! tables of his article slot 10), and his colour is not a costume file but one RGBA a costume
//! in his special attributes, set on every material.
//!
//! We hide the outline shells (melee-3d-viewer draws them in his outline colour behind his body;
//! we don't, so without hiding they cover him) and apply the colour.

use super::{FighterData, MAX_TABLES};
use crate::hsd::archive::{HsdError, Result};

/// The article (`SBM_FighterData` +0x48, HSDLib's `Articles`) whose lookup tables are his
/// outline shells.
const OUTLINE_ARTICLE: u32 = 10;

impl FighterData {
    /// Every DObj of Mr. Game & Watch's outline shells: the lookup tables (one per mesh group,
    /// as many as the visibility tables have) that his article slot 10 points at. Empty when the
    /// file has none.
    pub fn outline_meshes(&self) -> Result<Vec<usize>> {
        let a = &self.archive;
        let Some(tables) = a.ptr(self.root + 0x08)? else {
            return Ok(Vec::new());
        };
        let Ok(groups) = usize::try_from(a.i32(tables)?) else {
            return Ok(Vec::new());
        };
        if groups > MAX_TABLES {
            return Err(HsdError::Malformed(format!("{groups} mesh visibility groups")));
        }
        let Some(list) = a.ptr(self.root + 0x48)? else {
            return Ok(Vec::new());
        };
        let Some(lookups) = a.ptr(list + OUTLINE_ARTICLE * 4)? else {
            return Ok(Vec::new());
        };
        let out = self.groups(lookups, Some(groups))?;
        Ok(out.iter().flatten().flatten().map(|&d| usize::from(d)).collect())
    }

    /// Mr. Game & Watch's colour in costume `costume`: four bytes (RGBA) a costume at +0x4 of his
    /// special attributes (`SBM_FighterData` +0x4). `None` when the file is too short for it.
    pub fn flat_colour(&self, costume: u8) -> Option<[f32; 4]> {
        let a = &self.archive;
        let attrs = a.ptr(self.root + 0x04).ok()??;
        let at = attrs.checked_add(4)?.checked_add(u32::from(costume) * 4)?;
        let b = a.bytes(at, 4).ok()?;
        Some([0, 1, 2, 3].map(|k| f32::from(b[k]) / 255.0))
    }
}

#[cfg(test)]
mod tests {
    use super::super::FighterData;
    use crate::hsd::archive::tests::{Builder, fuzz};

    fn data_file() -> Builder {
        let mut b = Builder::default();
        let root = b.alloc(0x60);
        b.public("ftDataGamewatch", root);
        let tables = b.alloc(0x18);
        b.put_ptr(root + 0x08, tables);
        b.put_u32(tables, 2);
        // articles: slot 10's lookups, two groups
        let list = b.alloc(4 * 11);
        b.put_ptr(root + 0x48, list);
        let lookups = b.alloc(16);
        b.put_ptr(list + 40, lookups);
        for (k, ids) in [&[1u8, 4][..], &[7]].iter().enumerate() {
            let entries = b.alloc(8);
            let bytes = b.alloc(ids.len());
            b.put_bytes(bytes, ids);
            b.put_u32(entries, ids.len() as u32);
            b.put_ptr(entries + 4, bytes);
            b.put_u32(lookups + 8 * k as u32, 1);
            b.put_ptr(lookups + 8 * k as u32 + 4, entries);
        }
        // special attributes: thinness, then a colour a costume
        let attrs = b.alloc(0x18);
        b.put_ptr(root + 0x04, attrs);
        b.put_bytes(attrs + 4, &[0, 0, 0, 255, 255, 0, 0, 255]);
        b
    }

    #[test]
    fn reads_the_outline_shells_and_costume_colours() {
        let d = FighterData::parse(&data_file().build()).unwrap();
        assert_eq!(d.outline_meshes().unwrap(), vec![1, 4, 7]);
        assert_eq!(d.flat_colour(0), Some([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(d.flat_colour(1), Some([1.0, 0.0, 0.0, 1.0]));
        // past the attributes' end
        assert_eq!(d.flat_colour(200), None);
    }

    #[test]
    fn damaged_files_never_panic() {
        fuzz(&data_file(), |a| {
            if let Some(root) = a.publics.first().map(|p| p.1)
                && a.bytes(root, 0x60).is_ok()
            {
                let d = FighterData {
                    archive: a.clone(),
                    root_name: String::new(),
                    root,
                };
                let _ = d.outline_meshes();
                for c in [0, 3, 255] {
                    d.flat_colour(c);
                }
            }
        });
    }
}
