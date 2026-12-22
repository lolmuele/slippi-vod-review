//! HSD lights (LObj descriptions) and fog descriptions, as stage parts keep them.
//!
//! Layouts from HSDLib (MIT, Ploaj: `HSD_Light`, `HSD_LOBJ`, `HSD_WOBJ`, `HSD_LightPoint`,
//! `HSD_LightSpot`, `HSD_LightAttn`, `HSD_LightAnim`, `HSD_WObjAnim`, `HSD_FogDesc`). How a light
//! fades with distance and angle is GX's (`GXInitLightDistAttn`, `GXInitLightSpot`: the formulas
//! the SDK documents). Every read is bounds-checked.

use super::aobj::{AObj, load_aobj, pointer_array};
use super::archive::{Archive, Result};
use super::scene::{Spline, load_spline};
use crate::anim::Srt;
use crate::pose::srt_matrix;
use crate::stage_scene::spline_point;
use glam::{Mat4, Vec3};

/// LObj flags.
pub mod lflag {
    pub const KIND_MASK: u16 = 3;
    pub const AMBIENT: u16 = 0;
    pub const INFINITE: u16 = 1;
    pub const POINT: u16 = 2;
    pub const SPOT: u16 = 3;
    /// Lights the diffuse colour channel.
    pub const DIFFUSE: u16 = 1 << 2;
    /// Lights the specular channel.
    pub const SPECULAR: u16 = 1 << 3;
    pub const ALPHA: u16 = 1 << 4;
    pub const HIDDEN: u16 = 1 << 5;
    /// The one the game casts shadows by (its own flag, from the stage's table).
    pub const SHADOW: u16 = 1 << 10;
}

const LOBJ_SIZE: usize = 0x1c;
const WOBJ_SIZE: usize = 0x10;
const FOG_SIZE: usize = 0x14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightKind {
    Ambient,
    Infinite,
    Point,
    Spot,
}

/// A light as its description has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub kind: LightKind,
    /// [`lflag`] bits.
    pub flags: u16,
    pub color: [f32; 4],
    /// Where it is (for an infinite light: the direction it comes from).
    pub position: [f32; 3],
    /// What a spot light points at.
    pub interest: Option<[f32; 3]>,
    pub fade: Fade,
}

/// How a point or spot light fades, as its description has it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Fade {
    /// An ambient or infinite light.
    #[default]
    None,
    /// GX's own factors: by angle (`a0 + a1 cos + a2 cos²`) and by distance
    /// (`1 / (k0 + k1 d + k2 d²)`).
    Raw { angle: [f32; 3], dist: [f32; 3] },
    /// A brightness at a distance and GX's curve to it, and for a spot light its cone (degrees)
    /// and the curve to its edge.
    Curve {
        brightness: f32,
        distance: f32,
        curve: u32,
        cone: Option<(f32, u32)>,
    },
}

/// `GXInitLightDistAttn`: the distance factors of a light that has `brightness` left at
/// `distance`; curve 1 gentle, 2 medium, 3 steep, else none.
fn dist_factors(brightness: f32, distance: f32, curve: u32) -> [f32; 3] {
    if distance.is_nan() || distance <= 0.0 || brightness <= 0.0 || brightness >= 1.0 {
        return [1.0, 0.0, 0.0];
    }
    let k = (1.0 - brightness) / (brightness * distance);
    match curve {
        1 => [1.0, k, 0.0],
        2 => [1.0, 0.5 * k, 0.5 * k / distance],
        3 => [1.0, 0.0, k / distance],
        _ => [1.0, 0.0, 0.0],
    }
}

/// `GXInitLightSpot`: the angle factors of a cone of `cutoff` degrees; curve 1 flat, 2 cosine,
/// 3 cosine squared, 4 sharp, 5 and 6 rings, else none.
fn angle_factors(cutoff: f32, curve: u32) -> [f32; 3] {
    if cutoff.is_nan() || cutoff <= 0.0 || cutoff > 90.0 {
        return [1.0, 0.0, 0.0];
    }
    let c = cutoff.to_radians().cos();
    let (e, e2) = (1.0 - c, (1.0 - c) * (1.0 - c));
    match curve {
        1 => [-1000.0 * c, 1000.0, 0.0],
        2 => [-c / e, 1.0 / e, 0.0],
        3 => [0.0, -c / e, 1.0 / e],
        4 => [c * (c - 2.0) / e2, 2.0 / e2, -1.0 / e2],
        5 => [-4.0 * c / e2, 4.0 * (1.0 + c) / e2, -4.0 / e2],
        6 => [1.0 - 2.0 * c * c / e2, 4.0 * c / e2, -2.0 / e2],
        _ => [1.0, 0.0, 0.0],
    }
}

