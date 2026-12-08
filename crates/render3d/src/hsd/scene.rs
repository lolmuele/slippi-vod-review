//! The HSD scene graph: joints (JObj) with their meshes (DObj), materials (MObj), textures
//! (TObj, image and palette descriptors) and primitive lists (PObj: vertex attribute descriptors,
//! a GX display list and the envelope weights of skinned meshes).
//!
//! Ported from melee-3d-viewer's `loadJoint`, `loadMObj`, `loadPObjs` and friends
//! (`src/render3d/hsd.ts`, MIT). Field offsets are the community-documented HSD layouts (also in
//! HSDLib, MIT). Lists and trees are walked with loop and depth guards, so a damaged file gives an
//! error instead of hanging or overflowing the stack.

use super::archive::{Archive, HsdError, Result, malformed};
use std::collections::{HashMap, HashSet};

/// JObj flags.
pub mod jflag {
    pub const SKELETON: u32 = 1 << 0;
    pub const SKELETON_ROOT: u32 = 1 << 1;
    pub const ENVELOPE: u32 = 1 << 2;
    pub const CLASSICAL_SCALE: u32 = 1 << 3;
    pub const HIDDEN: u32 = 1 << 4;
    pub const PTCL: u32 = 1 << 5;
    pub const BILLBOARD_MASK: u32 = 0xf << 9;
    pub const INSTANCE: u32 = 1 << 12;
    pub const SPLINE: u32 = 1 << 14;
    pub const USE_QUATERNION: u32 = 1 << 17;
}

/// The longest linked list or deepest tree we follow; real files are far below this.
const MAX_LIST: usize = 1 << 16;
const MAX_DEPTH: usize = 512;

