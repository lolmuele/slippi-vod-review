//! Pokémon Stadium's transformations: which fields are up at a frame and where, from the replay's
//! `0x41` events (Slippi spec: event 2 starts one, 3 shows it on the big screen, 4 lowers the old
//! field, 5 raises the new one, 6 finishes; type 3 fire, 4 grass, 5 normal, 6 rock, 9 water).
//!
//! Each transformation's field is its own file on the disc (`GrPs1.dat` .. `GrPs4.dat`, matched
//! to the types by looking at them and at the game in Dolphin); the normal field is part of
//! `GrPs.dat`.
//!
//! How a field moves was measured from replays: fighters standing still on a field ride its
//! ground, so their recorded heights trace it (see plan.md's decision log, 6.6 stage polish).
//! A field moves as a whole, squashed towards `y = 0` and lifted: a point at height `h` is at
//! `scale × h + lift`.
//! - Lowering (from event 4): `scale` goes from 1 down to 0.05 in 120 frames, evenly.
//! - Raising (from event 5): `scale` goes from 0.05 up to 1 in 120 frames, evenly; `lift` starts
//!   at -10 and goes up to 0 in the first 60 frames, evenly.
//!
//! The old field stays (lowered) while the new one rises, sinks out of the way in the second half
//! of that, and goes when event 6 is recorded.
//!
//! The big screen (the display part, `map_head` part 1) has layers on top of each other at one
//! place: joint 2 shows what the game draws at run time (text, or a copy of the picture around a
//! fighter), joints 3 to 9 pictures. The game (`grpstadium.c` in the decompilation) shows one
//! layer at a time (see [`crate::big_screen`]); from event 3 it is the type's picture for
//! [`ANNOUNCE_FRAMES`].

use std::ops::Range;

use crate::stage_scene::FIRST_FRAME;

/// The normal field's type.
pub const NORMAL: u16 = 5;

/// The file holding a transformation's field, by event type.
pub fn form_file(kind: u16) -> Option<&'static str> {
    Some(match kind {
        3 => "GrPs1.dat",
        4 => "GrPs2.dat",
        9 => "GrPs3.dat",
        6 => "GrPs4.dat",
        _ => return None,
    })
}

/// The field a group of the stage's floors comes up with (`None`: with the normal one, or part of
/// what stays; those have only ordinary floors).
pub fn field_of(group: u32) -> Option<u16> {
    Some(match group {
        1 | 2 => 3,
        3 => 4,
        5 => 6,
        7 => 9,
        _ => return None,
    })
}

/// A recorded transformation event: `(frame, event, type)`.
pub type Event = (i32, u16, u16);

/// A field that's shown and where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    /// Its type (see [`NORMAL`]).
    pub kind: u16,
    /// Its heights are multiplied by this (1 in place) ...
    pub scale: f32,
    /// ... and then moved up by this (0 in place).
    pub lift: f32,
    /// The frame it was made on: its animations run from there.
    pub born: i32,
}

impl Field {
    fn up(kind: u16, born: i32) -> Field {
        Field {
            kind,
            scale: 1.0,
            lift: 0.0,
            born,
        }
    }

    /// Where height `y` of this field is drawn.
    pub fn place(&self, y: f32) -> f32 {
        self.scale * y + self.lift
    }
}

/// The fields shown at a frame: the one that's up (or rising), and the old one while it's
/// lowered under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fields {
    pub up: Field,
    pub old: Option<Field>,
}

impl Default for Fields {
    fn default() -> Fields {
        Fields {
            up: Field::up(NORMAL, FIRST_FRAME),
            old: None,
        }
    }
}

impl Fields {
    /// The field of type `kind`, if it's shown.
    pub fn get(&self, kind: u16) -> Option<Field> {
        if self.up.kind == kind {
            Some(self.up)
        } else {
            self.old.filter(|o| o.kind == kind)
        }
    }
}

/// Frames a transformation's picture stays on the big screen (`yakumono_param` +0x28 is 600;
/// the screen counts down past zero, so 601).
pub const ANNOUNCE_FRAMES: i32 = 601;

/// The display part's joint holding a type's picture (the game's display modes 2 to 6).
pub fn screen_joint(kind: u16) -> Option<usize> {
    Some(match kind {
        NORMAL => 6,
        3 => 3,
        4 => 4,
        9 => 9,
        6 => 7,
        _ => return None,
    })
}

