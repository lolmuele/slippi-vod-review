//! Stage events (replays from Slippi 3.18 on): Fountain of Dreams' platform heights (`0x3F`),
//! Dream Land's Whispy blowing (`0x40`) and Pokémon Stadium's transformations (`0x41`), as the
//! Slippi replay spec describes them. Older replays have none of them: every list is empty.
//!
//! The events are read from peppi's columns, row by row in frame order (rolled-back frames
//! skipped, see [`Replay::row`]); nothing here can panic on a damaged file.

use crate::Replay;
use svr_core::Frame;

/// A Fountain of Dreams side platform moving.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FodPlatform {
    pub frame: Frame,
    /// 0 the right platform, 1 the left.
    pub platform: u8,
    /// Its new height (the event's value; the stage's scale not applied).
    pub height: f32,
}

/// Whispy (Dream Land) starting or stopping to blow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Whispy {
    pub frame: Frame,
    /// 0 none, 1 left, 2 right.
    pub direction: u8,
}

/// A Pokémon Stadium transformation event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StadiumTransformation {
    pub frame: Frame,
    /// The transformation's step (2 initial, 3 ..., per the spec: 2..=6).
    pub event: u16,
    /// Which transformation (3 fire, 4 grass, 5 normal, 6 rock, 9 water).
    pub kind: u16,
}

/// Every stage event of a replay, in frame order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StageEvents {
    pub fod_platforms: Vec<FodPlatform>,
    pub whispy: Vec<Whispy>,
    pub stadium: Vec<StadiumTransformation>,
}

/// The index range of `row`'s events in an offsets column (empty when it doesn't fit).
fn range(offsets: Option<&[i32]>, row: usize) -> std::ops::Range<usize> {
    let Some(o) = offsets else { return 0..0 };
    match (o.get(row), o.get(row.wrapping_add(1))) {
        (Some(&a), Some(&b)) if a >= 0 && b >= a => a as usize..b as usize,
        _ => 0..0,
    }
}

impl StageEvents {
    /// Read them from a replay.
    pub fn read(r: &Replay) -> StageEvents {
        let mut out = StageEvents::default();
        let (Some(first), Some(last)) = (r.first_frame(), r.last_frame()) else {
            return out;
        };
        let f = &r.frames;
        for frame in first..=last {
            let Some(row) = r.row(frame) else { continue };
            if let Some(c) = &f.fod_platform {
                for i in range(f.fod_platform_offset.as_ref().map(|o| &o.buffer()[..]), row) {
                    if let (Some(&platform), Some(&height)) =
                        (c.platform.values().get(i), c.height.values().get(i))
                    {
                        out.fod_platforms.push(FodPlatform {
                            frame,
                            platform,
                            height,
                        });
                    }
                }
            }
            if let Some(c) = &f.dreamland_whispy {
                for i in range(f.dreamland_whispy_offset.as_ref().map(|o| &o.buffer()[..]), row) {
                    if let Some(&direction) = c.direction.values().get(i) {
                        out.whispy.push(Whispy { frame, direction });
                    }
                }
            }
            if let Some(c) = &f.stadium_transformation {
                for i in range(
                    f.stadium_transformation_offset.as_ref().map(|o| &o.buffer()[..]),
                    row,
                ) {
                    if let (Some(&event), Some(&kind)) = (c.event.values().get(i), c.r#type.values().get(i)) {
                        out.stadium.push(StadiumTransformation { frame, event, kind });
                    }
                }
            }
        }
        out
    }

    /// The latest height of FoD platform `platform` (0 right, 1 left) at `frame`, if one was
    /// recorded by then.
    pub fn fod_height(&self, platform: u8, frame: Frame) -> Option<f32> {
        self.fod_platforms
            .iter()
            .take_while(|e| e.frame <= frame)
            .filter(|e| e.platform == platform)
            .last()
            .map(|e| e.height)
    }

    /// Whispy's latest event at `frame`.
    pub fn whispy_at(&self, frame: Frame) -> Option<Whispy> {
        self.whispy
            .iter()
            .take_while(|e| e.frame <= frame)
            .last()
            .copied()
    }

    /// Pokémon Stadium's latest transformation event at `frame`.
    pub fn stadium_at(&self, frame: Frame) -> Option<StadiumTransformation> {
        self.stadium
            .iter()
            .take_while(|e| e.frame <= frame)
            .last()
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> Replay {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name);
        crate::read_frames(&p).unwrap()
    }

    #[test]
    fn fod_platform_events() {
        let e = StageEvents::read(&fixture("lras-fod-fox-puff-v3.19.0.slp"));
        assert!(!e.fod_platforms.is_empty());
        assert!(e.whispy.is_empty() && e.stadium.is_empty());
        // frames in order, platforms 0 or 1, plausible heights
        assert!(e.fod_platforms.windows(2).all(|w| w[0].frame <= w[1].frame));
        assert!(
            e.fod_platforms
                .iter()
                .all(|p| p.platform <= 1 && (0.0..100.0).contains(&p.height))
        );
        // the first move is the left platform at frame 745 (the 2D view's fixture test agrees)
        let first = e.fod_platforms[0];
        assert_eq!((first.frame, first.platform), (745, 1));
        assert_eq!(e.fod_height(1, 744), None);
        assert_eq!(e.fod_height(1, 745), Some(first.height));
    }

    #[test]
    fn whispy_and_stadium_events() {
        let dl = StageEvents::read(&fixture("timeout-dl-puff-ditto-v3.19.1.slp"));
        assert!(!dl.whispy.is_empty());
        assert!(dl.whispy.iter().all(|w| w.direction <= 2));
        assert!(dl.fod_platforms.is_empty() && dl.stadium.is_empty());
        let w = dl.whispy[0];
        assert_eq!(dl.whispy_at(w.frame), Some(w));
        assert_eq!(dl.whispy_at(w.frame - 1), None);
        // (this 42-second game ends before the first transformation)
        let ps = StageEvents::read(&fixture("ko-ps-roy-puff-v3.19.1.slp"));
        assert!(ps.stadium.iter().all(|s| (2..=6).contains(&s.event)));
        assert!(ps.whispy.is_empty() && ps.fod_platforms.is_empty());
    }

    #[test]
    fn older_or_other_replays_have_none() {
        let e = StageEvents::read(&fixture("ko-fd-puff-falcon-v3.20.slp"));
        assert_eq!(e, StageEvents::default());
    }

    #[test]
    fn offsets_that_dont_fit_are_empty() {
        assert_eq!(range(None, 0), 0..0);
        assert_eq!(range(Some(&[0, 2, 1]), 1), 0..0);
        assert_eq!(range(Some(&[0, 2]), 1), 0..0);
        assert_eq!(range(Some(&[-1, 2]), 0), 0..0);
        assert_eq!(range(Some(&[0, 2]), usize::MAX), 0..0);
        assert_eq!(range(Some(&[1, 3]), 0), 1..3);
    }
}