impl Light {
    /// Whether it lights anything (an ambient light always counts: HSD takes the first one).
    pub fn lights(&self) -> bool {
        self.flags & lflag::HIDDEN == 0
            && (self.kind == LightKind::Ambient || self.flags & (lflag::DIFFUSE | lflag::SPECULAR) != 0)
    }

    /// GX's angle and distance factors.
    pub fn factors(&self) -> ([f32; 3], [f32; 3]) {
        match self.fade {
            Fade::None => ([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            Fade::Raw { angle, dist } => (angle, dist),
            Fade::Curve {
                brightness,
                distance,
                curve,
                cone,
            } => (
                cone.map_or([1.0, 0.0, 0.0], |(c, f)| angle_factors(c, f)),
                dist_factors(brightness, distance, curve),
            ),
        }
    }

    /// The way it shines (from its position to its interest, the origin when it has none).
    pub fn direction(&self) -> [f32; 3] {
        let to = Vec3::from_array(self.interest.unwrap_or_default());
        (to - Vec3::from_array(self.position))
            .normalize_or(Vec3::NEG_Y)
            .to_array()
    }
}

fn wobj(a: &Archive, at: Option<u32>) -> Result<Option<[f32; 3]>> {
    match at {
        Some(p) => {
            a.bytes(p, WOBJ_SIZE)?;
            let v = a.vec3(p + 4)?;
            Ok(v.iter().all(|c| c.is_finite()).then_some(v))
        }
        None => Ok(None),
    }
}

/// Read one light description (an LObj desc) at `o`.
pub fn load_light(a: &Archive, o: u32) -> Result<Light> {
    a.bytes(o, LOBJ_SIZE)?;
    let flags = a.u16(o + 0x08)?;
    let attn_flags = a.u16(o + 0x0a)?;
    let kind = match flags & lflag::KIND_MASK {
        lflag::AMBIENT => LightKind::Ambient,
        lflag::INFINITE => LightKind::Infinite,
        lflag::POINT => LightKind::Point,
        _ => LightKind::Spot,
    };
    let u = a.ptr(o + 0x18)?;
    let floats = |p: u32, n: u32| -> Result<Vec<f32>> { (0..n).map(|i| a.f32(p + i * 4)).collect() };
    let curve = |p: u32, cone| -> Result<Fade> {
        Ok(Fade::Curve {
            brightness: a.f32(p)?,
            distance: a.f32(p.saturating_add(4))?,
            curve: a.u32(p.saturating_add(8))?,
            cone,
        })
    };
    let fade = match (kind, u) {
        (LightKind::Point, Some(p)) if attn_flags & 1 != 0 => {
            let k = floats(p.saturating_add(12), 3)?;
            Fade::Raw {
                angle: [1.0, 0.0, 0.0],
                dist: [k[0], k[1], k[2]],
            }
        }
        (LightKind::Point, Some(p)) => curve(p, None)?,
        (LightKind::Spot, Some(p)) if attn_flags != 0 => {
            let k = floats(p, 6)?;
            Fade::Raw {
                angle: [k[0], k[1], k[2]],
                dist: [k[3], k[4], k[5]],
            }
        }
        (LightKind::Spot, Some(p)) => {
            let cone = (a.f32(p)?, a.u32(p.saturating_add(4))?);
            curve(p.saturating_add(8), Some(cone))?
        }
        _ => Fade::None,
    };
    let finite = match fade {
        Fade::None => true,
        Fade::Raw { angle, dist } => angle.iter().chain(&dist).all(|v| v.is_finite()),
        Fade::Curve {
            brightness, distance, ..
        } => brightness.is_finite() && distance.is_finite(),
    };
    let fade = if finite { fade } else { Fade::None };
    Ok(Light {
        kind,
        flags,
        color: a.rgba(o + 0x0c)?,
        position: if kind == LightKind::Ambient {
            [0.0; 3]
        } else {
            wobj(a, a.ptr(o + 0x10)?)?.unwrap_or([0.0, 1.0, 0.0])
        },
        interest: if kind == LightKind::Spot {
            wobj(a, a.ptr(o + 0x14)?)?
        } else {
            None
        },
        fade,
    })
}

/// Light track types (HSD's `HSD_A_L_*`).
mod ltrack {
    /// (a position's) a share of the way along a curve
    pub const PATH: u8 = 4;
    pub const COLOR_R: u8 = 9;
    pub const COLOR_B: u8 = 11;
    pub const HIDDEN: u8 = 12;
    pub const COLOR_A: u8 = 22;
}

/// A light and how it changes over time.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatedLight {
    pub light: Light,
    /// Its colours and visibility.
    look: Option<AObj>,
    position: Option<AObj>,
    /// The curve its position animation moves it along, if it does, and where its joint puts it.
    path: Option<(Spline, Mat4)>,
    interest: Option<AObj>,
    /// The offset of its first animation (what a stage's table of looping ones names).
    pub anim: Option<u32>,
    /// Its animations start over at their ends.
    pub looping: bool,
    /// The stage's scale: its places are in the stage's units, those of its animations aren't.
    pub scale: f32,
}

impl AnimatedLight {
    /// The light `t` frames into its animations.
    pub fn at(&self, t: f32) -> Light {
        let mut l = self.light;
        // the game scales the places once; those the animation sets afterwards stay as they are
        // (its code for that, `Ground_801C445C`, only ever looks at the first light)
        l.position = l.position.map(|v| v * self.scale);
        l.interest = l.interest.map(|p| p.map(|v| v * self.scale));
        let place = |a: &Option<AObj>, to: &mut [f32; 3]| {
            if let Some(a) = a {
                for (kind, v) in a.values(a.clock(t, self.looping)) {
                    if (5..8).contains(&kind) {
                        to[usize::from(kind - 5)] = v;
                    } else if kind == ltrack::PATH
                        && let Some((s, joint)) = &self.path
                        && let Some(p) = spline_point(s, v)
                    {
                        *to = joint.transform_point3(p).to_array();
                    }
                }
            }
        };
        place(&self.position, &mut l.position);
        if let Some(to) = &mut l.interest {
            place(&self.interest, to);
        }
        if let Some(a) = &self.look {
            for (kind, v) in a.values(a.clock(t, self.looping)) {
                match kind {
                    ltrack::COLOR_R..=ltrack::COLOR_B => {
                        l.color[usize::from(kind - ltrack::COLOR_R)] = v.clamp(0.0, 1.0);
                    }
                    ltrack::COLOR_A => l.color[3] = v.clamp(0.0, 1.0),
                    ltrack::HIDDEN if v < 0.5 => l.flags &= !lflag::HIDDEN,
                    ltrack::HIDDEN => l.flags |= lflag::HIDDEN,
                    _ => {}
                }
            }
        }
        l
    }
}

/// The curve that is the content of the joint at `joint`, and that joint's matrix.
fn load_path(a: &Archive, joint: u32) -> Result<Option<(Spline, Mat4)>> {
    a.bytes(joint, 0x40)?;
    let Some(content) = a.ptr(joint + 0x10)? else {
        return Ok(None);
    };
    let place = Srt {
        rot: a.vec3(joint + 0x14)?,
        scale: a.vec3(joint + 0x20)?,
        trans: a.vec3(joint + 0x2c)?,
    };
    Ok(Some((load_spline(a, content)?, srt_matrix(&place))))
}

/// A light list (a null-ended array of `{LObj desc *, animations **}`), at most 16 lights, with
/// each light description's offset. An animation that doesn't read leaves its light still.
pub fn load_lights(a: &Archive, list: Option<u32>) -> Result<Vec<(u32, AnimatedLight)>> {
    let mut out = Vec::new();
    for entry in pointer_array(a, list)?.into_iter().take(16) {
        a.bytes(entry, 8)?;
        if let Some(desc) = a.ptr(entry)? {
            let anim = pointer_array(a, a.ptr(entry + 4)?)?.first().copied();
            let aobj = |at: u32| a.ptr(at).ok().flatten().and_then(|o| load_aobj(a, o).ok());
            let of = |o: u32| anim.and_then(|n| n.checked_add(o));
            let place = |o: u32| {
                let w = of(o).and_then(|at| a.ptr(at).ok().flatten())?;
                aobj(w)
            };
            let position = place(8);
            let light = AnimatedLight {
                light: load_light(a, desc)?,
                path: position
                    .as_ref()
                    .and_then(|p: &AObj| load_path(a, p.object?).ok()?),
                look: of(4).and_then(aobj),
                position,
                interest: place(12),
                anim,
                looping: false,
                scale: 1.0,
            };
            out.push((desc, light));
        }
    }
    Ok(out)
}

/// A fog description.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    /// GX fog type (2 perspective linear, 4/5 exponential, 6/7 reverse exponential; 0 none).
    pub kind: u32,
    pub start: f32,
    pub end: f32,
    pub color: [f32; 4],
}

