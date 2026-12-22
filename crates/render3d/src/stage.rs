//! A stage file (`GrXx.dat`): its models are numbered parts in the `map_head` root, each a joint
//! tree (and its animations, which come later). `grGroundParam` starts with the stage's scale.
//!
//! Only the file layout is read here, as HSDLib describes it (`SBM_Map_Head`, `SBM_Map_GOBJ`,
//! `SBM_GeneralPoints`; MIT): map_head's part array (0x34 bytes an entry: root joint, joint
//! animation sets, material animation sets, lights, fog) and its general points (the camera limits
//! and blast zones among them). Which parts a match shows and what the stage's code does with them
//! is game logic and is not ported: every part is loaded, and the caller picks (see
//! `stage_scene`).
//!
//! The lights and fog are the exception: one part's lights light the whole stage and one part's
//! fog covers it (which ones is the game's code: [`lit_by`]); fighters, items and effects have a
//! light list of their own (`map_plit`). A table in `map_head` picks among the lights and says
//! what each lights, and the stage's scale moves them (`Ground_801C20E0`, `Ground_801C466C`).

use crate::LoadError;
use crate::hsd::aobj::{AObj, MatAnim, load_anim_joint, load_mat_anim_joint, pointer_array};
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::light::{AnimatedLight, Fog, LightKind, lflag, load_fog, load_lights};
use crate::hsd::scene::{JointTree, load_joint};
use crate::iso::GameFiles;
use crate::model::{Textures, WorldMesh, world_meshes};
use crate::pose::bind_pose;
use glam::{Mat4, Vec3};
use std::collections::HashSet;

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
    /// Per animation set: whether it loops (+0x28).
    pub loops: Vec<bool>,
}

/// The part number of Fountain of Dreams' stars, which are a model of their own in the file
/// (`GrdIzumiStar_TopN_joint`), not in `map_head`.
pub const STARS: usize = 1000;

/// The parts (`map_head` indices) whose lights and whose fog the game uses for the whole stage
/// (the flags in each stage's callback table), by stage file.
fn lit_by(file: &str) -> Option<(usize, usize)> {
    Some(match file {
        "GrIz.dat" => (3, 3),
        "GrPs.dat" => (2, 2),
        "GrSt.dat" => (3, 3),
        "GrOp.dat" => (5, 5),
        "GrNBa.dat" => (6, 6),
        "GrNLa.dat" => (3, 4),
        _ => return None,
    })
}

/// What lights a match's scene.
#[derive(Clone, Debug, Default)]
pub struct SceneLights {
    /// The stage's own lights (empty: the game's default ones).
    pub stage: Vec<AnimatedLight>,
    /// The lights of fighters, items and effects (likewise).
    pub actors: Vec<AnimatedLight>,
    /// The fog; its colour is the background's too (black without one).
    pub fog: Option<Fog>,
    /// How bright a shadow leaves what it falls on (0..1).
    pub shade: f32,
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
    /// The file's name (empty when it wasn't read from a disc).
    pub name: String,
    pub archive: Archive,
    /// `grGroundParam` +0 (1 when the file has none).
    pub scale: f32,
    /// The parts that have a root joint, in file order.
    pub parts: Vec<Part>,
    /// The general points (spawns, camera limits, blast zones, ...).
    pub points: Vec<Point>,
    pub lights: SceneLights,
}

