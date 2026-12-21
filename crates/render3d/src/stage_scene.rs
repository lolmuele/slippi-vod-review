//! A stage at a frame: its parts posed by their joint animations, their materials by their
//! material animations, and the scene's lights and fog.
//!
//! The file says how its parts move (AnimJoint / MatAnim sets, HSDLib's layouts); which sets a
//! match plays and what the stage's own code adds is game logic and not ported. The choices here
//! come from the file's data and from watching the result (see plan.md's decision log, 6.6
//! stages): every part plays its first animation set, looped from the start of the match; and
//! what a replay records about the stage (Fountain of Dreams' platform heights) is applied on
//! top (see [`StageEvents`]).
//!
//! Joint animation tracks: rotation, translation and scale replace the joint's values; `PATH`
//! puts the joint a share of the way along another joint's spline (the spline evaluated with the
//! standard linear, Bezier, uniform B-spline and cardinal formulas, by arc length per segment);
//! `NODE` and `BRANCH` hide the joint's meshes (and, for `BRANCH`, its subtree's). How a PATH
//! point is placed (through the spline joint's matrix) follows melee-3d-viewer's
//! `skeleton.ts` (MIT).

use crate::anim::{Srt, rest_pose, track};
use crate::hsd::aobj::{AObj, jtrack};
use crate::hsd::archive::Result;
use crate::hsd::light::{AnimatedLight, Fog};
use crate::hsd::scene::{JointTree, Spline};
use crate::material::{Lighting, TexTable, animate, hidden_joints, tex_table, visibility};
use crate::model::{PreparedModel, Textures, WorldMesh};
use crate::pose::{pose, srt_matrix};
use crate::stadium::{Fields, NORMAL, SCREEN_JOINTS, screen_joint};
use crate::stage::StageFile;
use glam::{Mat4, Vec3};
use std::collections::HashMap;

/// The replay's frame index the stage's clock starts at (the first frame of a match).
pub const FIRST_FRAME: i32 = -123;

/// What a replay records about the stage at a frame (newer replays only; all empty otherwise).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StageEvents {
    /// Fountain of Dreams: each side platform's height, `(platform, height)` (0 left, 1 right
    /// as Slippi numbers them).
    pub platforms: Vec<(u8, f32)>,
    /// Dream Land: Whispy's latest blowing direction (0 none, 1 left, 2 right) and the frame it
    /// was recorded at; `None` when the replay doesn't record Whispy (older replays: every part
    /// plays its first set).
    pub whispy: Option<(u8, i32)>,
    /// Pokémon Stadium: the fields shown (see [`crate::stadium`]); `None` is the normal one.
    pub stadium: Option<Fields>,
    /// Pokémon Stadium: the type whose picture the big screen shows (see
    /// [`crate::stadium::screen_at`]); `None` leaves the screen dark.
    pub screen: Option<u16>,
}

/// The length (frames) of the animation sets Whispy's parts play while blowing left and right.
/// Dream Land's file has, on its face and its flowers, sets of exactly these lengths (the face:
/// six sets of 35, 319, 33, 33, 35 and 321 frames; the flowers: two of 319 and 321). Which is which
/// we found by looking (the 319-frame set bends the flowers on the right); see plan.md's decision
/// log, 6.6 stages.
pub const WHISPY_BLOW_FRAMES: [f32; 2] = [321.0, 319.0];

/// A part's animation sets for Whispy blowing left and right, if it has them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct BlowSets {
    sets: [Option<usize>; 2],
    /// Its first set is a blowing one: it rests (no animation) while Whispy doesn't blow.
    rest_when_idle: bool,
}

/// How long an animation set runs: its longest AObj.
fn set_end(set: &[Option<AObj>]) -> f32 {
    set.iter()
        .flatten()
        .map(|a| a.end)
        .filter(|e| e.is_finite())
        .fold(0.0, f32::max)
}