/// The display part's picture layers, the run-time layer (2) included.
pub const SCREEN_JOINTS: std::ops::RangeInclusive<usize> = 2..=9;

/// The type whose picture the big screen shows at `frame`, if any.
pub fn screen_at(events: &[Event], frame: i32) -> Option<u16> {
    let &(at, _, kind) = events
        .iter()
        .take_while(|e| e.0 <= frame)
        .filter(|e| e.1 == 3)
        .last()?;
    (frame - at <= ANNOUNCE_FRAMES).then_some(kind)
}

/// Whether the stage shakes the camera with its looping quake on `frame`: the game asks for it
/// on every frame its fields go down, wait and come up (from the frame after event 4 to event 6).
pub fn shaking(events: &[Event], frame: i32) -> bool {
    let mut from = None;
    for &(at, step, _) in events.iter().take_while(|e| e.0 <= frame) {
        match step {
            4 => from = Some(at),
            6 if at < frame => from = None,
            _ => {}
        }
    }
    from.is_some_and(|f| f < frame)
}

/// The frames on which a field goes down or comes up: each time from event 4 to event 6 (or
/// `until` when it isn't recorded).
pub fn moves(events: &[Event], until: i32) -> Vec<Range<i32>> {
    let mut out: Vec<Range<i32>> = Vec::new();
    let mut from = None;
    for &(at, step, _) in events {
        match step {
            4 => from = from.or(Some(at)),
            6 => out.extend(from.take().map(|f| f..at + 1)),
            _ => {}
        }
    }
    out.extend(from.map(|f| f..until));
    out
}

/// Frames a field takes to go down or up.
const MOVE_FRAMES: f32 = 120.0;
/// How far a lowered field is squashed.
const LOWERED: f32 = 0.05;
/// A rising field starts this far down and is lifted to its place in [`LIFT_FRAMES`].
const LIFT_FROM: f32 = -10.0;
const LIFT_FRAMES: f32 = 60.0;

/// Field `kind`, `t` frames after it started going down; `under`: frames since the next one
/// started coming up over it (it sinks out of the way in the second half).
fn lowered((kind, born): (u16, i32), t: f32, under: Option<f32>) -> Field {
    let sunk = under.map_or(0.0, |t| (t / LIFT_FRAMES - 1.0).clamp(0.0, 1.0));
    Field {
        kind,
        scale: 1.0 - (1.0 - LOWERED) * (t / MOVE_FRAMES).clamp(0.0, 1.0),
        lift: LIFT_FROM * sunk,
        born,
    }
}

fn rising(kind: u16, born: i32, t: f32) -> Field {
    Field {
        kind,
        born,
        scale: LOWERED + (1.0 - LOWERED) * (t / MOVE_FRAMES).clamp(0.0, 1.0),
        lift: LIFT_FROM * (1.0 - t / LIFT_FRAMES).clamp(0.0, 1.0),
    }
}

