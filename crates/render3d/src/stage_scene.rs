//! A stage at a frame: its parts posed by their joint animations, their materials by their
//! material animations, and the scene's lights and fog.
//!
//! The file says how its parts move (AnimJoint / MatAnim sets, HSDLib's layouts); which sets
//! play when is the stage's own code (see [`crate::stage_play`]), and what a replay records about
//! the stage (Fountain of Dreams' platform heights) is applied on top (see [`StageEvents`]).
//!
//! Fountain of Dreams' water mirrors the scene: the game draws it once more from under the
//! water, with a simpler model of the stage (part 2, in no other picture), and lays that picture
//! over the water ([`MIRROR_LAYER`], [`Material::mirror`]).
//!
//! [`Material::mirror`]: crate::model::Material::mirror
//!
//! Joint animation tracks: rotation, translation and scale replace the joint's values; `PATH`
//! puts the joint a share of the way along another joint's spline (the spline evaluated with the
//! standard linear, Bezier, uniform B-spline and cardinal formulas, by arc length per segment);
//! `NODE` and `BRANCH` hide the joint's meshes (and, for `BRANCH`, its subtree's). How a PATH
//! point is placed (through the spline joint's matrix) follows melee-3d-viewer's
//! `skeleton.ts` (MIT).

use crate::anim::{Srt, rest_pose, track};
use crate::big_screen::Shows;
use crate::hsd::aobj::jtrack;
use crate::hsd::archive::Result;
use crate::hsd::light::{AnimatedLight, Fog, LightKind, lflag};
use crate::hsd::scene::{JointTree, Spline};
use crate::material::{Lighting, TexTable, animate_with, hidden_joints, tex_table, visibility};
use crate::model::rmode;
use crate::model::{PreparedModel, Textures, WorldMesh};
use crate::pose::{pose, srt_matrix};
use crate::stadium::{Field, Fields, NORMAL, SCREEN_JOINTS, screen_joint};
use crate::stage::{Part, STARS, StageFile};
use crate::stage_play::{FLIERS, Flier, Playing, Reach, Run, flier, last_background, playing};
use glam::{Mat4, Vec3};
use std::collections::HashMap;
use std::ops::Range;

mod particles;
pub use particles::Grown;

/// The replay's frame index the stage's clock starts at (the first frame of a match).
pub const FIRST_FRAME: i32 = -123;

/// What a replay records about the stage at a frame (newer replays only; all empty otherwise).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StageEvents {
    /// Fountain of Dreams: each side platform's height, `(platform, height)` (0 right, 1 left
    /// as Slippi numbers them).
    pub platforms: Vec<(u8, f32)>,
    /// Dream Land: each time Whispy begins to blow, which way (1 left, 2 right) and the
    /// frame his wind was recorded from, in order.
    pub whispy: Vec<(u8, i32)>,
    /// Battlefield's changes of background (see [`crate::stage_play::Changes`]).
    pub backgrounds: Vec<(i32, u8)>,
    /// Dream Land's fliers (see [`crate::stage_play::fliers_for`]).
    pub fliers: Vec<Flier>,
    /// Pokémon Stadium: the fields shown (see [`crate::stadium`]); `None` is the normal one.
    pub stadium: Option<Fields>,
    /// Pokémon Stadium: what the big screen shows.
    pub screen: Shows,
    /// Pokémon Stadium: when a field goes down or comes up (see [`crate::stadium::moves`]).
    pub stadium_moves: Vec<Range<i32>>,
}

/// The normal field in `GrPs.dat`: part 5 (the floor and the platforms). The rim round it and the
/// stands (part 2) stay.
fn normal_field(part_index: usize) -> Option<u16> {
    (part_index == 5).then_some(NORMAL)
}

/// The layer of what only shows mirrored in Fountain of Dreams' water.
pub const MIRROR_LAYER: u8 = 3;

/// The way to the light that casts shadows (`lbShadow_8000F38C`): the one the stage's table marks,
/// else the last that isn't ambient.
fn shadow_light(lights: &[AnimatedLight], t: f32) -> Option<Vec3> {
    let marked = lights.iter().find(|l| l.light.flags & lflag::SHADOW != 0);
    let any = || lights.iter().rev().find(|l| l.light.kind != LightKind::Ambient);
    let l = marked.or_else(any)?.at(t);
    let to = Vec3::from(l.position) - l.interest.map_or(Vec3::ZERO, Vec3::from);
    to.try_normalize()
}

/// How the stage's code has a part drawn (the flags its setup functions set).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PartLook {
    /// 2 is drawn first, then 1, then 0 (the only one mixed with fighters and items).
    layer: u8,
    no_fog: bool,
    /// Render mode bits added to the materials of a joint and everything under it.
    adds: Option<(usize, u32)>,
    /// See `Material::shadow_above`.
    shadow_above: Option<f32>,
}

