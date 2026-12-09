//! Items and projectiles (the Item Update event, 0x3B, Slippi ≥ 3.0): every field the Slippi spec
//! lists, as plain values, so the rest of the app needn't read peppi's columns for them.
//!
//! Fields added in later Slippi versions are `None` in older replays.

use crate::Replay;
use peppi::frame::immutable::Frame as Columns;
use svr_core::Frame;

/// One item or projectile on one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Item {
    /// The item's type id (the Slippi spec's item id list).
    pub kind: u16,
    /// The item's own state; its meaning differs per type.
    pub state: u8,
    /// −1 facing left, +1 facing right, 0 for some items.
    pub facing: f32,
    pub velocity: [f32; 2],
    pub position: [f32; 2],
    /// Damage the item has taken.
    pub damage: u16,
    /// Frames left before the item expires (can go negative, e.g. Link's arrows).
    pub timer: f32,
    /// Counts up by one for every item spawned in the game: the same item keeps its id.
    pub spawn_id: u32,
    /// The four "misc" bytes (Slippi ≥ 3.2): see [`Item::missile`], [`Item::turnip_face`],
    /// [`Item::charge_launched`], [`Item::charge_power`].
    pub misc: Option<[u8; 4]>,
    /// Port (0 = P1) of the player owning the item (Slippi ≥ 3.6); `None` when unowned or unknown.
    pub owner: Option<u8>,
    /// The owner's instance id (Slippi ≥ 3.16).
    pub instance_id: Option<u16>,
}

impl Item {
    /// Samus's missile type: 0 homing, 1 super (misc byte 1).
    pub fn missile(&self) -> Option<u8> {
        self.misc.map(|m| m[0])
    }

    /// Peach's turnip face (misc byte 2; the spec's "Turnip Faces" table).
    pub fn turnip_face(&self) -> Option<u8> {
        self.misc.map(|m| m[1])
    }

    /// Samus's / Mewtwo's charge shot has been fired (misc byte 3).
    pub fn charge_launched(&self) -> Option<bool> {
        self.misc.map(|m| m[2] != 0)
    }

    /// Samus's / Mewtwo's charge shot's current charge (misc byte 4).
    pub fn charge_power(&self) -> Option<u8> {
        self.misc.map(|m| m[3])
    }
}

/// `offsets[row]..offsets[row + 1]`, or empty when the offsets are missing or broken.
fn range(offsets: Option<&[i32]>, row: usize) -> std::ops::Range<usize> {
    let Some(o) = offsets else { return 0..0 };
    match (o.get(row), o.get(row + 1)) {
        (Some(&a), Some(&b)) if a >= 0 && b >= a => a as usize..b as usize,
        _ => 0..0,
    }
}

/// The items of row `row` of `cols`, appended to `out`. Entries with a missing required field
/// are skipped.
pub fn items_in_row(cols: &Columns, row: usize, out: &mut Vec<Item>) {
    let Some(it) = &cols.item else { return };
    let get = |c: &peppi::frame::immutable::Item, i: usize| -> Option<Item> {
        let v = |a: &[f32]| a.get(i).copied();
        Some(Item {
            kind: c.r#type.values().get(i).copied()?,
            state: c.state.values().get(i).copied()?,
            facing: v(c.direction.values())?,
            velocity: [v(c.velocity.x.values())?, v(c.velocity.y.values())?],
            position: [v(c.position.x.values())?, v(c.position.y.values())?],
            damage: c.damage.values().get(i).copied()?,
            timer: v(c.timer.values())?,
            spawn_id: c.id.values().get(i).copied()?,
            misc: c.misc.as_ref().and_then(|m| {
                Some([
                    m.0.values().get(i).copied()?,
                    m.1.values().get(i).copied()?,
                    m.2.values().get(i).copied()?,
                    m.3.values().get(i).copied()?,
                ])
            }),
            owner: c
                .owner
                .as_ref()
                .and_then(|o| o.values().get(i).copied())
                .and_then(|o| u8::try_from(o).ok()),
            instance_id: c.instance_id.as_ref().and_then(|o| o.values().get(i).copied()),
        })
    };
    let offsets = cols.item_offset.as_ref().map(|o| &o.buffer()[..]);
    out.extend(range(offsets, row).filter_map(|i| get(it, i)));
}

