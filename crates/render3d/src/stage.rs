//! A stage file (`GrXx.dat`): its models are numbered parts in the `map_head` root, each a joint
//! tree (and its animations, which come later). `grGroundParam` starts with the stage's scale.
//!
//! Only the file layout is read here, as HSDLib describes it (`SBM_Map_Head`, `SBM_Map_GOBJ`,
//! `SBM_GeneralPoints`; MIT): map_head's part array (0x34 bytes an entry: root joint, joint
//! animation sets, material animation sets, lights, fog) and its general points (the camera limits
//! and blast zones among them). Which parts a match shows and what the stage's code does with them
//! is game logic and is not ported: every part is loaded, and the caller picks (see
//! `stage_scene`).

use crate::LoadError;
use crate::hsd::aobj::{AObj, MatAnim, load_anim_joint, load_mat_anim_joint, pointer_array};
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::light::{Fog, Light, load_fog, load_lights};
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
    /// Its joint animation sets (+0x04): each one AObj per joint, preorder. A set that doesn't
    /// read is left out (they are decoration; a damaged one shouldn't cost the stage).
    pub anims: Vec<Vec<Option<AObj>>>,
    /// Its material animation sets (+0x08): each per joint one MatAnim per DObj.
    pub mat_anims: Vec<Vec<Vec<MatAnim>>>,
    /// Its lights (+0x18).
    pub lights: Vec<Light>,
    /// Its fog (+0x1c).
    pub fog: Option<Fog>,
}

/// What a general point marks (HSDLib's `PointType`).
pub mod point {
    pub const CAMERA_CENTER: i16 = 148;
    pub const CAMERA_TOP_LEFT: i16 = 149;
    pub const CAMERA_BOTTOM_RIGHT: i16 = 150;
    pub const BLAST_TOP_LEFT: i16 = 151;
    pub const BLAST_BOTTOM_RIGHT: i16 = 152;
}

/// One of map_head's general points: a joint's place and what it marks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// See [`point`] (0..3 spawns, 4..7 respawns, 127.. item spawns, ...).
    pub kind: i16,
    /// World position (the stage's scale applied).
    pub pos: [f32; 3],
}

/// A rectangle in the stage's plane (z = 0), world units, y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect2 {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

impl Rect2 {
    /// `p` moved into the rectangle.
    pub fn clamp(&self, p: [f32; 2]) -> [f32; 2] {
        [
            p[0].clamp(self.left, self.right),
            p[1].clamp(self.bottom, self.top),
        ]
    }

    /// The rectangle as a box `depth` deep around z = 0.
    pub fn bounds(&self, depth: f32) -> crate::camera::Bounds {
        crate::camera::Bounds {
            min: Vec3::new(self.left, self.bottom, -depth * 0.5),
            max: Vec3::new(self.right, self.top, depth * 0.5),
        }
    }
}