/// [`PartLook`] of a stage file's part, by its `map_head` index.
fn part_look(file: &str, part: usize) -> PartLook {
    use crate::model::rmode::{NO_ZUPDATE, Z_ALWAYS};
    let layer = |layer| PartLook {
        layer,
        ..PartLook::default()
    };
    let above = |layer, margin| PartLook {
        layer,
        shadow_above: Some(margin),
        ..PartLook::default()
    };
    match (file, part) {
        ("GrIz.dat", 2) => layer(MIRROR_LAYER),
        ("GrIz.dat", STARS) => layer(2),
        ("GrNBa.dat", 1..=5) => layer(2),
        ("GrNLa.dat", 1 | 3) => layer(1),
        ("GrNLa.dat", 4..=9) => layer(2),
        ("GrSt.dat", 1) => PartLook {
            layer: 2,
            adds: Some((1, NO_ZUPDATE)),
            ..PartLook::default()
        },
        // the sky: behind everything whatever its depth
        ("GrOp.dat", 3) => PartLook {
            layer: 2,
            no_fog: true,
            adds: Some((0, NO_ZUPDATE | Z_ALWAYS)),
            ..PartLook::default()
        },
        ("GrOp.dat", 4) => above(0, 0.0),
        ("GrIz.dat", 3) => above(1, 0.0),
        ("GrSt.dat", 3) => above(0, 1.0),
        ("GrPs.dat", 3..=6) | ("GrPs1.dat" | "GrPs2.dat" | "GrPs3.dat" | "GrPs4.dat", _) => above(0, 1.0),
        ("GrOp.dat", 2) => layer(2),
        ("GrOp.dat", 5 | 7) | ("GrIz.dat", 1) | ("GrPs.dat", 1 | 2) => layer(1),
        _ => PartLook::default(),
    }
}

/// `joint` is `top` or under it.
fn under(tree: &JointTree, joint: usize, top: usize) -> bool {
    let mut at = Some(joint);
    // (parents come before their children, so this ends)
    while let Some(j) = at {
        if j == top {
            return true;
        }
        at = tree.joints.get(j).and_then(|x| x.parent).filter(|&p| p < j);
    }
    false
}

#[derive(Clone)]
struct PartScene {
    /// Index into the source's [`StageFile::parts`].
    part: usize,
    /// 0 for the stage file, `k + 1` for [`StageScene::extras`]`[k]`.
    src: usize,
    layer: u8,
    form: Option<u16>,
    model: PreparedModel,
    /// Per mesh of `model`: its DObj's place in its joint's MatAnim list.
    mesh_mat: Vec<Option<(usize, usize)>>,
    /// Texture tables per `(set, joint, k)` MatAnim, one per TexAnim.
    tables: HashMap<(usize, usize, usize), Vec<TexTable>>,
    by_offset: HashMap<u32, usize>,
    /// Joints a recorded platform height moves: `(joint, platform)`.
    platforms: Vec<(usize, u8)>,
    /// The water jet under this platform (Fountain of Dreams' part 4, once per platform).
    jet: Option<u8>,
    /// Which copy of what flies past it is (Dream Land's part 2).
    flier: Option<usize>,
    /// Pokémon Stadium's big screen: one of its layers shows at a time.
    screen: bool,
}

impl PartScene {
    /// The joints' values, which are hidden, and where they are, in a part put in the world at
    /// `place` and stretched across and up by `stretch`; `covers`: [`runs_by_joint`].
    /// Pokémon Stadium's field it is, where it is now (`None`: no field, or not up).
    fn field(&self, events: &StageEvents) -> Option<Field> {
        self.form.and_then(|k| events.stadium.unwrap_or_default().get(k))
    }

    /// The frame it was made on: its animations run from there.
    fn born(&self, events: &StageEvents) -> i32 {
        self.field(events).map_or(FIRST_FRAME, |f| f.born)
    }

    /// What it does (it is part `index` of `file`) at replay frame `frame`.
    fn playing(&self, file: &StageFile, index: usize, frame: i32, events: &StageEvents) -> Playing {
        let t = (frame - self.born(events)).max(0);
        if let Some(n) = self.flier {
            return flier(file, n, frame, &events.fliers);
        }
        let mut play = playing(file, index, frame, t, &events.whispy, &events.backgrounds);
        play.shown &= self.form.is_none() || self.field(events).is_some();
        play
    }