pub fn load_fog(a: &Archive, o: u32) -> Result<Option<Fog>> {
    a.bytes(o, FOG_SIZE)?;
    let fog = Fog {
        kind: a.u32(o)?,
        start: a.f32(o + 8)?,
        end: a.f32(o + 0x0c)?,
        color: a.rgba(o + 0x10)?,
    };
    Ok((fog.kind != 0 && fog.start.is_finite() && fog.end.is_finite()).then_some(fog))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::{Builder, fuzz};

    fn lights() -> (Builder, u32) {
        let mut b = Builder::default();
        let list = b.alloc(12);
        let put = |b: &mut Builder, slot: u32, flags: u16, color: [u8; 4]| {
            let entry = b.alloc(8);
            let desc = b.alloc(LOBJ_SIZE);
            b.put_u16(desc + 8, flags);
            b.put_bytes(desc + 0x0c, &color);
            let w = b.alloc(WOBJ_SIZE);
            b.put_f32(w + 4, 1.0);
            b.put_f32(w + 8, 2.0);
            b.put_f32(w + 12, 3.0);
            b.put_ptr(desc + 0x10, w);
            if flags & lflag::KIND_MASK == lflag::POINT {
                let p = b.alloc(12);
                b.put_f32(p, 0.5);
                b.put_f32(p + 4, 100.0);
                b.put_ptr(desc + 0x18, p);
            }
            b.put_ptr(entry, desc);
            b.put_ptr(slot, entry);
        };
        put(&mut b, list, lflag::AMBIENT, [10, 20, 30, 255]);
        put(
            &mut b,
            list + 4,
            lflag::INFINITE | lflag::DIFFUSE,
            [255, 255, 255, 255],
        );
        put(
            &mut b,
            list + 8,
            lflag::POINT | lflag::DIFFUSE | lflag::HIDDEN,
            [255, 0, 0, 255],
        );
        b.public("lights", list);
        (b, list)
    }

    #[test]
    fn reads_lights() {
        let (b, list) = lights();
        let a = Archive::parse(&b.build()).unwrap();
        let l = load_lights(&a, Some(list)).unwrap();
        let l: Vec<Light> = l.iter().map(|(_, l)| l.at(5.0)).collect();
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].kind, LightKind::Ambient);
        assert!((l[0].color[1] - 20.0 / 255.0).abs() < 1e-6);
        assert_eq!(l[1].kind, LightKind::Infinite);
        assert_eq!(l[1].position, [1.0, 2.0, 3.0]);
        assert!(l[1].lights());
        assert!(!l[2].lights());
    }

    #[test]
    fn a_light_fades_to_its_brightness_at_its_distance() {
        for curve in 1..=3 {
            let [k0, k1, k2] = dist_factors(0.5, 100.0, curve);
            let at = |d: f32| 1.0 / (k0 + k1 * d + k2 * d * d);
            assert_eq!(at(0.0), 1.0);
            assert!((at(100.0) - 0.5).abs() < 1e-5, "curve {curve}");
        }
        assert_eq!(dist_factors(0.5, 100.0, 0), [1.0, 0.0, 0.0]);
        // the cone's curves are 1 in the middle (the rings aside) and 0 at the edge
        for curve in [2, 3, 4] {
            let [a0, a1, a2] = angle_factors(60.0, curve);
            let at = |c: f32| a0 + a1 * c + a2 * c * c;
            assert!((at(1.0) - 1.0).abs() < 1e-4, "curve {curve}");
            assert!(at(0.5).abs() < 1e-4, "curve {curve}");
        }
    }

    #[test]
    fn lights_change_over_time() {
        use crate::anim::{Key, Op, Track};
        let track = |kind, v| Track {
            kind,
            start: 0.0,
            keys: vec![Key {
                frame: 0.0,
                value: v,
                tan: 0.0,
                op: Op::Constant,
            }],
        };
        let aobj = |tracks| {
            Some(AObj {
                flags: 0,
                end: 10.0,
                tracks,
                object: None,
            })
        };
        let (b, list) = lights();
        let a = Archive::parse(&b.build()).unwrap();
        let mut l = load_lights(&a, Some(list)).unwrap().remove(1).1;
        l.look = aobj(vec![track(ltrack::COLOR_R + 1, 0.25), track(ltrack::HIDDEN, 1.0)]);
        l.position = aobj(vec![track(6, 9.0)]);
        let at = l.at(3.0);
        assert_eq!(at.color, [1.0, 0.25, 1.0, 1.0]);
        assert_eq!(at.position, [1.0, 9.0, 3.0]);
        assert!(!at.lights());
    }

    #[test]
    fn reads_fog() {
        let mut b = Builder::default();
        let f = b.alloc(0x18);
        b.put_u32(f, 2);
        b.put_f32(f + 8, 100.0);
        b.put_f32(f + 12, 500.0);
        b.put_bytes(f + 0x10, &[255, 0, 0, 255]);
        let a = Archive::parse(&b.build()).unwrap();
        let fog = load_fog(&a, f).unwrap().unwrap();
        assert_eq!((fog.kind, fog.start, fog.end), (2, 100.0, 500.0));
        assert!(load_fog(&a, f + 0x10).is_err());
    }

    #[test]
    fn damaged_lights_never_panic() {
        let (b, _) = lights();
        fuzz(&b, |a| {
            for (_, o) in &a.publics {
                let _ = load_lights(a, Some(*o));
                let _ = load_fog(a, *o);
            }
        });
    }
}