impl StageFile {
    /// Read and parse a stage file (`"GrIz.dat"`) from the game files. A file that is missing (a
    /// modified disc image may have removed it) or isn't a stage file is an error naming it.
    pub fn load(files: &mut GameFiles, name: &str) -> std::result::Result<StageFile, LoadError> {
        let bytes = files.read(name).map_err(|e| LoadError::read(name, e))?;
        let mut stage = StageFile::parse(&bytes).map_err(|source| LoadError::Damaged {
            file: name.to_owned(),
            source,
        })?;
        // (lights that don't read leave the default ones)
        name.clone_into(&mut stage.name);
        let part = lit_by(name);
        stage.lights =
            scene_lights(&stage.archive, stage.scale, part, name == "GrIz.dat").unwrap_or_default();
        Ok(stage)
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
                    let anims = sets(&archive, entry + 0x04, load_anim_joint);
                    let mat_anims = sets(&archive, entry + 0x08, load_mat_anim_joint);
                    let loops = match archive.ptr(entry + 0x28)? {
                        Some(at) => (0..anims.len().max(mat_anims.len()) as u32)
                            .map(|k| archive.u8(at.saturating_add(k)).is_ok_and(|v| v != 0))
                            .collect(),
                        None => Vec::new(),
                    };
                    parts.push(Part {
                        index: i as usize,
                        tree: load_joint(&archive, root)?,
                        anims,
                        mat_anims,
                        loops,
                    });
                }
            }
        }
        // (decoration: without it when it doesn't read)
        if let Some(root) = archive.public("GrdIzumiStar_TopN_joint")
            && let Ok(tree) = load_joint(&archive, root)
        {
            parts.push(Part {
                index: STARS,
                tree,
                anims: Vec::new(),
                mat_anims: Vec::new(),
                loops: Vec::new(),
            });
        }
        let points = general_points(&archive, head, scale).unwrap_or_default();
        Ok(StageFile {
            name: String::new(),
            archive,
            scale,
            parts,
            points,
            lights: SceneLights::default(),
        }
        .taking_shadows())
    }

    /// The materials the file lists as taking shadows (`map_head` +0x28, +0x2C) with the render
    /// mode's bit for it (`grDatFiles_801C6228`).
    fn taking_shadows(mut self) -> Self {
        let a = &self.archive;
        let list = || -> Option<HashSet<u32>> {
            let head = a.public("map_head")?;
            a.bytes(head, 0x30).ok()?;
            let (at, n) = (a.ptr(head + 0x28).ok()??, a.u32(head + 0x2c).ok()?);
            Some(
                (0..n.min(4096))
                    .filter_map(|i| a.ptr(at.checked_add(i * 4)?).ok()?)
                    .collect(),
            )
        };
        let list = list().unwrap_or_default();
        for d in self.parts.iter_mut().flat_map(|p| &mut p.tree.dobjs) {
            if let Some(m) = d.mobj.as_mut().filter(|m| list.contains(&m.offset)) {
                m.render_mode |= crate::model::rmode::SHADOW;
            }
        }
        self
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

/// Entries of `map_head`'s light tables looked at (their counts can run past the tables).
const MAX_LIGHT_ENTRIES: u32 = 256;

/// The value of the entry for `key` in a table of `{pointer, bits}` at `table`: its first byte.
fn table_bits(a: &Archive, table: Option<u32>, count: u32, key: u32) -> Option<u8> {
    let table = table?;
    (0..count.min(MAX_LIGHT_ENTRIES)).find_map(|i| {
        let at = table.checked_add(i * 8)?;
        (a.ptr(at).ok()? == Some(key)).then(|| a.u8(at + 4).ok())?
    })
}

/// The scene's lights and fog, with the stage's `(light part, fog part)`.
fn scene_lights(
    a: &Archive,
    scale: f32,
    parts: Option<(usize, usize)>,
    all_loop: bool,
) -> Result<SceneLights> {
    let Some(head) = a.public("map_head") else {
        return Ok(SceneLights::default());
    };
    a.bytes(head, 0x28)?;
    let (arr, count) = (a.ptr(head + 0x08)?, a.u32(head + 0x0c)?);
    let entry = |i: usize| {
        let i = u32::try_from(i).ok().filter(|&i| i < count)?;
        arr?.checked_add(i * PART_SIZE)
    };
    let picks = (a.ptr(head + 0x18)?, a.u32(head + 0x1c)?);
    let loops = (a.ptr(head + 0x20)?, a.u32(head + 0x24)?);
    let list = |at: Option<u32>| -> Result<Vec<AnimatedLight>> {
        let mut lights = load_lights(a, at)?;
        // what the table says of a light, if anything: specular, diffuse, shadows
        let pick = |desc: u32| table_bits(a, picks.0, picks.1, desc).filter(|b| b & 0xe0 != 0);
        if lights.iter().any(|(desc, _)| pick(*desc).is_some()) {
            // then only the lights it names stay (and the ambient ones)
            lights.retain_mut(|(desc, l)| {
                let l = &mut l.light;
                if l.kind == LightKind::Ambient {
                    return true;
                }
                let Some(b) = pick(*desc) else { return false };
                l.flags &= !(lflag::DIFFUSE | lflag::SPECULAR | lflag::SHADOW);
                if b & 0x80 != 0 {
                    l.flags |= lflag::SPECULAR;
                }
                if b & 0x40 != 0 {
                    l.flags |= lflag::DIFFUSE;
                }
                if b & 0x20 != 0 {
                    l.flags |= lflag::SHADOW;
                }
                true
            });
        }
        Ok(lights
            .into_iter()
            .map(|(_, mut l)| {
                let named = |n: u32| table_bits(a, loops.0, loops.1, n).is_some_and(|b| b & 0x80 != 0);
                l.looping = l.anim.is_some_and(named);
                l.scale = scale;
                l
            })
            .collect())
    };
    let stage = parts.and_then(|p| entry(p.0));
    let fog = parts.and_then(|p| entry(p.1));
    Ok(SceneLights {
        stage: match stage {
            Some(e) => list(a.ptr(e + 0x18)?)?,
            None => Vec::new(),
        },
        actors: {
            let mut l = list(a.public("map_plit"))?;
            // Fountain of Dreams makes all of them loop itself (`grIzumi_OnLoad`)
            l.iter_mut().for_each(|l| l.looping |= all_loop);
            l
        },
        // (kept with 4 bits)
        shade: match a.public("grGroundParam") {
            Some(g) => f32::from(a.u16(g + 4)? & 0xf0) / 240.0,
            None => 8.0 / 15.0,
        },
        fog: match fog.map(|e| a.ptr(e + 0x1c)) {
            Some(Ok(Some(f))) => load_fog(a, f)?.map(|f| Fog {
                start: f.start * scale,
                end: f.end * scale,
                ..f
            }),
            _ => None,
        },
    })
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