    fn joints(
        &self,
        p: &Part,
        play: &Playing,
        covers: &[Option<usize>],
        events: &StageEvents,
        place: Mat4,
        stretch: Option<[f32; 2]>,
    ) -> (Vec<Srt>, Vec<bool>, Vec<Mat4>) {
        let (mut srt, paths, mut hidden) = joint_values(p, play, covers, &self.by_offset);
        if let Some((at, only)) = play.alone {
            if let Some(root) = srt.first_mut() {
                root.trans = at.to_array();
            }
            for (j, h) in hidden.iter_mut().enumerate() {
                *h = !under(&p.tree, j, only);
            }
        }
        for &(j, platform) in &self.platforms {
            let height = events.platforms.iter().find(|e| e.0 == platform).map(|e| e.1);
            if let (Some(s), Some(h)) = (srt.get_mut(j), height) {
                s.trans[1] = h;
            }
        }
        if let Some(root) = srt.first_mut() {
            if let Some([x, y]) = stretch {
                (root.scale[0], root.scale[1]) = (x, y);
            }
            root.rot[0] += play.tilt[0];
            root.rot[1] += play.tilt[1];
        }
        if let Some((joint, by)) = play.spin
            && let Some(s) = srt.get_mut(joint)
        {
            s.rot[2] += by;
        }
        let world = pose_with_paths(&p.tree, &srt, place, &paths);
        (srt, hidden, world)
    }
}

/// Fountain of Dreams' side platforms: joints right under the part's root at x = ±47, y = -1.5
/// (the platforms sunk into the floor; found by looking at the file, see the decision log). The
/// replay's heights are these joints' y (surface 1.5 above it: the 2D view's measured
/// `0.75 × height + 1.125` at the stage's 0.75 scale). Slippi numbers the right one 0.
fn platform_joints(tree: &JointTree) -> Vec<(usize, u8)> {
    tree.joints
        .iter()
        .filter(|j| {
            j.parent == Some(0) && j.trans[1] == -1.5 && j.trans[2] == 0.0 && j.trans[0].abs() == 47.0
        })
        .map(|j| (j.index, if j.trans[0] > 0.0 { 0 } else { 1 }))
        .collect()
}

/// A stage ready to pose at any frame.
pub struct StageScene {
    pub file: StageFile,
    /// More files drawn with it (Pokémon Stadium's transformation fields), with their type.
    pub extras: Vec<(u16, StageFile)>,
    pub textures: Textures,
    parts: Vec<PartScene>,
}

/// What a frame of the scene is lit with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneLighting {
    pub stage: Lighting,
    /// Fighters, items and effects.
    pub actors: Lighting,
    /// On everything but effects.
    pub fog: Option<Fog>,
    /// The colour behind everything.
    pub background: [f32; 3],
    /// The way to the light that casts the fighters' shadows, and how bright they are.
    pub shadow: Option<(Vec3, f32)>,
}

/// A stage's meshes at a frame, always the same meshes in the same order.
#[derive(Clone, Debug, Default)]
pub struct StagePose {
    pub meshes: Vec<WorldMesh>,
    /// Hidden by a joint visibility track.
    pub visible: Vec<bool>,
    /// The layer each mesh is drawn in: 2 first, then 1, then 0 together with the fighters.
    pub layer: Vec<u8>,
    /// The part (its place among its file's drawn parts) each mesh belongs to.
    pub part: Vec<usize>,
}

impl StageScene {
    /// Decode every part's meshes and textures (the animations' images too).
    pub fn new(file: StageFile) -> Result<StageScene> {
        Self::with_extras(file, Vec::new())
    }

    /// Pokémon Stadium (`GrPs.dat`) with its transformation fields (see [`crate::stadium`]):
    /// each field shows only while [`StageEvents::stadium`] says it's up.
    pub fn stadium(file: StageFile, forms: Vec<(u16, StageFile)>) -> Result<StageScene> {
        let mut scene = Self::with_extras(file, forms)?;
        for ps in &mut scene.parts {
            if ps.src == 0
                && let Some(p) = scene.file.parts.get(ps.part)
            {
                ps.form = normal_field(p.index);
                ps.screen = p.index == 1;
            }
        }
        Ok(scene)
    }

