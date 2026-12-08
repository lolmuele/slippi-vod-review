//! A stage file (`GrXx.dat`): its models are numbered parts in the `map_head` root, each a joint
//! tree (and its animations, which come later). `grGroundParam` starts with the stage's scale.
//!
//! Only the file layout is read here (map_head's part array, 0x34 bytes an entry, the first word
//! the part's root joint). Which parts a match shows and what the stage's code does with them is
//! game logic and is not ported: every part is loaded, and the caller picks.

use crate::LoadError;
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::{JointTree, load_joint};
use crate::iso::GameFiles;
use crate::model::{Textures, WorldMesh, world_meshes};
use crate::pose::bind_pose;
use glam::{Mat4, Vec3};

/// The stage file of a (legal) stage id, as replays number stages.
pub fn stage_file(stage: u16) -> Option<&'static str> {
    Some(match stage {
        2 => "GrIz.dat",
        3 => "GrPs.dat",
        8 => "GrSt.dat",
        28 => "GrOp.dat",
        31 => "GrNBa.dat",
        32 => "GrNLa.dat",
        _ => return None,
    })
}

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
    /// Read and parse a stage file (`"GrIz.dat"`) from the game files. A file that is missing (a
    /// modified disc image may have removed it) or isn't a stage file is an error naming it.
    pub fn load(files: &mut GameFiles, name: &str) -> std::result::Result<StageFile, LoadError> {
        let bytes = files.read(name).map_err(|e| LoadError::read(name, e))?;
        StageFile::parse(&bytes).map_err(|source| LoadError::Damaged {
            file: name.to_owned(),
            source,
        })
    }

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

    /// The matrix that places every part: the stage's scale.
    pub fn placement(&self) -> Mat4 {
        Mat4::from_scale(Vec3::splat(self.scale))
    }

    /// Every part's meshes in the bind pose, in world space, with the index of the part each is
    /// from, and the textures they use.
    pub fn bind_meshes(&self) -> Result<(Vec<(usize, WorldMesh)>, Textures)> {
        let mut out = Vec::new();
        let mut textures = Textures::default();
        for p in &self.parts {
            let world = bind_pose(&p.tree, self.placement());
            for m in world_meshes(&self.archive, &p.tree, &world, &mut textures, &|_| true)? {
                out.push((p.index, m));
            }
        }
        Ok((out, textures))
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

    #[test]
    fn load_names_missing_and_wrong_files() {
        let dir = std::env::temp_dir().join(format!("svr-render3d-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("GrNLa.dat"), b"not a stage").unwrap();
        let mut files = GameFiles::dir(&dir);
        let e = StageFile::load(&mut files, "GrIz.dat").unwrap_err();
        assert!(matches!(&e, LoadError::Missing(n) if n == "GrIz.dat"), "{e}");
        assert!(e.to_string().contains("GrIz.dat is missing"));
        let e = StageFile::load(&mut files, "GrNLa.dat").unwrap_err();
        assert!(
            matches!(&e, LoadError::Damaged { file, .. } if file == "GrNLa.dat"),
            "{e}"
        );
        std::fs::remove_dir_all(&dir).unwrap();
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
            let stage = StageFile::load(&mut files, name).unwrap();
            let (mut pobjs, mut tris, mut textures) = (0, 0, 0);
            for p in &stage.parts {
                for d in &p.tree.dobjs {
                    for t in d.mobj.iter().flat_map(|m| &m.tobjs) {
                        let img = crate::gx::texture::decode_image(&stage.archive, &t.image, t.tlut.as_ref());
                        assert!(img.is_ok(), "{name}: {:?}: {img:?}", t.image);
                        textures += 1;
                    }
                    for po in &d.pobjs {
                        let m = decode_pobj(&stage.archive, po).unwrap();
                        assert_eq!(m.pos.len(), m.vertex_count() * 3);
                        assert!(m.indices.iter().all(|&i| (i as usize) < m.vertex_count()));
                        pobjs += 1;
                        tris += m.indices.len() / 3;
                    }
                }
            }
            let (posed, tex) = stage.bind_meshes().unwrap();
            assert!(!posed.is_empty() && !tex.images.is_empty());
            assert!(posed.iter().all(|(_, m)| m.uv.len() == m.pos.len() / 3 * 2));
            assert!(
                posed
                    .iter()
                    .all(|(_, m)| m.pos.iter().chain(&m.nrm).all(|v| v.is_finite()))
            );
            eprintln!(
                "{name}: scale {}, {} parts, {pobjs} meshes, {tris} triangles, {textures} textures",
                stage.scale,
                stage.parts.len()
            );
            assert!(stage.scale > 0.0 && stage.parts.len() >= 3 && tris > 100);
        }
    }
}
