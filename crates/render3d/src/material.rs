//! Lighting and material animation: what a mesh's [`Material`] is at a frame, and the lights and
//! fog it is lit with.
//!
//! Material animation follows HSDLib's viewer (`LiveMaterial.ApplyAnim`, `LiveTObj.ApplyAnim`;
//! MIT): colour tracks replace the material's colours, the alpha track is `1 - value`, texture
//! tracks move, scale and turn the texture, change its blending and TEV colours and swap its
//! image (`TIMG`) and palette (`TCLT`). Lights are the stage part's own (a part's `map_head`
//! light list), at most four besides the ambient, as HSDLib's viewer draws them.

use crate::hsd::aobj::{AObj, MatAnim, TexAnim, mtrack, ttrack};
use crate::hsd::archive::Archive;
use crate::hsd::light::{Fog, Light, LightKind, lflag};
use crate::hsd::scene::{JointTree, jflag};
use crate::model::{MAX_TEX, Material, Textures};

/// Lights a shader takes besides the ambient.
pub const MAX_LIGHTS: usize = 4;

/// One light as the shader takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightUse {
    /// Infinite (`position` is the direction it comes from) or not (a point light; a spot light
    /// is drawn as a point light).
    pub infinite: bool,
    pub diffuse: bool,
    pub specular: bool,
    pub color: [f32; 3],
    pub position: [f32; 3],
    /// Distance attenuation `k0, k1, k2`.
    pub atten: [f32; 3],
}

/// The lights and fog a group of meshes is drawn with.
#[derive(Clone, Debug, PartialEq)]
pub struct Lighting {
    pub ambient: [f32; 3],
    pub lights: Vec<LightUse>,
    pub fog: Option<Fog>,
}

impl Default for Lighting {
    /// A grey ambient and one white light from the front, above and to the right (for models
    /// without lights of their own).
    fn default() -> Lighting {
        Lighting {
            ambient: [0.5; 3],
            lights: vec![LightUse {
                infinite: true,
                diffuse: true,
                specular: true,
                color: [0.85; 3],
                position: [0.3, 0.7, 0.6],
                atten: [1.0, 0.0, 0.0],
            }],
            fog: None,
        }
    }
}

impl Lighting {
    /// A light list's lighting (the ambient lights summed, the first four others), with `fog`.
    /// An empty list is the default lighting.
    pub fn of(lights: &[Light], fog: Option<Fog>) -> Lighting {
        let usable: Vec<&Light> = lights.iter().filter(|l| l.lights()).collect();
        if usable.is_empty() {
            return Lighting {
                fog,
                ..Lighting::default()
            };
        }
        let mut ambient = [0.0f32; 3];
        let mut out = Vec::new();
        for l in usable {
            let color = [l.color[0], l.color[1], l.color[2]];
            if l.kind == LightKind::Ambient {
                for (a, c) in ambient.iter_mut().zip(color) {
                    *a += c;
                }
            } else if out.len() < MAX_LIGHTS {
                out.push(LightUse {
                    infinite: l.kind == LightKind::Infinite,
                    diffuse: l.flags & lflag::DIFFUSE != 0,
                    specular: l.flags & lflag::SPECULAR != 0,
                    color,
                    position: l.position,
                    atten: l.attenuation(),
                });
            }
        }
        Lighting {
            ambient: ambient.map(|a| a.min(1.0)),
            lights: out,
            fog,
        }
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
    let mut m = *base;
    if let Some(a) = &anim.aobj {
        for (kind, v) in a.values(a.clock(frame, force_loop)) {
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
        for (kind, v) in a.values(a.clock(frame, force_loop)) {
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
    use crate::hsd::light::LightKind;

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
        assert!(m.translucent());
    }

    #[test]
    fn lights_from_a_list() {
        let l = |kind, flags, c: f32| Light {
            kind,
            flags,
            color: [c, c, c, 1.0],
            position: [0.0, 1.0, 0.0],
            interest: None,
            raw: None,
            reference: None,
        };
        let got = Lighting::of(
            &[
                l(LightKind::Ambient, 4, 0.75),
                l(LightKind::Ambient, 4, 0.5),
                l(LightKind::Infinite, 0xd, 1.0),
                l(LightKind::Point, 0x20 | 4, 1.0),
            ],
            None,
        );
        assert_eq!(got.ambient, [1.0; 3]);
        assert_eq!(got.lights.len(), 1);
        assert!(got.lights[0].infinite && got.lights[0].diffuse && got.lights[0].specular);
        assert_eq!(Lighting::of(&[], None), Lighting::default());
    }
}
