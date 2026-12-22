//! Lighting and material animation: what a mesh's [`Material`] is at a frame, and the lights and
//! fog it is lit with.
//!
//! Material animation follows HSDLib's viewer (`LiveMaterial.ApplyAnim`, `LiveTObj.ApplyAnim`;
//! MIT): colour tracks replace the material's colours, the alpha track is `1 - value`, texture
//! tracks move, scale and turn the texture, change its blending and TEV colours and swap its
//! image (`TIMG`) and palette (`TCLT`).
//!
//! A light list lights as HSD sets GX up for it: the first ambient light (its colour only when it
//! lights the diffuse channel), and up to eight others, each on the diffuse channel, the specular
//! channel or both.

use crate::hsd::aobj::{AObj, MatAnim, TexAnim, mtrack, ttrack};
use crate::hsd::archive::Archive;
use crate::hsd::light::{Light, LightKind, lflag};
use crate::hsd::scene::{JointTree, jflag};
use crate::model::{MAX_TEX, Material, Textures};
use glam::Vec3;

/// Lights a shader takes besides the ambient.
pub const MAX_LIGHTS: usize = 8;

/// One light as the shader takes it, in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightUse {
    /// Infinitely far (`position` is the way to it).
    pub infinite: bool,
    pub diffuse: bool,
    pub specular: bool,
    pub color: [f32; 3],
    pub position: [f32; 3],
    /// The way it shines (unit length).
    pub direction: [f32; 3],
    /// GX's angle factors (`a0 + a1 cos + a2 cos²`; only spot lights have any).
    pub angle: [f32; 3],
    /// GX's distance factors (`1 / (k0 + k1 d + k2 d²)`).
    pub dist: [f32; 3],
}

impl LightUse {
    /// A light infinitely far in the direction `to`.
    pub fn infinite(to: Vec3, color: [f32; 3], diffuse: bool, specular: bool) -> LightUse {
        LightUse {
            infinite: true,
            diffuse,
            specular,
            color,
            position: to.to_array(),
            direction: (-to).normalize_or(Vec3::NEG_Y).to_array(),
            angle: [1.0, 0.0, 0.0],
            dist: [1.0, 0.0, 0.0],
        }
    }
}

/// The lights something is drawn with.
#[derive(Clone, Debug, PartialEq)]
pub struct Lighting {
    /// Multiplied with each material's ambient colour.
    pub ambient: [f32; 3],
    pub lights: Vec<LightUse>,
}

impl Default for Lighting {
    /// The game's own lights for a stage without any: white ambient and a white light from the
    /// front, above and to the right.
    fn default() -> Lighting {
        Lighting {
            ambient: [1.0; 3],
            lights: vec![LightUse::infinite(Vec3::splat(0.57), [1.0; 3], true, true)],
        }
    }
}

impl Lighting {
    /// A light list's lighting; without any light, the default one.
    pub fn of(lights: &[Light]) -> Lighting {
        if lights.is_empty() {
            return Lighting::default();
        }
        let shown = || lights.iter().filter(|l| l.lights());
        let rgb = |l: &Light| [l.color[0], l.color[1], l.color[2]];
        let ambient = shown()
            .find(|l| l.kind == LightKind::Ambient)
            .filter(|l| l.flags & lflag::DIFFUSE != 0)
            .map_or([0.0; 3], rgb);
        let lights = shown()
            .filter(|l| l.kind != LightKind::Ambient)
            .take(MAX_LIGHTS)
            .map(|l| {
                let (angle, dist) = l.factors();
                LightUse {
                    infinite: l.kind == LightKind::Infinite,
                    diffuse: l.flags & lflag::DIFFUSE != 0,
                    specular: l.flags & lflag::SPECULAR != 0,
                    color: rgb(l),
                    position: l.position,
                    direction: l.direction(),
                    angle,
                    dist,
                }
            })
            .collect();
        Lighting { ambient, lights }
    }
}

/// The texture indices a texture animation's `TIMG` / `TCLT` tracks pick from: `[image][palette]`.
pub type TexTable = Vec<Vec<usize>>;