    fn with_extras(file: StageFile, extras: Vec<(u16, StageFile)>) -> Result<StageScene> {
        let mut textures = Textures::default();
        let mut parts = Vec::new();
        let sources = std::iter::once((None, &file)).chain(extras.iter().map(|(k, f)| (Some(*k), f)));
        for (src, (kind, file)) in sources.enumerate() {
            let mirror = file.archive.public("GrdIzumi_cd_wt_GrdIzumiDummy1_1_image_desc");
            for (pi, p) in file.parts.iter().enumerate() {
                let mut model = PreparedModel::with_hidden(&file.archive, &p.tree, &mut textures, &|_| true)?;
                let look = part_look(&file.name, p.index);
                for m in &mut model.meshes {
                    m.material.no_fog = look.no_fog;
                    m.material.shadow_above = look.shadow_above;
                    // (its texture there only marks the place)
                    let tobjs = p.tree.dobjs.get(m.dobj).and_then(|d| d.mobj.as_ref());
                    let slot = mirror.and_then(|at| tobjs?.tobjs.iter().position(|t| t.image.offset == at));
                    if let Some(t) = slot.and_then(|s| m.material.textures.get_mut(s)) {
                        m.material.mirror = Some(t.map_or(0.0, |t| t.blending));
                        *t = None;
                    }
                    if let Some((top, bits)) = look.adds
                        && under(&p.tree, m.joint, top)
                    {
                        m.material.render_mode |= bits;
                    }
                }
                let mesh_mat: Vec<Option<(usize, usize)>> = model
                    .meshes
                    .iter()
                    .map(|m| {
                        let j = p.tree.joints.get(m.joint)?;
                        let k = j.dobjs.iter().position(|&d| d == m.dobj)?;
                        Some((m.joint, k))
                    })
                    .collect();
                let mut tables = HashMap::new();
                for (si, set) in p.mat_anims.iter().enumerate() {
                    for (j, list) in set.iter().enumerate() {
                        for (k, ma) in list.iter().enumerate() {
                            let t: Vec<TexTable> = ma
                                .tex
                                .iter()
                                .map(|t| tex_table(&file.archive, t, &mut textures))
                                .collect();
                            if !t.is_empty() {
                                tables.insert((si, j, k), t);
                            }
                        }
                    }
                }
                let fountain = file.name == "GrIz.dat";
                let part = PartScene {
                    part: pi,
                    src,
                    layer: look.layer,
                    form: kind,
                    model,
                    mesh_mat,
                    tables,
                    by_offset: p.tree.index_by_offset(),
                    platforms: match p.index {
                        // the mirrored ones: its second and third joints
                        2 if fountain => vec![(2, 0), (3, 1)],
                        _ => platform_joints(&p.tree),
                    },
                    jet: None,
                    flier: None,
                    screen: false,
                };
                if fountain && p.index == 4 {
                    for platform in 0..2 {
                        parts.push(PartScene {
                            jet: Some(platform),
                            ..part.clone()
                        });
                    }
                } else if file.name == "GrOp.dat" && p.index == 2 {
                    parts.extend((0..FLIERS).map(|n| PartScene {
                        flier: Some(n),
                        ..part.clone()
                    }));
                } else {
                    parts.push(part);
                }
            }
        }
        Ok(StageScene {
            file,
            extras,
            textures,
            parts,
        })
    }

    /// The lights and fog at replay frame `frame`.
    pub fn lighting(&self, frame: i32) -> SceneLighting {
        let t = (frame - FIRST_FRAME).max(0) as f32;
        let at = |list: &[AnimatedLight]| {
            let lights: Vec<_> = list.iter().map(|l| l.at(t)).collect();
            Lighting::of(&lights)
        };
        let l = &self.file.lights;
        let mut fog = l.fog;
        let mut background = fog.map_or([0.0; 3], |f| [f.color[0], f.color[1], f.color[2]]);
        if self.file.name == "GrNLa.dat" {
            let (color, foggy) = last_background(&self.file, t as i32);
            if let Some(c) = color {
                background = c;
                fog = fog.map(|f| Fog {
                    color: [c[0], c[1], c[2], f.color[3]],
                    ..f
                });
            }
            fog = fog.filter(|_| foggy);
        }
        SceneLighting {
            stage: at(&l.stage),
            actors: at(&l.actors),
            fog,
            background,
            shadow: shadow_light(&l.actors, t).map(|d| (d, l.shade)),
        }
    }

    /// Every mesh as at the first frame, the hidden ones too: what to make GL objects of.
    pub fn start(&self) -> StagePose {
        self.pose_with(FIRST_FRAME, &StageEvents::default(), true)
    }

    /// The meshes at replay frame `frame` (see [`FIRST_FRAME`]), with what the replay recorded.
    /// Those of parts that don't show are left empty.
    pub fn pose(&self, frame: i32, events: &StageEvents) -> StagePose {
        self.pose_with(frame, events, false)
    }

    /// Where Fountain of Dreams' water jet under platform `n` stands and how it is stretched
    /// (`grIzumi_801CC358`), and whether it shows.
    fn jet(&self, n: u8, tree: &JointTree, events: &StageEvents) -> (Mat4, [f32; 2], bool) {
        let hidden = (Mat4::IDENTITY, [1.0; 2], false);
        let Some(&(_, height)) = events.platforms.iter().find(|e| e.0 == n) else {
            return hidden;
        };
        let foot = || {
            // it stands at a joint of the main part, under the platform
            let main = self.file.parts.iter().find(|p| p.index == 3)?;
            let world = pose(&main.tree, &rest_pose(&main.tree), self.file.placement());
            // (the right one is platform 0)
            Some(world.get([6, 4][usize::from(n.min(1))])?.w_axis.truncate())
        };
        let Some(foot) = foot() else { return hidden };
        // (its own height, at rest)
        let own = pose(tree, &rest_pose(tree), Mat4::IDENTITY)
            .get(2)
            .map_or(45.0, |m| m.w_axis.y);
        let k = (height / own.max(1e-3)).max(0.01);
        let place = Mat4::from_translation(foot) * Mat4::from_scale(Vec3::splat(self.file.scale));
        (place, [0.5 * k + 0.5, k], height >= 0.0)
    }

