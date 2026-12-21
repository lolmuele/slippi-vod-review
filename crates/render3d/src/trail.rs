//! Sword trails: the fading ribbon a sword leaves while an attack's script turns its trail on
//! (`crate::script::Event::SwordTrail`).
//!
//! The trail's look comes from the fighter's own data file: an after-image description in the
//! special attributes (`SBM_FighterData` +0x04), laid out as HSDLib's `SBM_AfterImageDesc` (MIT):
//! how far up the blade the ribbon starts and ends, the alpha at its head and tail, the inner and
//! outer colours, the sword's joint and the blade's bottom and top along it. HSDLib places it at
//! +0x78 for Marth (`SBM_ftDataMars`); for Roy (+0x78), Link and Young Link (+0x64) we found the
//! same layout at those offsets in their own files. The ribbon is built as HSDLib's
//! `AfterImageRenderer` builds it (keys from oldest to newest, steps of 5 degrees between keys
//! that turn); how many frames it keeps and which way the blade points along its joint were
//! matched by eye to the game in Dolphin.

use crate::hsd::archive::Archive;
use crate::particles::Sprite;
use crate::particles::draw::Blend;
use glam::{Mat4, Vec3};

/// A fighter's sword-trail description (`SBM_AfterImageDesc`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrailDesc {
    /// Where along the blade (0 bottom, 1 top) the ribbon's tail reaches, at its bottom and top
    /// edges (`x0`, `x4`).
    pub tail_bottom: f32,
    pub tail_top: f32,
    pub alpha_head: u8,
    pub alpha_tail: u8,
    /// The colour at the ribbon's bottom (inner) and top (outer) edge.
    pub inner: [u8; 3],
    pub outer: [u8; 3],
    /// The sword's joint (preorder index).
    pub bone: usize,
    /// The blade along the joint's x axis (world units before the model's scale).
    pub bottom: f32,
    pub top: f32,
}

/// Where the description is in the special attributes, by fighter code.
fn offset(code: &str) -> Option<u32> {
    match code {
        "Ms" | "Fe" => Some(0x78),
        "Lk" | "Cl" => Some(0x64),
        _ => None,
    }
}

impl TrailDesc {
    /// The description in fighter `code`'s data file (`root`: its `ftData` root), `None` for
    /// fighters without a sword trail or when it doesn't read or makes no sense.
    pub fn read(a: &Archive, root: u32, code: &str) -> Option<TrailDesc> {
        let at = a.ptr(root.checked_add(4)?).ok()?? + offset(code)?;
        let b = a.bytes(at, 0x20).ok()?;
        let f = |o: usize| f32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let d = TrailDesc {
            tail_bottom: f(0),
            tail_top: f(4),
            alpha_head: b[8],
            alpha_tail: b[9],
            inner: [b[0x0a], b[0x0b], b[0x0c]],
            outer: [b[0x0e], b[0x0f], b[0x10]],
            bone: usize::try_from(u32::from_be_bytes([b[0x14], b[0x15], b[0x16], b[0x17]])).ok()?,
            bottom: f(0x18),
            top: f(0x1c),
        };
        let sane = [d.tail_bottom, d.tail_top, d.bottom, d.top]
            .iter()
            .all(|v| v.is_finite() && v.abs() < 1000.0);
        (sane && d.top > d.bottom && d.bone < 1024).then_some(d)
    }
}

/// The sword on one frame: the joint's position and the blade's direction (unit).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub pos: Vec3,
    pub dir: Vec3,
}

impl Key {
    /// The key of a joint's world matrix: its origin and its x axis (scaled by the model's
    /// scale, which `scale` gives back so lengths along the blade stay in the file's units).
    pub fn of_joint(m: &Mat4) -> Option<(Key, f32)> {
        let x = m.x_axis.truncate();
        let scale = x.length();
        let k = Key {
            pos: m.w_axis.truncate(),
            dir: x / scale,
        };
        (scale > 1e-6 && k.pos.is_finite() && k.dir.is_finite()).then_some((k, scale))
    }
}

/// How many frames of the sword's path the ribbon spans (by eye against Dolphin).
pub const TRAIL_FRAMES: usize = 5;

/// One edge pair of the ribbon: bottom and top point, colours with alpha.
type Rung = (Vec3, Vec3, [u8; 4], [u8; 4]);