fn blow_sets(anims: &[Vec<Option<AObj>>]) -> Option<BlowSets> {
    let find = |len: f32| anims.iter().position(|s| set_end(s) == len);
    let sets = WHISPY_BLOW_FRAMES.map(find);
    sets.iter().any(Option::is_some).then(|| BlowSets {
        sets,
        rest_when_idle: sets.contains(&Some(0)),
    })
}

/// Which of Pokémon Stadium's fields a part (or some of its joints) belongs to.
#[derive(Clone, Debug, PartialEq)]
enum Form {
    Always,
    /// The whole part is the field of this type.
    Whole(u16),
    /// These joints are the field of this type.
    Joints(u16, Vec<usize>),
}

impl Form {
    /// The field `joint` belongs to, if any.
    fn of(&self, joint: usize) -> Option<u16> {
        match self {
            Form::Always => None,
            Form::Whole(k) => Some(*k),
            Form::Joints(k, js) => js.contains(&joint).then_some(*k),
        }
    }
}

/// The normal field in `GrPs.dat` (found by looking at the parts, see the decision log): part 2's
/// joint 2 (the block under the floor; joint 1 is the stands, which stay) and all of part 5 (the
/// floor and the platforms).
fn stadium_normal_form(part_index: usize) -> Form {
    match part_index {
        2 => Form::Joints(NORMAL, vec![2]),
        5 => Form::Whole(NORMAL),
        _ => Form::Always,
    }
}

/// How the stage's code has a part drawn (the flags its setup functions set).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PartLook {
    /// 2 is drawn first, then 1, then 0 (the only one mixed with fighters and items).
    layer: u8,
    no_fog: bool,
    /// Render mode bits added to the materials of a joint and everything under it.
    adds: Option<(usize, u32)>,
}