    /// The file a part is from.
    fn file_of(&self, ps: &PartScene) -> Option<&StageFile> {
        match ps.src.checked_sub(1) {
            None => Some(&self.file),
            Some(k) => self.extras.get(k).map(|(_, f)| f),
        }
    }

    fn pose_with(&self, frame: i32, events: &StageEvents, all: bool) -> StagePose {
        let mut out = StagePose::default();
        for ps in &self.parts {
            let Some(file) = self.file_of(ps) else { continue };
            let Some(p) = file.parts.get(ps.part) else {
                continue;
            };
            let up = ps.field(events);
            let mut play = ps.playing(file, p.index, frame, events);
            let mut place = file.placement();
            let mut stretch = None;
            if let Some(n) = ps.jet {
                let (at, k, shown) = self.jet(n, &p.tree, events);
                (place, stretch) = (at, Some(k));
                play.shown &= shown;
            }
            if !play.shown && !all {
                for m in &ps.model.meshes {
                    out.visible.push(false);
                    out.layer.push(ps.layer);
                    out.part.push(ps.part);
                    out.meshes.push(WorldMesh::empty(m));
                }
                continue;
            }
            let covers = runs_by_joint(&p.tree, &play.runs);
            let (srt, mut hidden, world) = ps.joints(p, &play, &covers, events, place, stretch);
            if ps.layer == MIRROR_LAYER {
                // what is mirrored doesn't show from under the water
                for &(j, platform) in &ps.platforms {
                    let height = events.platforms.iter().find(|e| e.0 == platform).map(|e| e.1);
                    if height.is_none_or(|h| h < 0.0) {
                        for (k, h) in hidden.iter_mut().enumerate() {
                            *h |= under(&p.tree, k, j);
                        }
                    }
                }
            }
            for (i, mut m) in ps.model.pose_with(&p.tree, &srt, &world).into_iter().enumerate() {
                if let Some(Some((j, k))) = ps.mesh_mat.get(i)
                    && let Some(run) = covers.get(*j).copied().flatten().and_then(|r| play.runs.get(r))
                    && let Some(set) = p.mat_anims.get(run.set)
                    && let Some(ma) = set.get(*j).and_then(|l| l.get(*k))
                {
                    let earlier = play.before.iter().filter(|r| r.reach.joint(&p.tree, *j));
                    let earlier = earlier.filter_map(|r| {
                        let ma = p.mat_anims.get(r.set)?.get(*j)?.get(*k)?;
                        Some((r, ma))
                    });
                    for (run, ma) in earlier.chain([(run, ma)]) {
                        let tables = ps.tables.get(&(run.set, *j, *k));
                        let tables = tables.map_or(&[][..], Vec::as_slice);
                        let looped = p.loops.get(run.set).copied().unwrap_or(false);
                        m.material = animate_with(&m.material, ma, tables, &|a| run.clock(a, looped));
                    }
                }
                m.material.tint = play.tint;
                if let Some(f) = up
                    && (f.scale != 1.0 || f.lift != 0.0)
                {
                    squash(&mut m, f.scale, f.lift);
                }
                let screen_layer = ps.screen && SCREEN_JOINTS.contains(&m.joint);
                let picture = match events.screen {
                    Shows::Picture(kind) => screen_joint(kind),
                    _ => None,
                };
                if screen_layer && m.joint == RUN_TIME_LAYER && picture.is_none() {
                    screen(&mut m);
                }
                let shown = play.shown
                    && (!screen_layer
                        || picture == Some(m.joint)
                        || (picture.is_none() && m.joint == RUN_TIME_LAYER));
                out.visible
                    .push(shown && !hidden.get(m.joint).copied().unwrap_or(false));
                out.layer.push(ps.layer);
                out.part.push(ps.part);
                out.meshes.push(m);
            }
        }
        out
    }
}

/// The big screen's layer the game draws at run time (see [`crate::stadium`]).
const RUN_TIME_LAYER: usize = 2;

/// Make a mesh the big screen's run-time layer: black, but for the picture that is put on it
/// while drawing.
fn screen(m: &mut WorldMesh) {
    let mat = &mut m.material;
    mat.screen = true;
    mat.render_mode &= !(rmode::VERTEX | rmode::DIFFUSE | rmode::SPECULAR);
    mat.render_mode |= rmode::CONSTANT;
    mat.textures = Default::default();
    mat.diffuse = [0.0, 0.0, 0.0, 1.0];
    mat.ambient = [0.0, 0.0, 0.0, 1.0];
    mat.specular = [0.0, 0.0, 0.0, 1.0];
}

