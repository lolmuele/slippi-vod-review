//! A stage file (`GrXx.dat`): its models are numbered parts in the `map_head` root, each a joint
//! tree (and its animations, which come later). `grGroundParam` starts with the stage's scale.
//!
//! Only the file layout is read here (map_head's part array, 0x34 bytes an entry, the first word
//! the part's root joint). Which parts a match shows and what the stage's code does with them is
//! game logic and is not ported: every part is loaded, and the caller picks.

use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::{JointTree, load_joint};

/// Bytes per `map_head` part entry.
const PART_SIZE: u32 = 0x34;
/// More parts than this is a damaged file (real stages have at most a few dozen).
const MAX_PARTS: u32 = 256;

/// One `map_head` part.
#[derive(Clone, Debug)]
pub struct Part {
    /// Its index in map_head's part array.
    pub index: usize,
    pub tree: JointTree,
}

/// A stage file with its parts' joint trees.
#[derive(Clone, Debug)]
pub struct StageFile {
    pub archive: Archive,
    /// `grGroundParam` +0 (1 when the file has none).
    pub scale: f32,
    /// The parts that have a root joint, in file order.
    pub parts: Vec<Part>,
}

impl StageFile {
    pub fn parse(file: &[u8]) -> Result<StageFile> {
        let archive = Archive::parse(file)?;
        let scale = match archive.public("grGroundParam") {
            Some(gp) => archive.f32(gp)?,
            None => 1.0,
        };
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        let head = archive
            .public("map_head")
            .ok_or_else(|| HsdError::NotAnArchive("not a stage file (no map_head)".into()))?;
        // (the part array's pointer and count; checked first, so `head + n` can't overflow)
        archive.bytes(head, 0x10)?;
        let mut parts = Vec::new();
        if let Some(arr) = archive.ptr(head + 0x08)? {
            let count = archive.u32(head + 0x0c)?;
            if count > MAX_PARTS {
                return Err(HsdError::Malformed(format!("{count} stage parts")));
            }
            for i in 0..count {
                let entry = arr.saturating_add(i * PART_SIZE);
                if let Some(root) = archive.ptr(entry)? {
                    parts.push(Part {
                        index: i as usize,
                        tree: load_joint(&archive, root)?,
                    });
                }
            }
        }
        Ok(StageFile {
            archive,
            scale,
            parts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gx::dlist::decode_pobj;
    use crate::hsd::archive::tests::Builder;
    use crate::iso::GameFiles;

    #[test]
    fn reads_parts_and_scale() {
        let mut b = Builder::default();
        let head = b.alloc(0x30);
        let arr = b.alloc(PART_SIZE as usize * 3);
        let joint = b.alloc(0x40);
        b.put_ptr(head + 0x08, arr);
        b.put_u32(head + 0x0c, 3);
        b.put_ptr(arr, joint); // part 0
        b.put_ptr(arr + 2 * PART_SIZE, joint); // part 2; part 1 has no joint
        let gp = b.alloc(4);
        b.put_f32(gp, 0.75);
        b.public("map_head", head);
        b.public("grGroundParam", gp);
        let s = StageFile::parse(&b.build()).unwrap();
        assert_eq!(s.scale, 0.75);
        assert_eq!(s.parts.iter().map(|p| p.index).collect::<Vec<_>>(), vec![0, 2]);

        b.put_u32(head + 0x0c, 100_000);
        assert!(StageFile::parse(&b.build()).is_err());
        let mut b = Builder::default();
        let x = b.alloc(4);
        b.public("map_head", x + 0x1000);
        assert!(StageFile::parse(&b.build()).is_err());
        b.publics.clear();
        assert!(StageFile::parse(&b.build()).is_err());
    }

    /// Real stage files from the disc named by `SVR_MELEE_ISO`; skipped (passes) without it.
    /// Logs counts only.
    #[test]
    fn real_stages_when_available() {
        let Some(mut files) = GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        for name in [
            "GrIz.dat",
            "GrPs.dat",
            "GrSt.dat",
            "GrOp.dat",
            "GrNBa.dat",
            "GrNLa.dat",
        ] {
            let stage = StageFile::parse(&files.read(name).unwrap()).unwrap();
            let (mut pobjs, mut tris) = (0, 0);
            for p in &stage.parts {
                for d in &p.tree.dobjs {
                    for po in &d.pobjs {
                        let m = decode_pobj(&stage.archive, po).unwrap();
                        assert_eq!(m.pos.len(), m.vertex_count() * 3);
                        assert!(m.indices.iter().all(|&i| (i as usize) < m.vertex_count()));
                        pobjs += 1;
                        tris += m.indices.len() / 3;
                    }
                }
            }
            eprintln!(
                "{name}: scale {}, {} parts, {pobjs} meshes, {tris} triangles",
                stage.scale,
                stage.parts.len()
            );
            assert!(stage.scale > 0.0 && stage.parts.len() >= 3 && tris > 100);
        }
    }
}