/// The fields shown at `frame`, from the replay's events in frame order.
pub fn fields_at(events: &[Event], frame: i32) -> Fields {
    // the field that was up before the latest transformation, and when it started lowering
    let mut shown = (NORMAL, FIRST_FRAME);
    let mut lowering: Option<i32> = None;
    let mut last: Option<Event> = None;
    let mut born = FIRST_FRAME;
    for &e in events.iter().take_while(|e| e.0 <= frame) {
        if let Some((_, 6 | 0, kind)) = last {
            shown = (kind, born);
            lowering = None;
        }
        match e.1 {
            4 => lowering = Some(e.0),
            5 => born = e.0,
            _ => {}
        }
        last = Some(e);
    }
    let Some((at, step, kind)) = last else {
        return Fields::default();
    };
    let since = |n: i32| (frame - n) as f32;
    let (up, old) = match step {
        4 => (lowered(shown, since(at), None), None),
        5 => {
            let old = lowering.map(|l| lowered(shown, since(l), Some(since(at))));
            (rising(kind, at, since(at)), old.filter(|o| o.kind != kind))
        }
        6 | 0 => (Field::up(kind, born), None),
        _ => (Field::up(shown.0, shown.1), None),
    };
    Fields { up, old }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRASS: [Event; 6] = [
        (3731, 2, 4),
        (3732, 3, 4),
        (4034, 4, 4),
        (4215, 5, 4),
        (4336, 6, 4),
        (4337, 0, 4),
    ];

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 2e-3
    }

    #[test]
    fn normal_until_a_transformation() {
        assert_eq!(fields_at(&[], 100), Fields::default());
        assert_eq!(fields_at(&GRASS, 3000), Fields::default());
        assert_eq!(fields_at(&GRASS, 4034), Fields::default());
        assert_eq!(fields_at(&GRASS, 5000).up, Field::up(4, 4215));
        assert_eq!(fields_at(&GRASS, 5000).old, None);
    }

    /// The heights fighters standing on the fields were recorded at in a replay
    /// (stadiumTransformations.slp from slippi-js' tests): the normal field's platforms (25),
    /// a point of the grass field (30.7242 in place).
    #[test]
    fn matches_the_recorded_heights() {
        let platform = |f| fields_at(&GRASS, f).get(NORMAL).map(|x| x.place(25.0));
        assert!(close(platform(4036).unwrap_or(0.0), 24.6043));
        assert!(close(platform(4130).unwrap_or(0.0), 6.0001));
        assert!(close(platform(4200).unwrap_or(0.0), 1.2501));
        let grass = |f| fields_at(&GRASS, f).get(4).map(|x| x.place(30.7242));
        assert!(close(grass(4239).unwrap_or(0.0), 1.3739));
        assert!(close(grass(4260).unwrap_or(0.0), 9.9818));
        assert!(close(grass(4293).unwrap_or(0.0), 20.5085));
        assert!(close(grass(4335).unwrap_or(0.0), 30.7242));
        // the lowered normal field stays under the rising one until the end
        let under = |f| fields_at(&GRASS, f).old.map(|o| o.lift);
        assert_eq!(under(4275), Some(0.0));
        assert_eq!(under(4305), Some(-5.0));
        assert!(fields_at(&GRASS, 4336).old.is_none());
    }

    #[test]
    fn back_to_normal_lowers_the_transformation() {
        let mut ev = GRASS.to_vec();
        ev.extend([
            (5885, 2, 5),
            (5886, 3, 5),
            (6188, 4, 5),
            (6369, 5, 5),
            (6490, 6, 5),
            (6491, 0, 5),
        ]);
        assert_eq!(fields_at(&ev, 6000).up, Field::up(4, 4215));
        assert!(close(fields_at(&ev, 6248).up.place(30.7242), 16.1302));
        let f = fields_at(&ev, 6429);
        assert_eq!(f.old.map(|o| o.kind), Some(4));
        assert!(close(f.up.place(25.0), 13.1251));
        assert_eq!(fields_at(&ev, 9000).up, Field::up(NORMAL, 6369));
    }

    #[test]
    fn the_screen_shows_the_announced_type() {
        assert_eq!(screen_at(&GRASS, 3731), None);
        assert_eq!(screen_at(&GRASS, 3732), Some(4));
        assert_eq!(screen_at(&GRASS, 3732 + ANNOUNCE_FRAMES), Some(4));
        assert_eq!(screen_at(&GRASS, 3733 + ANNOUNCE_FRAMES), None);
        assert_eq!(screen_at(&[], 100), None);
        let joints: Vec<_> = [NORMAL, 3, 4, 6, 9]
            .iter()
            .filter_map(|&k| screen_joint(k))
            .collect();
        assert_eq!(joints, [6, 3, 4, 7, 9]);
        assert!(joints.iter().all(|j| SCREEN_JOINTS.contains(j)));
    }

    #[test]
    fn the_stage_shakes_while_its_fields_change() {
        assert!(!shaking(&GRASS, 4034));
        assert!(shaking(&GRASS, 4035));
        assert!(shaking(&GRASS, 4336));
        assert!(!shaking(&GRASS, 4337));
        assert!(!shaking(&[], 4100));
    }

    #[test]
    fn fields_move_from_one_event_to_another() {
        assert_eq!(
            moves(&GRASS, 9000),
            vec![Range {
                start: 4034,
                end: 4337
            }]
        );
        assert_eq!(
            moves(&GRASS[..3], 9000),
            vec![Range {
                start: 4034,
                end: 9000
            }]
        );
        assert!(moves(&[], 9000).is_empty());
    }

    #[test]
    fn every_transformation_has_a_file() {
        for k in [3, 4, 6, 9] {
            assert!(form_file(k).is_some());
        }
        assert_eq!(form_file(NORMAL), None);
    }
}