/// Multiply a mesh's heights by `scale` (> 0) and add `lift`; its normals follow.
fn squash(m: &mut WorldMesh, scale: f32, lift: f32) {
    m.pos
        .iter_mut()
        .skip(1)
        .step_by(3)
        .for_each(|y| *y = scale * *y + lift);
    for n in m.nrm.as_chunks_mut::<3>().0 {
        *n = Vec3::new(n[0], n[1] / scale.max(1e-3), n[2])
            .normalize_or(Vec3::Y)
            .to_array();
    }
}

/// Which of `runs` (its index) moves each joint: the last one that reaches it.
fn runs_by_joint(tree: &JointTree, runs: &[Run]) -> Vec<Option<usize>> {
    (0..tree.joints.len())
        .map(|j| runs.iter().rposition(|r| r.reach.joint(tree, j)))
        .collect()
}

impl Reach {
    /// Whether it takes in joint `j` of `tree`.
    fn joint(self, tree: &JointTree, j: usize) -> bool {
        match self {
            Reach::All => true,
            Reach::Only(k) => k == j,
            Reach::Under(k) => under(tree, j, k),
        }
    }
}

/// A joint on a PATH track: its point on the spline of joint `spline`.
struct OnPath {
    joint: usize,
    spline: usize,
    point: Vec3,
}

/// The joints' values (each AObj on its run's clock), the joints on paths, and which joints'
/// meshes are hidden. `covers`: each joint's run ([`runs_by_joint`]).
fn joint_values(
    part: &Part,
    play: &Playing,
    covers: &[Option<usize>],
    by_offset: &HashMap<u32, usize>,
) -> (Vec<Srt>, Vec<OnPath>, Vec<bool>) {
    let tree = &part.tree;
    let mut srt = rest_pose(tree);
    let mut paths = Vec::new();
    let n = tree.joints.len();
    let (mut node, mut branch) = (vec![None; n], vec![None; n]);
    for j in 0..n {
        let run = covers.get(j).copied().flatten().and_then(|r| play.runs.get(r));
        let Some(run) = run else { continue };
        let earlier = play.before.iter().filter(|r| r.reach.joint(tree, j));
        for run in earlier.chain([run]) {
            let a = part.anims.get(run.set).and_then(|s| s.get(j)?.as_ref());
            let (Some(a), Some(s)) = (a, srt.get_mut(j)) else {
                continue;
            };
            let at = run.clock(a, part.loops.get(run.set).copied().unwrap_or(false));
            for (kind, v) in a.values(at) {
                match kind {
                    track::ROT_X..=track::ROT_Z => s.rot[usize::from(kind - track::ROT_X)] = v,
                    track::TRA_X..=track::TRA_Z => s.trans[usize::from(kind - track::TRA_X)] = v,
                    track::SCA_X..=track::SCA_Z => {
                        s.scale[usize::from(kind - track::SCA_X)] = if v.abs() < 1e-3 { 1e-3 } else { v };
                    }
                    jtrack::PATH => {
                        let sj = a.object.and_then(|o| by_offset.get(&o).copied());
                        if let Some(sj) = sj
                            && let Some(sp) = tree.joints.get(sj).and_then(|x| x.spline.as_ref())
                            && let Some(p) = spline_point(sp, v)
                        {
                            s.trans = p.to_array();
                            paths.push(OnPath {
                                joint: j,
                                spline: sj,
                                point: p,
                            });
                        }
                    }
                    _ => {}
                }
            }
            let (n, b) = visibility(a, at);
            (node[j], branch[j]) = (n.or(node[j]), b.or(branch[j]));
        }
    }
    (srt, paths, hidden_joints(tree, &node, &branch))
}

/// [`pose`], with each joint on a path moved to its point carried through its spline joint's
/// matrix (its turn and scale its own), and its subtree moved with it.
fn pose_with_paths(tree: &JointTree, srt: &[Srt], root: Mat4, paths: &[OnPath]) -> Vec<Mat4> {
    let first = pose(tree, srt, root);
    if paths.is_empty() {
        return first;
    }
    let mut world: Vec<Mat4> = Vec::with_capacity(first.len());
    for (i, j) in tree.joints.iter().enumerate() {
        let parent = j.parent.filter(|&p| p < i).and_then(|p| world.get(p).copied());
        let mut m = match (j.instance, parent) {
            (Some(_), _) => first.get(i).copied().unwrap_or(root),
            (None, p) => p.unwrap_or(root) * srt.get(i).map_or(Mat4::IDENTITY, srt_matrix),
        };
        if let Some(op) = paths.iter().find(|o| o.joint == i) {
            let sw = if op.spline < i {
                world.get(op.spline)
            } else {
                first.get(op.spline)
            };
            if let Some(sw) = sw {
                m.w_axis = sw.transform_point3(op.point).extend(1.0);
            }
        }
        world.push(m);
    }
    world
}

