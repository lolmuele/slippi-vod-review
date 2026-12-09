//! HSD lights (LObj descriptions) and fog descriptions, as stage parts keep them.
//!
//! Layouts from HSDLib (MIT, Ploaj: `HSD_Light`, `HSD_LOBJ`, `HSD_WOBJ`, `HSD_LightPoint`,
//! `HSD_LightSpot`, `HSD_LightAttn`, `HSD_FogDesc`). Light animations are not read (no legal stage
//! needs them for a plausible picture). Every read is bounds-checked.

use super::aobj::pointer_array;
use super::archive::{Archive, Result};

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
    /// GX attenuation `a0, a1, a2, k0, k1, k2`, when the file gives it raw; else derived from a
    /// point or spot light's reference brightness and distance (see [`Light::attenuation`]).
    pub raw: Option<[f32; 6]>,
    /// A point or spot light's reference brightness and distance.
    pub reference: Option<(f32, f32)>,
}

impl Light {
    /// Whether it lights anything (not hidden, lights the diffuse channel or is the ambient).
    pub fn lights(&self) -> bool {
        self.flags & lflag::HIDDEN == 0
            && (self.kind == LightKind::Ambient || self.flags & (lflag::DIFFUSE | lflag::SPECULAR) != 0)
    }

    /// Distance attenuation `k0, k1, k2` (`1 / (k0 + k1 d + k2 d²)`): the raw values, or a
    /// gentle falloff that keeps the light at full strength at its reference distance (a
    /// simplification of GX's `GXInitLightDistAttn`), or none.
    pub fn attenuation(&self) -> [f32; 3] {
        if let Some(r) = self.raw {
            return [r[3], r[4], r[5]];
        }
        match self.reference {
            Some((bright, dist)) if dist > 0.0 && bright > 0.0 && bright < 1.0 => {
                // half-way between none and GX's "medium" curve: 1 at 0, `bright` at `dist`
                let k1 = (1.0 - bright) / (bright * dist);
                [1.0, k1, 0.0]
            }
            _ => [1.0, 0.0, 0.0],
        }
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
    let (mut raw, mut reference) = (None, None);
    match (kind, u) {
        (LightKind::Point, Some(p)) => {
            if attn_flags & 1 != 0 {
                let k = floats(p.saturating_add(12), 3)?;
                raw = Some([1.0, 0.0, 0.0, k[0], k[1], k[2]]);
            } else {
                reference = Some((a.f32(p)?, a.f32(p + 4)?));
            }
        }
        (LightKind::Spot, Some(p)) => {
            if attn_flags != 0 {
                let k = floats(p, 6)?;
                raw = Some([k[0], k[1], k[2], k[3], k[4], k[5]]);
            } else {
                reference = Some((a.f32(p.saturating_add(8))?, a.f32(p.saturating_add(12))?));
            }
        }
        _ => {}
    }
    let raw = raw.filter(|r| r.iter().all(|v| v.is_finite()));
    let reference = reference.filter(|(b, d)| b.is_finite() && d.is_finite());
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
        raw,
        reference,
    })
}

/// A light list (a null-ended array of `{LObj desc *, animations **}`), at most 16 lights.
pub fn load_lights(a: &Archive, list: Option<u32>) -> Result<Vec<Light>> {
    let mut out = Vec::new();
    for entry in pointer_array(a, list)?.into_iter().take(16) {
        a.bytes(entry, 8)?;
        if let Some(desc) = a.ptr(entry)? {
            out.push(load_light(a, desc)?);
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
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].kind, LightKind::Ambient);
        assert!((l[0].color[1] - 20.0 / 255.0).abs() < 1e-6);
        assert_eq!(l[1].kind, LightKind::Infinite);
        assert_eq!(l[1].position, [1.0, 2.0, 3.0]);
        assert!(l[1].lights());
        assert_eq!(l[2].reference, Some((0.5, 100.0)));
        assert!(!l[2].lights());
        // full strength at 0, the reference brightness at the reference distance
        let [k0, k1, k2] = l[2].attenuation();
        assert!((1.0 / (k0 + k1 * 100.0 + k2 * 10000.0) - 0.5).abs() < 1e-5);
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