impl Replay {
    /// The items on frame `frame` (empty when the replay has no such frame or no item data).
    pub fn items(&self, frame: Frame) -> Vec<Item> {
        let mut out = Vec::new();
        if let Some(row) = self.row(frame) {
            items_in_row(&self.frames, row, &mut out);
        }
        out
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
    fn items_match_the_columns() {
        let r = fixture("broken-truncated.slp");
        let (first, last) = (r.first_frame().unwrap(), r.last_frame().unwrap());
        let mut total = 0;
        let cols = r.frames.item.as_ref().unwrap();
        for f in first..=last {
            let items = r.items(f);
            total += items.len();
            let row = r.row(f).unwrap();
            let start = r.frames.item_offset.as_ref().unwrap().buffer()[row] as usize;
            for (k, it) in items.iter().enumerate() {
                let i = start + k;
                assert_eq!(it.kind, cols.r#type.values()[i]);
                assert_eq!(it.state, cols.state.values()[i]);
                assert_eq!(
                    it.position,
                    [cols.position.x.values()[i], cols.position.y.values()[i]]
                );
                assert_eq!(
                    it.velocity,
                    [cols.velocity.x.values()[i], cols.velocity.y.values()[i]]
                );
                assert_eq!(it.facing, cols.direction.values()[i]);
                assert_eq!(it.spawn_id, cols.id.values()[i]);
                assert_eq!(it.timer, cols.timer.values()[i]);
            }
        }
        // the same count the 2D view's extraction has always found
        assert_eq!(total, 236);
        assert!(r.items(first).is_empty());
        assert!(r.items(last + 1000).is_empty());
    }

    #[test]
    fn spawn_ids_follow_an_item_and_new_fields_are_read() {
        let r = fixture("broken-truncated.slp");
        let all: Vec<(Frame, Item)> = (r.first_frame().unwrap()..=r.last_frame().unwrap())
            .flat_map(|f| r.items(f).into_iter().map(move |i| (f, i)))
            .collect();
        assert!(!all.is_empty());
        // an item keeps its type while it lives
        for (f, i) in &all {
            if let Some((_, j)) = all.iter().find(|(g, j)| *g == f + 1 && j.spawn_id == i.spawn_id) {
                assert_eq!(i.kind, j.kind);
            }
        }
        let version = &r.summary.start.slippi.version;
        let (major, minor) = (version.0, version.1);
        if (major, minor) >= (3, 6) {
            assert!(all.iter().all(|(_, i)| i.misc.is_some()));
            assert!(all.iter().any(|(_, i)| i.owner.is_some()));
        }
    }

    #[test]
    fn replays_without_items_have_none() {
        let r = fixture("timeout-dl-puff-ditto-v3.19.1.slp");
        let n: usize = (r.first_frame().unwrap()..=r.last_frame().unwrap())
            .map(|f| r.items(f).len())
            .sum();
        assert_eq!(n, 0, "two Jigglypuffs make no items");
    }

    #[test]
    fn misc_bytes() {
        let i = Item {
            misc: Some([1, 3, 1, 7]),
            ..Item::default()
        };
        assert_eq!(i.missile(), Some(1));
        assert_eq!(i.turnip_face(), Some(3));
        assert_eq!(i.charge_launched(), Some(true));
        assert_eq!(i.charge_power(), Some(7));
        assert_eq!(Item::default().turnip_face(), None);
    }

    #[test]
    fn broken_offsets_give_no_items() {
        assert_eq!(range(None, 0), 0..0);
        assert_eq!(range(Some(&[0, 2]), 0), 0..2);
        assert_eq!(range(Some(&[3, 2]), 0), 0..0);
        assert_eq!(range(Some(&[-1, 2]), 0), 0..0);
        assert_eq!(range(Some(&[0]), 0), 0..0);
    }
}