/// A joint. Indices are preorder positions in the tree it was loaded from.
#[derive(Clone, Debug)]
pub struct JObj {
    pub offset: u32,
    pub index: usize,
    /// Preorder index of the parent, `None` for a root.
    pub parent: Option<usize>,
    pub flags: u32,
    pub rot: [f32; 3],
    pub scale: [f32; 3],
    pub trans: [f32; 3],
    /// Inverse bind matrix (HSD's 3x4 row-major `Mtx`), for joints skinned meshes bind to.
    pub inv_bind: Option<[f32; 12]>,
    /// Child joint indices.
    pub children: Vec<usize>,
    /// Indices into [`JointTree::dobjs`].
    pub dobjs: Vec<usize>,
    pub spline: Option<Spline>,
    /// A copy of a joint drawn again through an instance joint (`JOBJ_INSTANCE`): the instance's
    /// index, the instanced subtree's root and the joint this one copies.
    pub instance: Option<Instance>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instance {
    pub joint: usize,
    pub template: usize,
    pub source: usize,
}

/// An HSD spline (a joint's curve that a PATH track moves another joint along).
#[derive(Clone, Debug, Default)]
pub struct Spline {
    /// 0 straight segments, 1 Bezier, 2 B-spline, 3 cardinal.
    pub kind: u8,
    pub n: i16,
    pub tension: f32,
    pub cv: Vec<f32>,
    pub total: f32,
    pub seg: Vec<f32>,
    pub poly: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct DObj {
    /// Preorder index of this DObj in its tree.
    pub index: usize,
    /// The joint it hangs off.
    pub joint: usize,
    pub mobj: Option<MObj>,
    pub pobjs: Vec<PObj>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Image {
    pub offset: u32,
    pub data_off: u32,
    pub width: u16,
    pub height: u16,
    pub format: u32,
    pub mipmap: bool,
    pub min_lod: f32,
    pub max_lod: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tlut {
    pub offset: u32,
    pub data_off: u32,
    /// 0 IA8, 1 RGB565, 2 RGB5A3.
    pub format: u32,
    pub count: u16,
}

/// `HSD_TObjTevDesc`: a texture's own TEV stage.
#[derive(Clone, Debug, PartialEq)]
pub struct TevDesc {
    pub color_op: u8,
    pub alpha_op: u8,
    pub color_bias: u8,
    pub alpha_bias: u8,
    pub color_scale: u8,
    pub alpha_scale: u8,
    pub color_clamp: u8,
    pub alpha_clamp: u8,
    pub color_in: [u8; 4],
    pub alpha_in: [u8; 4],
    pub konst: [f32; 4],
    pub tev0: [f32; 4],
    pub tev1: [f32; 4],
    pub active: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TObj {
    /// GXTexMapID: what a texture animation is matched by.
    pub id: u32,
    pub src: u32,
    pub flags: u32,
    pub rotate: [f32; 3],
    pub scale: [f32; 3],
    pub translate: [f32; 3],
    pub wrap_s: u32,
    pub wrap_t: u32,
    pub repeat_s: u8,
    pub repeat_t: u8,
    pub blending: f32,
    /// 0 GX_NEAR, 1 GX_LINEAR.
    pub mag_filt: u32,
    /// Minification filter (GX_NEAR .. GX_LIN_MIP_LIN) and LOD bias.
    pub lod: Option<(u32, f32)>,
    pub image: Image,
    pub tlut: Option<Tlut>,
    pub tev: Option<TevDesc>,
}

/// `HSD_PEDesc`: blending, alpha test and depth settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeDesc {
    pub flags: u8,
    pub ref0: u8,
    pub ref1: u8,
    pub dest_alpha: u8,
    /// 0 none, 1 blend, 2 logic, 3 subtract.
    pub kind: u8,
    pub src: u8,
    pub dst: u8,
    pub logic_op: u8,
    pub z_comp: u8,
    pub alpha_comp0: u8,
    pub alpha_op: u8,
    pub alpha_comp1: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MObj {
    pub render_mode: u32,
    pub tobjs: Vec<TObj>,
    pub ambient: [f32; 4],
    pub diffuse: [f32; 4],
    pub specular: [f32; 4],
    pub alpha: f32,
    pub shininess: f32,
    pub pe: Option<PeDesc>,
}

/// One vertex attribute descriptor (`GXVtxDescList` + `GXVtxAttrFmtList` as HSD stores them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VtxAttr {
    /// GXAttr: 0 PNMTXIDX, 9 POS, 10 NRM, 11/12 CLR0/1, 13.. TEX0.., 25 NBT.
    pub attr: u32,
    /// 0 none, 1 direct, 2 index8, 3 index16.
    pub kind: u32,
    pub cnt: u32,
    pub comp_type: u32,
    pub shift: u8,
    pub stride: u16,
    pub data_off: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PObjKind {
    Rigid,
    Envelope,
    Shape,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PObj {
    pub flags: u16,
    pub kind: PObjKind,
    pub attrs: Vec<VtxAttr>,
    pub dl_off: u32,
    pub dl_size: u32,
    /// Skinned meshes: one envelope per matrix slot, each a list of (joint offset, weight).
    pub envelopes: Vec<Vec<(u32, f32)>>,
    /// A rigid mesh's second joint (by offset), for HSD's shared-vertex skin.
    pub skin_joint: Option<u32>,
}

/// A loaded joint tree, flattened in preorder.
#[derive(Clone, Debug)]
pub struct JointTree {
    pub joints: Vec<JObj>,
    pub dobjs: Vec<DObj>,
}

impl JointTree {
    /// Joint index by its offset in the archive (copies through instance joints excluded).
    pub fn index_by_offset(&self) -> HashMap<u32, usize> {
        self.joints
            .iter()
            .filter(|j| j.instance.is_none())
            .map(|j| (j.offset, j.index))
            .collect()
    }
}

fn load_spline(a: &Archive, o: u32) -> Result<Spline> {
    let kind = a.u8(o)?;
    let n = a.i16(o + 2)?;
    let floats = |at: Option<u32>, count: i64| -> Result<Vec<f32>> {
        let count = count.clamp(0, 1 << 16) as u32;
        match at {
            None => Ok(vec![0.0; count as usize]),
            Some(at) => (0..count).map(|i| a.f32(at + i * 4)).collect(),
        }
    };
    // a Bezier has three points a segment; the others read one either side
    let n64 = i64::from(n);
    let cvs = if kind == 1 { (n64 - 1) * 3 + 1 } else { n64 + 2 };
    Ok(Spline {
        kind,
        n,
        tension: a.f32(o + 4)?,
        cv: floats(a.ptr(o + 8)?, cvs * 3)?,
        total: a.f32(o + 0x0c)?,
        seg: floats(a.ptr(o + 0x10)?, n64)?,
        poly: floats(a.ptr(o + 0x14)?, (n64 - 1).max(0) * 5)?,
    })
}

/// Load the joint tree rooted at `off` (and its siblings).
pub fn load_joint(a: &Archive, off: u32) -> Result<JointTree> {
    // the offsets of every joint reachable without passing through an instance joint
    let mut in_tree = HashSet::new();
    let mut stack = vec![off];
    while let Some(first) = stack.pop() {
        let mut o = Some(first);
        let mut guard = 0;
        while let Some(at) = o {
            if !in_tree.insert(at) {
                break;
            }
            guard += 1;
            if guard > MAX_LIST || in_tree.len() > MAX_LIST {
                return malformed("joint tree too large");
            }
            let flags = a.u32(at + 0x04)?;
            if let Some(child) = a.ptr(at + 0x08)?
                && flags & jflag::INSTANCE == 0
            {
                stack.push(child);
            }
            o = a.ptr(at + 0x0c)?;
        }
    }
    let mut w = Walker {
        a,
        joints: Vec::new(),
        dobjs: Vec::new(),
        seen: HashSet::new(),
        in_tree,
        instances: Vec::new(),
    };
    w.walk(off, None, 0)?;
    // copies of instanced subtrees go after every joint of the file, so animations keep their indices
    let by_offset: HashMap<u32, usize> = w.joints.iter().map(|j| (j.offset, j.index)).collect();
    let instances = std::mem::take(&mut w.instances);
    for (joint, child) in instances {
        let Some(&template) = by_offset.get(&child) else {
            continue;
        };
        let copy = w.copy_of(
            template,
            joint,
            Instance {
                joint,
                template,
                source: template,
            },
            0,
        )?;
        if let Some(j) = w.joints.get_mut(joint) {
            j.children = vec![copy];
        }
    }
    Ok(JointTree {
        joints: w.joints,
        dobjs: w.dobjs,
    })
}

struct Walker<'a> {
    a: &'a Archive,
    joints: Vec<JObj>,
    dobjs: Vec<DObj>,
    seen: HashSet<u32>,
    in_tree: HashSet<u32>,
    instances: Vec<(usize, u32)>,
}

impl Walker<'_> {
    fn walk(&mut self, off: u32, parent: Option<usize>, depth: usize) -> Result<Vec<usize>> {
        if depth > MAX_DEPTH {
            return malformed("joint tree too deep");
        }
        let a = self.a;
        let mut out = Vec::new();
        let mut o = Some(off);
        while let Some(at) = o {
            if !self.seen.insert(at) {
                return malformed("joint tree loops back on itself");
            }
            let flags = a.u32(at + 0x04)?;
            let index = self.joints.len();
            let inv_bind = match a.ptr(at + 0x38)? {
                Some(ib) => {
                    let mut m = [0f32; 12];
                    for (i, v) in m.iter_mut().enumerate() {
                        *v = a.f32(ib + i as u32 * 4)?;
                    }
                    Some(m)
                }
                None => None,
            };
            let content = a.ptr(at + 0x10)?;
            let spline = match content {
                Some(c) if flags & jflag::SPLINE != 0 => Some(load_spline(a, c)?),
                _ => None,
            };
            self.joints.push(JObj {
                offset: at,
                index,
                parent,
                flags,
                rot: a.vec3(at + 0x14)?,
                scale: a.vec3(at + 0x20)?,
                trans: a.vec3(at + 0x2c)?,
                inv_bind,
                children: Vec::new(),
                dobjs: Vec::new(),
                spline,
                instance: None,
            });
            if let Some(first) = content
                && flags & (jflag::SPLINE | jflag::PTCL) == 0
            {
                let mut d = Some(first);
                let mut seen = HashSet::new();
                while let Some(dob) = d {
                    if !seen.insert(dob) || seen.len() > MAX_LIST {
                        return malformed("mesh list loops back on itself");
                    }
                    let mobj = a.ptr(dob + 0x08)?.map(|m| load_mobj(a, m)).transpose()?;
                    let pobjs = match a.ptr(dob + 0x0c)? {
                        Some(p) => load_pobjs(a, p)?,
                        None => Vec::new(),
                    };
                    let di = self.dobjs.len();
                    self.dobjs.push(DObj {
                        index: di,
                        joint: index,
                        mobj,
                        pobjs,
                    });
                    self.joints[index].dobjs.push(di);
                    d = a.ptr(dob + 0x04)?;
                }
            }
            match a.ptr(at + 0x08)? {
                Some(child) if flags & jflag::INSTANCE != 0 && self.in_tree.contains(&child) => {
                    self.instances.push((index, child));
                }
                Some(child) => {
                    let kids = self.walk(child, Some(index), depth + 1)?;
                    self.joints[index].children = kids;
                }
                None => {}
            }
            out.push(index);
            o = a.ptr(at + 0x0c)?;
        }
        Ok(out)
    }

    fn copy_of(&mut self, src: usize, parent: usize, inst: Instance, depth: usize) -> Result<usize> {
        if depth > MAX_DEPTH || self.joints.len() > MAX_LIST {
            return malformed("instanced joint tree too large");
        }
        let Some(s) = self.joints.get(src).cloned() else {
            return malformed("instance of a missing joint");
        };
        let index = self.joints.len();
        let kids = s.children.clone();
        self.joints.push(JObj {
            index,
            parent: Some(parent),
            children: Vec::new(),
            instance: Some(Instance { source: src, ..inst }),
            ..s
        });
        let mut children = Vec::with_capacity(kids.len());
        for k in kids {
            children.push(self.copy_of(k, index, inst, depth + 1)?);
        }
        self.joints[index].children = children;
        Ok(index)
    }
}

pub fn load_image(a: &Archive, img: u32) -> Result<Image> {
    let has = (img as usize).saturating_add(0x18) <= a.len();
    Ok(Image {
        offset: img,
        data_off: a.u32(img)?,
        width: a.u16(img + 4)?,
        height: a.u16(img + 6)?,
        format: a.u32(img + 8)?,
        mipmap: has && a.u32(img + 0x0c)? != 0,
        min_lod: if has { a.f32(img + 0x10)? } else { 0.0 },
        max_lod: if has { a.f32(img + 0x14)? } else { 0.0 },
    })
}

pub fn load_tlut(a: &Archive, tl: u32) -> Result<Tlut> {
    Ok(Tlut {
        offset: tl,
        data_off: a.u32(tl)?,
        format: a.u32(tl + 4)?,
        count: a.u16(tl + 0x0c)?,
    })
}

fn load_tev(a: &Archive, o: u32) -> Result<Option<TevDesc>> {
    let active = a.u32(o + 0x1c)?;
    if active & 0xc000_0000 == 0 {
        return Ok(None);
    }
    let b = |i: u32| a.u8(o + i);
    let four = |i: u32| -> Result<[u8; 4]> { Ok([b(i)?, b(i + 1)?, b(i + 2)?, b(i + 3)?]) };
    Ok(Some(TevDesc {
        color_op: b(0)?,
        alpha_op: b(1)?,
        color_bias: b(2)?,
        alpha_bias: b(3)?,
        color_scale: b(4)?,
        alpha_scale: b(5)?,
        color_clamp: b(6)?,
        alpha_clamp: b(7)?,
        color_in: four(8)?,
        alpha_in: four(12)?,
        konst: a.rgba(o + 0x10)?,
        tev0: a.rgba(o + 0x14)?,
        tev1: a.rgba(o + 0x18)?,
        active,
    }))
}

pub fn load_mobj(a: &Archive, o: u32) -> Result<MObj> {
    let mut tobjs = Vec::new();
    let mut t = a.ptr(o + 0x08)?;
    let mut seen = HashSet::new();
    while let Some(at) = t {
        if !seen.insert(at) || seen.len() > 64 {
            return malformed("texture list loops back on itself");
        }
        t = a.ptr(at + 0x04)?;
        let Some(img) = a.ptr(at + 0x4c)? else { continue };
        let lod = match a.ptr(at + 0x54)? {
            Some(l) => Some((a.u32(l)? & 7, a.f32(l + 4)?)),
            None => None,
        };
        tobjs.push(TObj {
            id: a.u32(at + 0x08)?,
            src: a.u32(at + 0x0c)?,
            rotate: a.vec3(at + 0x10)?,
            scale: a.vec3(at + 0x1c)?,
            translate: a.vec3(at + 0x28)?,
            wrap_s: a.u32(at + 0x34)?,
            wrap_t: a.u32(at + 0x38)?,
            repeat_s: a.u8(at + 0x3c)?,
            repeat_t: a.u8(at + 0x3d)?,
            flags: a.u32(at + 0x40)?,
            blending: a.f32(at + 0x44)?,
            mag_filt: u32::from(a.u32(at + 0x48)? != 0),
            lod,
            image: load_image(a, img)?,
            tlut: a.ptr(at + 0x50)?.map(|p| load_tlut(a, p)).transpose()?,
            tev: match a.ptr(at + 0x58)? {
                Some(p) => load_tev(a, p)?,
                None => None,
            },
        });
    }
    let mat = a.ptr(o + 0x0c)?;
    let pe = match a.ptr(o + 0x14)? {
        Some(p) => {
            let b = |i: u32| a.u8(p + i);
            Some(PeDesc {
                flags: b(0)?,
                ref0: b(1)?,
                ref1: b(2)?,
                dest_alpha: b(3)?,
                kind: b(4)?,
                src: b(5)?,
                dst: b(6)?,
                logic_op: b(7)?,
                z_comp: b(8)?,
                alpha_comp0: b(9)?,
                alpha_op: b(10)?,
                alpha_comp1: b(11)?,
            })
        }
        None => None,
    };
    Ok(MObj {
        render_mode: a.u32(o + 0x04)?,
        tobjs,
        ambient: mat
            .map(|m| a.rgba(m))
            .transpose()?
            .unwrap_or([0.5, 0.5, 0.5, 1.0]),
        diffuse: mat.map(|m| a.rgba(m + 4)).transpose()?.unwrap_or([1.0; 4]),
        specular: mat.map(|m| a.rgba(m + 8)).transpose()?.unwrap_or([1.0; 4]),
        alpha: mat.map(|m| a.f32(m + 0x0c)).transpose()?.unwrap_or(1.0),
        shininess: mat.map(|m| a.f32(m + 0x10)).transpose()?.unwrap_or(50.0),
        pe,
    })
}

pub fn load_pobjs(a: &Archive, first: u32) -> Result<Vec<PObj>> {
    let mut out = Vec::new();
    let mut o = Some(first);
    let mut seen = HashSet::new();
    while let Some(at) = o {
        if !seen.insert(at) || seen.len() > MAX_LIST {
            return malformed("primitive list loops back on itself");
        }
        o = a.ptr(at + 0x04)?;
        let Some(al) = a.ptr(at + 0x08)? else { continue };
        let mut attrs = Vec::new();
        let mut p = al;
        loop {
            let attr = a.u32(p)?;
            if attr == 0xff {
                break;
            }
            if attrs.len() >= 32 {
                return malformed("vertex descriptor list without an end");
            }
            attrs.push(VtxAttr {
                attr,
                kind: a.u32(p + 0x04)?,
                cnt: a.u32(p + 0x08)?,
                comp_type: a.u32(p + 0x0c)?,
                shift: a.u8(p + 0x10)?,
                stride: a.u16(p + 0x12)?,
                data_off: a.u32(p + 0x14)?,
            });
            p = p.checked_add(0x18).ok_or(HsdError::OutOfBounds {
                offset: u64::from(p),
                len: 0x18,
            })?;
        }
        let flags = a.u16(at + 0x0c)?;
        let kind = match flags & 0x3000 {
            0x2000 => PObjKind::Envelope,
            0x1000 => PObjKind::Shape,
            _ => PObjKind::Rigid,
        };
        let contents = a.ptr(at + 0x14)?;
        let mut envelopes = Vec::new();
        if let (PObjKind::Envelope, Some(c)) = (kind, contents) {
            let mut q = c;
            while let Some(env) = a.ptr(q)? {
                if envelopes.len() >= 256 {
                    return malformed("envelope list without an end");
                }
                let mut list = Vec::new();
                let mut e = env;
                while let Some(j) = a.ptr(e)? {
                    if list.len() >= 64 {
                        return malformed("envelope without an end");
                    }
                    list.push((j, a.f32(e + 4)?));
                    e += 8;
                }
                envelopes.push(list);
                q += 4;
            }
        }
        out.push(PObj {
            flags,
            kind,
            attrs,
            dl_off: a.u32(at + 0x10)?,
            dl_size: u32::from(a.u16(at + 0x0e)?) * 32,
            envelopes,
            skin_joint: if kind == PObjKind::Rigid { contents } else { None },
        });
    }
    Ok(out)
}