/// The point a share `f` (0..1) of the way along a spline (`splArcLengthPoint`): the file has the
/// share of the whole length each segment starts at, and for curved ones the square of the
/// speed along it as a polynomial.
pub fn spline_point(s: &Spline, f: f32) -> Option<Vec3> {
    let cv: Vec<Vec3> =
        s.cv.as_chunks::<3>()
            .0
            .iter()
            .map(|c| Vec3::from_array(*c))
            .collect();
    let n = cv.len();
    if n == 0 || !f.is_finite() {
        return None;
    }
    let segments = match s.kind {
        0 => n.min(usize::try_from(s.n).unwrap_or(0)).saturating_sub(1),
        1 => n.saturating_sub(1) / 3,
        2 | 3 => n.saturating_sub(3),
        _ => return None,
    };
    if segments == 0 {
        return Some(cv[0]);
    }
    let f = f.clamp(0.0, 1.0);
    let start = |k: usize| s.seg.get(k).copied().filter(|v| v.is_finite());
    let seg = (0..segments - 1)
        .find(|&k| start(k + 1).is_none_or(|e| e >= f))
        .unwrap_or(segments - 1);
    let from = start(seg).unwrap_or(0.0);
    let u = match (start(seg + 1), s.poly.get(seg * 5..seg * 5 + 5)) {
        _ if f >= 1.0 => 1.0,
        (_, Some(c)) if s.kind != 0 => share_at_length(c, s.total * (f - from)),
        (Some(to), _) if to > from => ((f - from) / (to - from)).clamp(0.0, 1.0),
        _ => 0.0,
    };
    let p = |k: usize| cv[k.min(n - 1)];
    Some(match s.kind {
        0 => p(seg).lerp(p(seg + 1), u),
        1 => {
            let (a, b, c, d) = (p(seg * 3), p(seg * 3 + 1), p(seg * 3 + 2), p(seg * 3 + 3));
            let v = 1.0 - u;
            a * (v * v * v) + b * (3.0 * v * v * u) + c * (3.0 * v * u * u) + d * (u * u * u)
        }
        2 => {
            let (a, b, c, d) = (p(seg), p(seg + 1), p(seg + 2), p(seg + 3));
            let v = 1.0 - u;
            (a * (v * v * v)
                + b * (3.0 * u * u * u - 6.0 * u * u + 4.0)
                + c * (-3.0 * u * u * u + 3.0 * u * u + 3.0 * u + 1.0)
                + d * (u * u * u))
                / 6.0
        }
        _ => {
            // cardinal: through the inner points, tangents the neighbours' difference times
            // the tension
            let (a, b, c, d) = (p(seg), p(seg + 1), p(seg + 2), p(seg + 3));
            let (m1, m2) = ((c - a) * s.tension, (d - b) * s.tension);
            let (u2, u3) = (u * u, u * u * u);
            b * (2.0 * u3 - 3.0 * u2 + 1.0)
                + m1 * (u3 - 2.0 * u2 + u)
                + c * (-2.0 * u3 + 3.0 * u2)
                + m2 * (u3 - u2)
        }
    })
}