/// The ribbon over `keys` (oldest first; `scale` is the model's), as HSDLib builds it.
pub fn ribbon(keys: &[Key], d: &TrailDesc, scale: f32) -> Vec<Rung> {
    let n = keys.len();
    if n < 2 {
        return Vec::new();
    }
    let (bottom, top) = (d.bottom * scale, d.top * scale);
    // where the tail's edges reach, and how far they move to reach the head's
    let tail_bot = d.tail_bottom * (top - bottom) + bottom;
    let tail_top = d.tail_top * (top - bottom) + bottom;
    let (grow_bot, grow_top) = (bottom - tail_bot, top - tail_top);
    // the share of the path still ahead of each key, from the blade tip's path length
    let tips: Vec<Vec3> = keys.iter().map(|k| k.pos + k.dir * top).collect();
    let mut along = vec![0.0f32; n];
    for i in (0..n - 1).rev() {
        along[i] = along[i + 1] + tips[i].distance(tips[i + 1]);
    }
    let total = along[0].max(1e-6);
    let range = f32::from(d.alpha_head.saturating_sub(d.alpha_tail));
    let rung = |pos: Vec3, dir: Vec3, share: f32| -> Rung {
        let a = (share * range + f32::from(d.alpha_tail)).clamp(0.0, 255.0) as u8;
        (
            pos + dir * (share * grow_bot + tail_bot),
            pos + dir * (share * grow_top + tail_top),
            [d.inner[0], d.inner[1], d.inner[2], a],
            [d.outer[0], d.outer[1], d.outer[2], a],
        )
    };
    let mut out = Vec::new();
    // newest to oldest, as HSDLib draws them
    for i in (0..n).rev() {
        let share = 1.0 - along[i] / total;
        out.push(rung(keys[i].pos, keys[i].dir, share));
        if i == 0 {
            break;
        }
        let (k, next) = (keys[i], keys[i - 1]);
        let next_share = 1.0 - along[i - 1] / total;
        let angle = k.dir.angle_between(next.dir);
        let steps = (angle / 5f32.to_radians()).floor() as usize;
        let axis = k.dir.cross(next.dir).normalize_or_zero();
        if steps >= 2 && axis != Vec3::ZERO && angle.is_finite() {
            for s in 1..steps {
                let t = s as f32 / steps as f32;
                let dir = glam::Quat::from_axis_angle(axis, angle * t) * k.dir;
                let pos = k.pos.lerp(next.pos, t);
                out.push(rung(pos, dir, share + (next_share - share) * t));
            }
        }
    }
    out
}

/// The ribbon as quads for the particle renderer (alpha-blended, depth-tested, untextured).
pub fn sprites(rungs: &[Rung]) -> Vec<Sprite> {
    rungs
        .windows(2)
        .map(|w| {
            let ((b0, t0, ci0, co0), (b1, t1, ci1, co1)) = (w[0], w[1]);
            Sprite {
                corners: [b0, t0, t1, b1],
                uv: [[0.0, 0.0]; 4],
                alpha: [1.0; 4],
                prim: [255; 4],
                env: [255; 4],
                prim_env: false,
                image: None,
                blend: Blend::Alpha,
                alpha_test: (0, [7, 7], [0, 0]),
                edge: false,
                nearest: false,
                mirror: [false; 2],
                order: Default::default(),
                corner_prim: Some([ci0, co0, co1, ci1]),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc() -> TrailDesc {
        TrailDesc {
            tail_bottom: 0.2,
            tail_top: 1.0,
            alpha_head: 255,
            alpha_tail: 0,
            inner: [0, 255, 255],
            outer: [255, 255, 255],
            bone: 3,
            bottom: 2.0,
            top: 10.0,
        }
    }

    #[test]
    fn the_ribbon_fades_from_head_to_tail_and_arcs_between_keys() {
        // the blade sweeps a quarter turn over three frames
        let keys: Vec<Key> = [0.0f32, 45.0, 90.0]
            .iter()
            .map(|a| {
                let r = a.to_radians();
                Key {
                    pos: Vec3::ZERO,
                    dir: Vec3::new(r.cos(), r.sin(), 0.0),
                }
            })
            .collect();
        let r = ribbon(&keys, &desc(), 1.0);
        // 45 degrees a gap: more rungs than keys
        assert!(r.len() > 3, "{}", r.len());
        // head first: full alpha at the full blade; the tail transparent and shorter at the bottom
        let (b, t, ci, co) = r[0];
        assert_eq!((ci[3], co[3]), (255, 255));
        assert!((b.length() - 2.0).abs() < 1e-4 && (t.length() - 10.0).abs() < 1e-4);
        let (b, t, ci, _) = *r.last().unwrap();
        assert_eq!(ci[3], 0);
        assert!(
            (b.length() - 3.6).abs() < 1e-3 && (t.length() - 10.0).abs() < 1e-4,
            "{b} {t}"
        );
        // every rung's points are along its blade
        for (b, t, ..) in &r {
            assert!(b.normalize().dot(t.normalize()) > 0.999);
        }
        assert_eq!(sprites(&r).len(), r.len() - 1);
        assert!(ribbon(&keys[..1], &desc(), 1.0).is_empty());
    }

    #[test]
    fn a_joint_gives_its_x_axis_and_scale() {
        let m = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0)) * Mat4::from_scale(Vec3::splat(2.0));
        let (k, s) = Key::of_joint(&m).unwrap();
        assert_eq!((k.pos, k.dir, s), (Vec3::new(1.0, 2.0, 3.0), Vec3::X, 2.0));
        assert!(Key::of_joint(&Mat4::ZERO).is_none());
    }

    #[test]
    fn only_sword_fighters_have_one_and_garbage_is_none() {
        let a = Archive::parse(&[0u8; 64]);
        if let Ok(a) = a {
            assert!(TrailDesc::read(&a, 0, "Ms").is_none());
            assert!(TrailDesc::read(&a, 0, "Fx").is_none());
        }
        assert!(offset("Fx").is_none() && offset("Fe") == Some(0x78));
    }
}