/// Decode a texture animation's images (each with each of its palettes, or none) into
/// `textures`. Images that don't decode are left out.
pub fn tex_table(a: &Archive, t: &TexAnim, textures: &mut Textures) -> TexTable {
    t.images
        .iter()
        .map(|img| {
            if t.tluts.is_empty() {
                textures.image(a, img, None).ok().into_iter().collect()
            } else {
                t.tluts
                    .iter()
                    .filter_map(|p| textures.image(a, img, Some(p)).ok())
                    .collect()
            }
        })
        .collect()
}

fn unit(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// `base` at `frame` of `anim` (its clock looped when `force_loop`). `tables` are
/// [`tex_table`]s for `anim.tex`, in order.
pub fn animate(
    base: &Material,
    anim: &MatAnim,
    tables: &[TexTable],
    frame: f32,
    force_loop: bool,
) -> Material {
    animate_with(base, anim, tables, &|a| a.clock(frame, force_loop))
}

/// [`animate`] with each AObj's time given by `clock`.
pub fn animate_with(
    base: &Material,
    anim: &MatAnim,
    tables: &[TexTable],
    clock: &dyn Fn(&AObj) -> f32,
) -> Material {
    let mut m = *base;
    if let Some(a) = &anim.aobj {
        for (kind, v) in a.values(clock(a)) {
            match kind {
                k if (mtrack::AMBIENT_R..mtrack::AMBIENT_R + 3).contains(&k) => {
                    m.ambient[usize::from(k - mtrack::AMBIENT_R)] = unit(v);
                }
                k if (mtrack::DIFFUSE_R..mtrack::DIFFUSE_R + 3).contains(&k) => {
                    m.diffuse[usize::from(k - mtrack::DIFFUSE_R)] = unit(v);
                }
                k if (mtrack::SPECULAR_R..mtrack::SPECULAR_R + 3).contains(&k) => {
                    m.specular[usize::from(k - mtrack::SPECULAR_R)] = unit(v);
                }
                mtrack::ALPHA => m.alpha = unit(1.0 - v),
                mtrack::PE_REF0 => m.alpha_ref[0] = unit(v),
                mtrack::PE_REF1 => m.alpha_ref[1] = unit(v),
                _ => {}
            }
        }
    }
    for (k, t) in anim.tex.iter().enumerate() {
        let Some(a) = &t.aobj else { continue };
        let Some(slot) = m
            .textures
            .iter_mut()
            .take(MAX_TEX)
            .flatten()
            .find(|u| u.id == t.id)
        else {
            continue;
        };
        let table = tables.get(k);
        let (mut img, mut pal) = (None, None);
        for (kind, v) in a.values(clock(a)) {
            match kind {
                ttrack::TIMG => img = Some(v),
                ttrack::TCLT => pal = Some(v),
                ttrack::TRAU => slot.translate[0] = v,
                ttrack::TRAV => slot.translate[1] = v,
                ttrack::SCAU => slot.scale[0] = v,
                ttrack::SCAV => slot.scale[1] = v,
                ttrack::ROTX..=ttrack::ROTZ => slot.rotate[usize::from(kind - ttrack::ROTX)] = v,
                ttrack::BLEND | ttrack::TS_BLEND => slot.blending = v,
                ttrack::KONST_R..=ttrack::TEV1_A => {
                    let i = usize::from(kind - ttrack::KONST_R);
                    if let Some(tv) = slot.tev.as_mut() {
                        let reg = match i / 4 {
                            0 => &mut tv.konst,
                            1 => &mut tv.tev0,
                            _ => &mut tv.tev1,
                        };
                        reg[i % 4] = unit(v);
                    }
                }
                _ => {}
            }
        }
        if let Some(table) = table
            && (img.is_some() || pal.is_some())
        {
            let pick =
                |v: Option<f32>| v.map_or(0, |v| if v.is_finite() && v > 0.0 { v as usize } else { 0 });
            let row = table.get(pick(img)).or(table.first());
            if let Some(&i) = row.and_then(|r| r.get(pick(pal)).or(r.first())) {
                slot.image = i;
            }
        }
    }
    m
}

/// Whether an AObj's joint visibility tracks hide the joint at `t` (`NODE` hides the joint's own
/// meshes, `BRANCH` its subtree too), as `(node, branch)`.
pub fn visibility(a: &AObj, t: f32) -> (Option<bool>, Option<bool>) {
    let (mut node, mut branch) = (None, None);
    for (kind, v) in a.values(t) {
        match kind {
            crate::hsd::aobj::jtrack::NODE => node = Some(v > 0.5),
            crate::hsd::aobj::jtrack::BRANCH => branch = Some(v > 0.5),
            _ => {}
        }
    }
    (node, branch)
}

/// Which joints' meshes are hidden: a joint's `HIDDEN` flag, changed by the visibility tracks
/// as HSD plays them (parents before children): `BRANCH` shows or hides the joint and its whole
/// subtree, `NODE` the joint alone, and a joint's own track wins over its parent's `BRANCH`.
pub fn hidden_joints(tree: &JointTree, node: &[Option<bool>], branch: &[Option<bool>]) -> Vec<bool> {
    let n = tree.joints.len();
    // the BRANCH value a joint's subtree gets from it or its ancestors
    let mut down: Vec<Option<bool>> = vec![None; n];
    let mut hidden = vec![false; n];
    for (j, joint) in tree.joints.iter().enumerate() {
        let inherited = joint.parent.and_then(|p| down.get(p).copied().flatten());
        let own = branch.get(j).copied().flatten();
        down[j] = own.or(inherited);
        let shown = node.get(j).copied().flatten().or(down[j]);
        hidden[j] = match shown {
            Some(v) => !v,
            None => joint.flags & jflag::HIDDEN != 0,
        };
    }
    hidden
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{Key, Op, Track};
    use crate::hsd::light::Fade;

    fn track(kind: u8, v: f32) -> Track {
        Track {
            kind,
            start: 0.0,
            keys: vec![Key {
                frame: 0.0,
                value: v,
                tan: 0.0,
                op: Op::Constant,
            }],
        }
    }

    #[test]
    fn colour_and_alpha_tracks() {
        let anim = MatAnim {
            aobj: Some(AObj {
                flags: 0,
                end: 10.0,
                tracks: vec![track(mtrack::DIFFUSE_R + 1, 0.25), track(mtrack::ALPHA, 0.75)],
                object: None,
            }),
            tex: Vec::new(),
        };
        let m = animate(&Material::plain(), &anim, &[], 3.0, false);
        assert_eq!(m.diffuse, [1.0, 0.25, 1.0, 1.0]);
        assert_eq!(m.alpha, 0.25);
    }

    #[test]
    fn lights_from_a_list() {
        let l = |kind, flags, c: f32| Light {
            kind,
            flags,
            color: [c, c, c, 1.0],
            position: [0.0, 1.0, 0.0],
            interest: None,
            fade: Fade::None,
        };
        let got = Lighting::of(&[
            l(LightKind::Ambient, 4, 0.75),
            l(LightKind::Ambient, 4, 0.5),
            l(LightKind::Infinite, 0xd, 1.0),
            l(LightKind::Point, 0x20 | 4, 1.0),
        ]);
        // the first ambient light only
        assert_eq!(got.ambient, [0.75; 3]);
        assert_eq!(got.lights.len(), 1);
        assert!(got.lights[0].infinite && got.lights[0].diffuse && got.lights[0].specular);
        assert_eq!(got.lights[0].direction, [0.0, -1.0, 0.0]);
        // an ambient light that doesn't light the diffuse channel is still the one
        let dark = Lighting::of(&[l(LightKind::Ambient, 0, 0.75), l(LightKind::Ambient, 4, 0.5)]);
        assert_eq!(dark.ambient, [0.0; 3]);
        assert_eq!(Lighting::of(&[]), Lighting::default());
    }
}