/// A stage file with its parts' joint trees.
#[derive(Clone, Debug)]
pub struct StageFile {
    pub archive: Archive,
    /// `grGroundParam` +0 (1 when the file has none).
    pub scale: f32,
    /// The parts that have a root joint, in file order.
    pub parts: Vec<Part>,
    /// The general points (spawns, camera limits, blast zones, ...).
    pub points: Vec<Point>,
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
                    archive.bytes(entry, PART_SIZE as usize)?;
                    parts.push(Part {
                        index: i as usize,
                        tree: load_joint(&archive, root)?,
                        anims: sets(&archive, entry + 0x04, load_anim_joint),
                        mat_anims: sets(&archive, entry + 0x08, load_mat_anim_joint),
                        lights: archive
                            .ptr(entry + 0x18)
                            .and_then(|l| load_lights(&archive, l))
                            .unwrap_or_default(),
                        fog: match archive.ptr(entry + 0x1c) {
                            Ok(Some(f)) => load_fog(&archive, f).ok().flatten(),
                            _ => None,
                        },
                    });
                }
            }
        }
        let points = general_points(&archive, head, scale).unwrap_or_default();
        Ok(StageFile {
            archive,
            scale,
            parts,
            points,
        })
    }

    /// The first point of a kind.
    pub fn point(&self, kind: i16) -> Option<[f32; 3]> {
        self.points.iter().find(|p| p.kind == kind).map(|p| p.pos)
    }

    fn rect(&self, top_left: i16, bottom_right: i16) -> Option<Rect2> {
        let (tl, br) = (self.point(top_left)?, self.point(bottom_right)?);
        let r = Rect2 {
            left: tl[0].min(br[0]),
            right: tl[0].max(br[0]),
            top: tl[1].max(br[1]),
            bottom: tl[1].min(br[1]),
        };
        (r.right > r.left && r.top > r.bottom).then_some(r)
    }

    /// The camera limits (the box the game's camera keeps its view inside), if the file has them.
    pub fn camera_limits(&self) -> Option<Rect2> {
        self.rect(point::CAMERA_TOP_LEFT, point::CAMERA_BOTTOM_RIGHT)
    }

    /// The game camera's settings ([`crate::gamecam::StageCamera`]): the camera points (148
    /// centre, 149/150 limits; without all three the game's fallback limits and a zero centre,
    /// as the game does) and `grGroundParam`'s camera fields; `None` without a readable
    /// `grGroundParam`.
    pub fn game_camera(&self) -> Option<crate::gamecam::StageCamera> {
        use crate::gamecam::StageCamera;
        let a = &self.archive;
        let g = a.public("grGroundParam")?;
        let int = |o: u32| a.i32(g + o).ok().map(|v| v as f32);
        let (limits, center) = match (self.camera_limits(), self.point(point::CAMERA_CENTER)) {
            (Some(l), Some(c)) => (l, glam::Vec2::new(c[0], c[1])),
            _ => (StageCamera::FALLBACK_LIMITS, glam::Vec2::ZERO),
        };
        let blast_top = self
            .blast_zones()
            .map_or(StageCamera::FALLBACK_BLAST_TOP, |b| b.top);
        Some(
            StageCamera {
                limits,
                center,
                blast_top,
                fov: f32::from(a.i16(g + 0x08).ok()?),
                min_distance: int(0x0c)?,
                max_distance: int(0x10)?,
                pan: int(0x14)?,
                turn_y: a.f32(g + 0x18).ok()?,
                turn_x: a.f32(g + 0x1c).ok()?,
                track_ratio: a.f32(g + 0x20).ok()?,
                fixed_zoom: a.f32(g + 0x24).ok()?,
                track_smooth: a.f32(g + 0x28).ok()?,
            }
            .sane(),
        )
    }

    /// The stage's quake model (`quake_model_set`: a joint and its animations, HSDLib's
    /// `SBM_ModelGroup` layout; animations 1, 2 and 3 are the small, medium and large shake):
    /// each shake's root-joint x and y on every frame it plays. `None` without one.
    pub fn quake_model(&self) -> Option<crate::gamecam::QuakeModel> {
        use crate::animjoint::JointAnimation;
        let a = &self.archive;
        let at = a.public("quake_model_set")?;
        let tree = load_joint(a, a.ptr(at).ok()??).ok()?;
        let anims = pointer_array(a, a.ptr(at + 4).ok()?).ok()?;
        let shake = |i: usize| -> Vec<glam::Vec2> {
            let Some(anim) = anims.get(i).and_then(|&o| JointAnimation::parse(a, o).ok()) else {
                return Vec::new();
            };
            // frames 0 to the end frame, each played once (the game frees it after its end)
            let end = anim.tree.frame_count.clamp(0.0, 600.0) as usize;
            (0..=end)
                .map(|f| {
                    let root = anim.tree.pose(&tree, f as f32).first().map(|j| j.trans);
                    root.map_or(glam::Vec2::ZERO, |t| glam::Vec2::new(t[0], t[1]))
                })
                .collect()
        };
        let mut looping = shake(0);
        // it loops: its end frame is its first again
        looping.pop();
        Some(crate::gamecam::QuakeModel {
            small: shake(1),
            medium: shake(2),
            large: shake(3),
            looping,
        })
    }

    /// The blast zones, if the file has them.
    pub fn blast_zones(&self) -> Option<Rect2> {
        self.rect(point::BLAST_TOP_LEFT, point::BLAST_BOTTOM_RIGHT)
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

/// A part's animation sets: a null-ended pointer array at `at`, each read by `load`; sets that
/// don't read are left out.
fn sets<T>(a: &Archive, at: u32, load: fn(&Archive, u32) -> Result<T>) -> Vec<T> {
    match a.ptr(at).and_then(|p| pointer_array(a, p)) {
        Ok(list) => list.into_iter().filter_map(|o| load(a, o).ok()).collect(),
        Err(_) => Vec::new(),
    }
}

/// Bytes per general-points entry and per point in it.
const POINTS_SIZE: u32 = 0x0c;
const POINT_SIZE: u32 = 0x04;

/// map_head's general points (+0x00 array, +0x04 count): each entry a joint tree and a list of
/// `(joint index, kind)`; a point is that joint's place in the tree's bind pose, times the stage's
/// scale.
fn general_points(a: &Archive, head: u32, scale: f32) -> Result<Vec<Point>> {
    let mut out = Vec::new();
    let Some(arr) = a.ptr(head)? else { return Ok(out) };
    let count = a.u32(head + 4)?.min(MAX_PARTS);
    for i in 0..count {
        let e = arr.saturating_add(i * POINTS_SIZE);
        a.bytes(e, POINTS_SIZE as usize)?;
        let (Some(root), Some(list)) = (a.ptr(e)?, a.ptr(e + 4)?) else {
            continue;
        };
        let tree = load_joint(a, root)?;
        let world = bind_pose(&tree, Mat4::from_scale(Vec3::splat(scale)));
        let n = a.u32(e + 8)?.min(1024);
        for k in 0..n {
            let p = list.saturating_add(k * POINT_SIZE);
            let joint = a.i16(p)?;
            let kind = a.i16(p + 2)?;
            let Some(m) = usize::try_from(joint).ok().and_then(|j| world.get(j)) else {
                continue;
            };
            let pos = m.transform_point3(Vec3::ZERO);
            if pos.is_finite() {
                out.push(Point {
                    kind,
                    pos: pos.to_array(),
                });
            }
        }
    }
    Ok(out)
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
