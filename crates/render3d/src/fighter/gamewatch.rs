//! Mr. Game & Watch's extras, from melee-3d-viewer's `fighter.ts` (MIT, see `THIRD_PARTY_NOTICES`):
//! his model holds a second, slightly larger copy of every part (his outline shells, the lookup
//! tables of his article slot 10), and his colour is not a costume file but one RGBA a costume
//! in his special attributes, set on every material.
//!
//! The game draws the shells under his body in the outline's colour, and for depth after it
//! ([`crate::model::Layer`]); and it squashes him nearly flat.

use super::{FighterData, MAX_TABLES, Visibility};
use crate::hsd::archive::{HsdError, Result};

/// The article (`SBM_FighterData` +0x48, HSDLib's `Articles`) whose lookup tables are his
/// outline shells.
const OUTLINE_ARTICLE: u32 = 10;

impl FighterData {
    /// The DObjs of Mr. Game & Watch's outline shells per mesh group and option: the lookup
    /// tables (one per mesh group, as many as the visibility tables have) that his article slot
    /// 10 points at. Empty when the file has none.
    pub fn outline_meshes(&self) -> Result<Vec<Vec<Vec<u8>>>> {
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
        self.groups(lookups, Some(groups))
    }

    /// Mr. Game & Watch's colour in costume `costume`: four bytes (RGBA) a costume at +0x4 of his
    /// special attributes (`SBM_FighterData` +0x4). `None` when the file is too short for it.
    pub fn flat_colour(&self, costume: u8) -> Option<[f32; 4]> {
        self.own_colour(4 + u32::from(costume) * 4)
    }

    /// His outline's colour (+0x14 there), its alpha how much of it is mixed in.
    pub fn outline_colour(&self) -> Option<[f32; 4]> {
        self.own_colour(0x14)
    }

    fn own_colour(&self, offset: u32) -> Option<[f32; 4]> {
        let a = &self.archive;
        let attrs = a.ptr(self.root + 0x04).ok()??;
        let b = a.bytes(attrs.checked_add(offset)?, 4).ok()?;
        Some([0, 1, 2, 3].map(|k| f32::from(b[k]) / 255.0))
    }

    /// How thick he is (the first of his special attributes), in place of his model's scale
    /// along its depth.
    pub fn thickness(&self) -> Option<f32> {
        let a = &self.archive;
        let w = a.f32(a.ptr(self.root + 0x04).ok()??).ok()?;
        (w.is_finite() && w > 0.0 && w < 1.0).then_some(w)
    }
}

impl Visibility {
    /// Show the shells `outline` (per group and option) with what they go around.
    pub(super) fn add_outline(&mut self, outline: &[Vec<Vec<u8>>]) {
        for (group, shells) in self.high.iter_mut().zip(outline) {
            for (option, shells) in group.iter_mut().zip(shells) {
                option.extend(shells);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FighterData, Visibility};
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
        b.put_bytes(attrs, &0.125f32.to_be_bytes());
        b.put_bytes(attrs + 4, &[0, 0, 0, 255, 255, 0, 0, 255]);
        b.put_bytes(attrs + 0x14, &[255, 255, 255, 128]);
        b
    }

    #[test]
    fn reads_the_outline_shells_and_costume_colours() {
        let d = FighterData::parse(&data_file().build()).unwrap();
        assert_eq!(d.outline_meshes().unwrap(), vec![vec![vec![1, 4]], vec![vec![7]]]);
        assert_eq!(d.flat_colour(0), Some([0.0, 0.0, 0.0, 1.0]));
        assert_eq!(d.flat_colour(1), Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(d.outline_colour(), Some([1.0, 1.0, 1.0, 128.0 / 255.0]));
        assert_eq!(d.thickness(), Some(0.125));
        // the shells go with their group's option
        let mut v = Visibility {
            high: vec![vec![vec![0], vec![2]], vec![vec![3]]],
            ..Visibility::default()
        };
        v.add_outline(&d.outline_meshes().unwrap());
        assert_eq!(v.high, vec![vec![vec![0, 1, 4], vec![2]], vec![vec![3, 7]]]);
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
                let _ = (d.outline_colour(), d.thickness());
                for c in [0, 3, 255] {
                    d.flat_colour(c);
                }
            }
        });
    }
}