/// How far through a curved segment (0..1) a point `length` along it is; `c`: the square of the
/// speed at t, from t⁴ down.
fn share_at_length(c: &[f32], length: f32) -> f32 {
    let speed = |t: f32| c.iter().fold(0.0, |v, k| v * t + k).max(0.0).sqrt();
    // (Simpson's rule, eight steps, as the game's)
    let to = |t: f32| {
        let h = t / 8.0;
        let inner: f32 = (1u8..8)
            .map(|i| speed(h * f32::from(i)) * if i % 2 == 1 { 4.0 } else { 2.0 })
            .sum();
        h * (speed(0.0) + inner + speed(t)) / 3.0
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..17 {
        let mid = (lo + hi) / 2.0;
        if to(mid) < length { lo = mid } else { hi = mid }
    }
    (lo + hi) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::scene::JObj;
    use crate::hsd::scene::jflag;

    /// A chain root → 1 → 2, plus 3 under the root; `hidden` joints carry the HIDDEN flag.
    fn tree(hidden: &[usize]) -> JointTree {
        let parents = [None, Some(0), Some(1), Some(0)];
        JointTree {
            joints: parents
                .iter()
                .enumerate()
                .map(|(index, &parent)| JObj {
                    offset: index as u32 * 0x40,
                    index,
                    parent,
                    flags: if hidden.contains(&index) { jflag::HIDDEN } else { 0 },
                    rot: [0.0; 3],
                    scale: [1.0; 3],
                    trans: [0.0; 3],
                    inv_bind: None,
                    children: Vec::new(),
                    dobjs: Vec::new(),
                    spline: None,
                    instance: None,
                })
                .collect(),
            dobjs: Vec::new(),
        }
    }

    #[test]
    fn visibility_tracks_show_and_hide_joints() {
        let none = [None; 4];
        // the flag alone
        assert_eq!(
            hidden_joints(&tree(&[2]), &none, &none),
            [false, false, true, false]
        );
        // a BRANCH track showing joint 1 shows its hidden child; a NODE track only its joint
        let mut branch = none;
        branch[1] = Some(true);
        assert_eq!(
            hidden_joints(&tree(&[1, 2]), &none, &branch),
            [false, false, false, false]
        );
        let mut node = none;
        node[1] = Some(true);
        assert_eq!(
            hidden_joints(&tree(&[1, 2]), &node, &none),
            [false, false, true, false]
        );
        // hiding the root's branch hides all; a child's own track wins
        let mut branch = none;
        branch[0] = Some(false);
        let mut node = none;
        node[3] = Some(true);
        assert_eq!(
            hidden_joints(&tree(&[]), &node, &branch),
            [true, true, true, false]
        );
    }

    /// `seg`: the share of `total` each segment starts at, and 1.
    fn spline(kind: u8, pts: &[[f32; 3]], total: f32, seg: Vec<f32>) -> Spline {
        Spline {
            kind,
            n: seg.len() as i16,
            tension: 0.5,
            cv: pts.iter().flatten().copied().collect(),
            total,
            seg,
            poly: Vec::new(),
        }
    }

    #[test]
    fn splines_pass_their_ends() {
        let s = spline(
            0,
            &[[0.0; 3], [10.0, 0.0, 0.0], [10.0, 30.0, 0.0]],
            40.0,
            vec![0.0, 0.25, 1.0],
        );
        assert_eq!(spline_point(&s, 0.0), Some(Vec3::ZERO));
        // a quarter of 40 is 10: the end of the first segment
        assert_eq!(spline_point(&s, 0.25), Some(Vec3::new(10.0, 0.0, 0.0)));
        assert_eq!(spline_point(&s, 0.5), Some(Vec3::new(10.0, 10.0, 0.0)));
        assert_eq!(spline_point(&s, 1.0), Some(Vec3::new(10.0, 30.0, 0.0)));
        // a Bezier on a straight line that starts slowly: halfway is still half the length
        let mut b = spline(
            1,
            &[[0.0; 3], [0.0; 3], [2.0, 0.0, 0.0], [4.0, 0.0, 0.0]],
            4.0,
            vec![0.0, 1.0],
        );
        // x = 6t² - 2t³, its speed squared (12t - 6t²)²
        b.poly = vec![36.0, -144.0, 144.0, 0.0, 0.0];
        assert_eq!(spline_point(&b, 1.0), Some(Vec3::new(4.0, 0.0, 0.0)));
        let half = spline_point(&b, 0.5).unwrap();
        assert!((half.x - 2.0).abs() < 1e-2, "{half}");
        let c = spline(
            3,
            &[[-1.0, 0.0, 0.0], [0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            1.0,
            vec![0.0, 1.0],
        );
        assert_eq!(spline_point(&c, 0.0), Some(Vec3::ZERO));
        assert_eq!(spline_point(&c, 1.0), Some(Vec3::new(1.0, 0.0, 0.0)));
        // nothing to follow
        assert_eq!(spline_point(&spline(2, &[], 0.0, vec![]), 0.5), None);
        assert!(spline_point(&spline(9, &[[0.0; 3]; 4], 1.0, vec![]), 0.5).is_none());
    }

    /// Every legal stage poses at a few frames without panicking; skipped without `SVR_MELEE_ISO`.
    #[test]
    fn real_stages_pose_when_available() {
        let Some(mut files) = crate::iso::GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        for id in [2, 3, 8, 28, 31, 32] {
            let name = crate::stage::stage_file(id).unwrap();
            let scene = StageScene::new(StageFile::load(&mut files, name).unwrap()).unwrap();
            let a = scene.pose(FIRST_FRAME, &StageEvents::default());
            let b = scene.pose(3000, &StageEvents::default());
            assert!(!a.meshes.is_empty(), "{name}");
            assert_eq!(a.meshes.len(), b.meshes.len(), "{name}");
            assert_eq!(a.visible.len(), a.meshes.len());
            assert_eq!(a.layer.len(), a.meshes.len());
            let lit = scene.lighting(3000);
            assert!(
                !lit.stage.lights.is_empty() && !lit.actors.lights.is_empty(),
                "{name}"
            );
        }
    }
}