/// [`PartLook`] of a stage file's part, by its `map_head` index.
fn part_look(file: &str, part: usize) -> PartLook {
    use crate::model::rmode::{NO_ZUPDATE, Z_ALWAYS};
    let layer = |layer| PartLook {
        layer,
        ..PartLook::default()
    };
    match (file, part) {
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
        },
        ("GrOp.dat", 2) => layer(2),
        ("GrOp.dat", 5 | 7) | ("GrIz.dat", 1 | 3) | ("GrPs.dat", 1 | 2) => layer(1),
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

struct PartScene {
    /// Index into the source's [`StageFile::parts`].
    part: usize,
    /// 0 for the stage file, `k + 1` for [`StageScene::extras`]`[k]`.
    src: usize,
    layer: u8,
    form: Form,
    model: PreparedModel,
    anim: Option<usize>,
    mat: Option<usize>,
    /// Per mesh of `model`: its DObj's place in its joint's MatAnim list.
    mesh_mat: Vec<Option<(usize, usize)>>,
    /// Texture tables per `(set, joint, k)` MatAnim, one per TexAnim.
    tables: HashMap<(usize, usize, usize), Vec<TexTable>>,
    blow: Option<BlowSets>,
    by_offset: HashMap<u32, usize>,
    /// Joints a recorded platform height moves: `(joint, platform)`.
    platforms: Vec<(usize, u8)>,
    /// Left out of every pose (see [`StageScene::without_parts`]).
    left_out: bool,
    /// Pokémon Stadium's big screen: one of its layers shows at a time.
    screen: bool,
}

/// Background parts the game shows only in later phases of a match, by stage file (`map_head`
/// part indices). Which phase plays when is the stage's own code (not ported; the switch
/// times differ between replays), so we show the phase every match starts in. Seen in the
/// playback Dolphin: Battlefield starts dark (only its faint swirl, part 5) and later shows a
/// green warp (part 2), the grid tunnel (part 3) and an orange sunset (part 4), part 1 being the
/// blue one of the same kind; Final Destination starts with the galaxy, without its dark swirl
/// tunnel (part 9).
pub fn later_phase_parts(file: &str) -> &'static [usize] {
    match file {
        "GrNBa.dat" => &[1, 2, 3, 4],
        "GrNLa.dat" => &[9],
        _ => &[],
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
}

impl SceneLighting {
    /// The colour behind everything.
    pub fn background(&self) -> [f32; 3] {
        self.fog
            .map_or([0.0; 3], |f| [f.color[0], f.color[1], f.color[2]])
    }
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
                ps.form = stadium_normal_form(p.index);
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
            for (pi, p) in file.parts.iter().enumerate() {
                let mut model = PreparedModel::with_hidden(&file.archive, &p.tree, &mut textures, &|_| true)?;
                let look = part_look(&file.name, p.index);
                for m in &mut model.meshes {
                    m.material.no_fog = look.no_fog;
                    if let Some((top, bits)) = look.adds
                        && under(&p.tree, m.joint, top)
                    {
                        m.material.render_mode |= bits;
                    }
                }
                let anim = (!p.anims.is_empty()).then_some(0);
                let mat = (!p.mat_anims.is_empty()).then_some(0);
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
                parts.push(PartScene {
                    part: pi,
                    src,
                    layer: look.layer,
                    form: kind.map_or(Form::Always, Form::Whole),
                    model,
                    anim,
                    mat,
                    mesh_mat,
                    tables,
                    by_offset: p.tree.index_by_offset(),
                    platforms: platform_joints(&p.tree),
                    blow: blow_sets(&p.anims),
                    left_out: false,
                    screen: false,
                });
            }
        }
        Ok(StageScene {
            file,
            extras,
            textures,
            parts,
        })
    }

    /// Leave the stage file's parts with these `map_head` indices out (see
    /// [`later_phase_parts`]).
    pub fn without_parts(mut self, parts: &[usize]) -> StageScene {
        for ps in &mut self.parts {
            if ps.src == 0
                && self
                    .file
                    .parts
                    .get(ps.part)
                    .is_some_and(|p| parts.contains(&p.index))
            {
                ps.left_out = true;
            }
        }
        self
    }

    /// The lights and fog at replay frame `frame`.
    pub fn lighting(&self, frame: i32) -> SceneLighting {
        let t = (frame - FIRST_FRAME).max(0) as f32;
        let at = |list: &[AnimatedLight]| {
            let lights: Vec<_> = list.iter().map(|l| l.at(t)).collect();
            Lighting::of(&lights)
        };
        let l = &self.file.lights;
        SceneLighting {
            stage: at(&l.stage),
            actors: at(&l.actors),
            fog: l.fog,
        }
    }

    /// The meshes at replay frame `frame` (see [`FIRST_FRAME`]), with what the replay recorded.
    pub fn pose(&self, frame: i32, events: &StageEvents) -> StagePose {
        let t = (frame - FIRST_FRAME).max(0) as f32;
        let mut out = StagePose::default();
        let fields = events.stadium.unwrap_or_default();
        for ps in &self.parts {
            if ps.left_out {
                continue;
            }
            let file = match ps.src.checked_sub(1) {
                None => &self.file,
                Some(k) => match self.extras.get(k) {
                    Some((_, f)) => f,
                    None => continue,
                },
            };
            let Some(p) = file.parts.get(ps.part) else {
                continue;
            };
            let (set, mat_set, t) = ps.clock(frame, t, events);
            let anims = set.and_then(|s| p.anims.get(s));
            let (mut srt, paths, hidden) = joint_values(&p.tree, anims.map(Vec::as_slice), &ps.by_offset, t);
            for &(j, platform) in &ps.platforms {
                if let (Some(s), Some(&(_, h))) =
                    (srt.get_mut(j), events.platforms.iter().find(|e| e.0 == platform))
                {
                    s.trans[1] = h;
                }
            }
            let world = pose_with_paths(&p.tree, &srt, file.placement(), &paths);
            let mats = mat_set.and_then(|s| Some((s, p.mat_anims.get(s)?)));
            for (i, mut m) in ps.model.pose_with(&p.tree, &srt, &world).into_iter().enumerate() {
                if let (Some((si, set)), Some(Some((j, k)))) = (mats, ps.mesh_mat.get(i))
                    && let Some(ma) = set.get(*j).and_then(|l| l.get(*k))
                {
                    let tables = ps.tables.get(&(si, *j, *k)).map_or(&[][..], Vec::as_slice);
                    m.material = animate(&m.material, ma, tables, t, true);
                }
                let field = ps.form.of(m.joint).map(|k| fields.get(k));
                if let Some(Some(f)) = field
                    && (f.scale != 1.0 || f.lift != 0.0)
                {
                    squash(&mut m, f.scale, f.lift);
                }
                let screen_layer = ps.screen && SCREEN_JOINTS.contains(&m.joint);
                let picture = events.screen.and_then(screen_joint);
                if screen_layer && m.joint == RUN_TIME_LAYER && picture.is_none() {
                    blacken(&mut m);
                }
                let shown = !matches!(field, Some(None))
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

/// Draw a mesh black: the big screen's run-time layer without what the game draws on it (its
/// text is drawn on black, and its copies of the picture around a fighter can't be timed).
fn blacken(m: &mut WorldMesh) {
    let mat = &mut m.material;
    mat.textures = Default::default();
    mat.diffuse = [0.0, 0.0, 0.0, 1.0];
    mat.ambient = [0.0, 0.0, 0.0, 1.0];
    mat.specular = [0.0, 0.0, 0.0, 1.0];
    for c in m.clr.as_chunks_mut::<4>().0 {
        *c = [0.0, 0.0, 0.0, 1.0];
    }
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

impl PartScene {
    /// The joint and material animation sets this part plays at replay frame `frame` (`t` frames
    /// into the match), and the clock to play them at.
    fn clock(&self, frame: i32, t: f32, events: &StageEvents) -> (Option<usize>, Option<usize>, f32) {
        let (Some(b), Some((dir, since))) = (self.blow, events.whispy) else {
            return (self.anim, self.mat, t);
        };
        // a blow plays its set once from the frame it was recorded at, then the part goes back
        let blowing = dir
            .checked_sub(1)
            .and_then(|d| b.sets.get(usize::from(d)).copied().flatten());
        let into = (frame - since) as f32;
        if let Some(s) = blowing
            && into >= 0.0
            && into < WHISPY_BLOW_FRAMES[usize::from(dir - 1)]
        {
            return (Some(s), self.mat.map(|_| s), into);
        }
        if b.rest_when_idle {
            (None, None, 0.0)
        } else {
            (self.anim, self.mat, t)
        }
    }
}

/// A joint on a PATH track: its point on the spline of joint `spline`.
struct OnPath {
    joint: usize,
    spline: usize,
    point: Vec3,
}

/// The joints' values at `t` (each AObj on its own clock, looped), the joints on paths, and
/// which joints' meshes are hidden.
fn joint_values(
    tree: &JointTree,
    anims: Option<&[Option<AObj>]>,
    by_offset: &HashMap<u32, usize>,
    t: f32,
) -> (Vec<Srt>, Vec<OnPath>, Vec<bool>) {
    let mut srt = rest_pose(tree);
    let mut paths = Vec::new();
    let n = tree.joints.len();
    let (mut node, mut branch) = (vec![None; n], vec![None; n]);
    for (j, a) in anims.unwrap_or(&[]).iter().enumerate().take(n) {
        let (Some(a), Some(s)) = (a, srt.get_mut(j)) else {
            continue;
        };
        let at = a.clock(t, true);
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
        (node[j], branch[j]) = visibility(a, at);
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

/// The point a share `f` (0..1) of the way along a spline: the segment is found by the
/// segment lengths the file stores, the place in it by its share of that length.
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
        0 => n.saturating_sub(1),
        1 => n.saturating_sub(1) / 3,
        2 | 3 => n.saturating_sub(3),
        _ => return None,
    };
    if segments == 0 {
        return Some(cv[0]);
    }
    let f = f.clamp(0.0, 1.0);
    // the segment and the share of it, by the stored lengths (else evenly)
    let lens: Vec<f32> = s.seg.iter().take(segments).copied().collect();
    let total: f32 = lens.iter().sum();
    let (seg, u) = if lens.len() == segments && total > 0.0 && total.is_finite() {
        let mut target = f * total;
        let mut k = 0;
        while k + 1 < segments && target > lens[k] {
            target -= lens[k];
            k += 1;
        }
        (
            k,
            if lens[k] > 0.0 {
                (target / lens[k]).clamp(0.0, 1.0)
            } else {
                0.0
            },
        )
    } else {
        let x = f * segments as f32;
        let k = (x.floor() as usize).min(segments - 1);
        (k, x - k as f32)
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

    #[test]
    fn later_phases_by_stage() {
        assert_eq!(later_phase_parts("GrNBa.dat"), [1, 2, 3, 4]);
        assert_eq!(later_phase_parts("GrNLa.dat"), [9]);
        assert!(later_phase_parts("GrIz.dat").is_empty());
    }

    fn spline(kind: u8, pts: &[[f32; 3]], seg: Vec<f32>) -> Spline {
        Spline {
            kind,
            n: pts.len() as i16,
            tension: 0.5,
            cv: pts.iter().flatten().copied().collect(),
            total: seg.iter().sum(),
            seg,
            poly: Vec::new(),
        }
    }

    fn set(ends: &[f32]) -> Vec<Option<AObj>> {
        ends.iter()
            .map(|&end| {
                Some(AObj {
                    flags: 0,
                    end,
                    tracks: Vec::new(),
                    object: None,
                })
            })
            .chain([None])
            .collect()
    }

    #[test]
    fn whispy_sets_are_found_by_length() {
        assert_eq!(set_end(&set(&[10.0, 35.0])), 35.0);
        assert_eq!(set_end(&[]), 0.0);
        // the face: sets of 35, 319, 33, 33, 35, 321 frames
        let face: Vec<_> = [35.0, 319.0, 33.0, 33.0, 35.0, 321.0]
            .iter()
            .map(|&e| set(&[e]))
            .collect();
        assert_eq!(
            blow_sets(&face),
            Some(BlowSets {
                sets: [Some(5), Some(1)],
                rest_when_idle: false
            })
        );
        // the flowers: 319 and 321, resting between blows
        let flowers = vec![set(&[319.0]), set(&[100.0, 321.0])];
        assert_eq!(
            blow_sets(&flowers),
            Some(BlowSets {
                sets: [Some(1), Some(0)],
                rest_when_idle: true
            })
        );
        assert_eq!(blow_sets(&[set(&[35.0])]), None);
        assert_eq!(blow_sets(&[]), None);
    }

    #[test]
    fn splines_pass_their_ends() {
        let s = spline(
            0,
            &[[0.0; 3], [10.0, 0.0, 0.0], [10.0, 30.0, 0.0]],
            vec![10.0, 30.0],
        );
        assert_eq!(spline_point(&s, 0.0), Some(Vec3::ZERO));
        // a quarter of 40 is 10: the end of the first segment
        assert_eq!(spline_point(&s, 0.25), Some(Vec3::new(10.0, 0.0, 0.0)));
        assert_eq!(spline_point(&s, 1.0), Some(Vec3::new(10.0, 30.0, 0.0)));
        let b = spline(
            1,
            &[[0.0; 3], [1.0, 2.0, 0.0], [3.0, 2.0, 0.0], [4.0, 0.0, 0.0]],
            vec![5.0],
        );
        assert_eq!(spline_point(&b, 1.0), Some(Vec3::new(4.0, 0.0, 0.0)));
        let c = spline(
            3,
            &[[-1.0, 0.0, 0.0], [0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            vec![1.0],
        );
        assert_eq!(spline_point(&c, 0.0), Some(Vec3::ZERO));
        assert_eq!(spline_point(&c, 1.0), Some(Vec3::new(1.0, 0.0, 0.0)));
        // nothing to follow
        assert_eq!(spline_point(&spline(2, &[], vec![]), 0.5), None);
        assert!(spline_point(&spline(9, &[[0.0; 3]; 4], vec![]), 0.5).is_none());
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
