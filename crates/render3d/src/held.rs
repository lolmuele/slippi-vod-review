//! Items in a fighter's hand.
//!
//! While an item is held the game pins one of its joints to a joint of the fighter
//! (`Item_8026AB54`): the joint takes the hand's position and turn and keeps its own size. The
//! position a replay records for a held item isn't kept up to date, so it can't be drawn there.
//!
//! [`held`] says which joint that is, by the item's type and state (as each fighter's code
//! passes it); [`place`] puts the item there.

use crate::item::ItemModel;
use crate::look::Look;
use glam::{Mat4, Vec3, Vec4};

/// The fighter's joint an item is pinned to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// A part number of the fighter's (`fp->parts[n]`).
    Part(u8),
    /// A common part id, looked up in the fighter's part table (`ftParts_GetBoneIndex`).
    Common(u8),
    /// The hand the fighter's data file names for items ([`Grips::hand`]).
    Hand,
    /// The joint it names for heavy ones (crates, barrels; [`Grips::heavy`]).
    Heavy,
}

/// The part numbers a fighter's data file gives for held items (`ftData` +8: +0x10, +0x11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Grips {
    pub hand: u8,
    pub heavy: u8,
}

/// How an item is held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub grip: Grip,
    /// Its size while held, times its own (`it_8026BAE8`).
    pub scale: f32,
}

// common part ids (`Fighter_Part` in the decompilation), also the part numbers of a fighter
// without extra joints
const TRANS: u8 = 1;
const L_SHOULDER: u8 = 17;
const L_HAND: u8 = 21;
pub(crate) const L_THUMB: u8 = 31;
const L_HAND_B: u8 = 32;
const R_SHOULDER: u8 = 35;
const R_HAND: u8 = 39;
const R_THIRD: u8 = 44;
pub(crate) const R_THUMB: u8 = 49;
const R_HAND_B: u8 = 50;
const THROW: u8 = 51;
/// The joint the Ice Climbers' rope hangs on, Popo's and Nana's.
pub const ROPE: u8 = 29;

/// How the item of type `kind` is held in state `state`; `None` when it isn't in a hand then.
pub fn held(kind: u16, state: u8) -> Option<Held> {
    use Grip::{Common, Hand, Heavy, Part};
    let first = state == 0;
    // most props are held as long as they exist, others until they leave state 0
    let grip = match kind {
        // the common items: the state their `PickedUp` starts
        0x01 | 0x02 if state == 2 => Heavy,
        0x04 if state == 4 => Heavy,
        0x06 if matches!(state, 7 | 8) => Hand,
        0x07 if state == 4 => Hand,
        0x09 if state == 3 => Hand,
        0x00 | 0x03 | 0x0b..=0x0c | 0x0e..=0x13 | 0x15..=0x19 | 0x1c | 0x22 if state == 2 => Hand,
        // Kirby's hammer
        0x33 => Part(R_THIRD),
        // Link's and Young Link's bombs, boomerangs, arrows and bows, Young Link's milk
        0x3a | 0x3b if first => Hand,
        0x3c | 0x3d if first => Common(L_THUMB),
        0x40 | 0x41 if first => Common(L_THUMB),
        0x4c | 0x4d => Common(R_THUMB),
        0x7b => Common(L_THUMB),
        // Fox's and Falco's blasters
        0x4a | 0x4b => Common(R_THUMB),
        // Sheik's needles
        0x50 => Part(23),
        // the chains
        0x3e | 0x3f => Common(R_THUMB),
        0x60 => Part(THROW),
        0x61 => Part(26),
        0x66 => Part(42),
        0x71 => Part(ROPE),
        // the capes
        0x53 | 0x54 => Common(R_THUMB),
        // Yoshi's egg
        0x56 if first => Part(31),
        // the charge shot and the Shadow Ball while they grow
        0x5e if first => Part(R_HAND_B),
        0x70 if first => Part(R_SHOULDER),
        // Peach's turnips, parasol and Toad
        0x63 if matches!(state, 0 | 4) => Hand,
        0x67 | 0x68 => Part(109),
        // Ness's bat
        0x65 => Part(42),
        // Mr. Game & Watch's props
        0x72..=0x74 => Part(L_HAND_B),
        0x75 => Part(TRANS),
        0x76 => Part(L_SHOULDER),
        0x77 => Part(L_HAND),
        0x78 => Common(R_THUMB),
        0x79 => Part(0),
        // what Kirby copies
        0x86 | 0x8a | 0x8b | 0x8e | 0x8f => Part(R_THIRD),
        0x8c | 0x8d if first => Part(R_HAND),
        0x90 if first => Part(R_HAND),
        0x97 if first => Part(R_THIRD),
        0x99 => Part(R_HAND),
        0x9c => Common(L_THUMB),
        _ => return None,
    };
    // the blasters are drawn smaller than their model (`ftfoxspecialn.c`)
    let scale = if matches!(kind, 0x4a | 0x4b) { 0.85 } else { 1.0 };
    Some(Held { grip, scale })
}

/// Whether an item of type `kind`, held, is what the game calls the fighter's item (it goes when
/// a script empties the hands and closes the hand around it), not a prop of a move of its own.
pub fn is_item(kind: u16) -> bool {
    matches!(kind, 0..=0x22 | 0x3a | 0x3b | 0x63 | 0x67)
}

/// Where the item `model` in state `state`, looking like `look`, is placed so that the joint it
/// is held by sits on `hand` (a fighter's joint in the world) and turns with it. `None` when a
/// joint is flat.
pub fn place(model: &ItemModel, state: u8, look: &Look, hand: Mat4, scale: f32) -> Option<Mat4> {
    let sized = Mat4::from_scale(Vec3::splat(scale));
    let own = *model.joints(state, look, sized).get(model.article.held_by)?;
    let axis = |to: Vec4, own: Vec4| {
        let d = to.truncate().try_normalize()?;
        Some((d * own.truncate().length()).extend(0.0))
    };
    let on = Mat4::from_cols(
        axis(hand.x_axis, own.x_axis)?,
        axis(hand.y_axis, own.y_axis)?,
        axis(hand.z_axis, own.z_axis)?,
        hand.w_axis,
    );
    let m = on * own.inverse() * sized;
    m.is_finite().then_some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_is_held_until_it_is_thrown() {
        assert_eq!(held(0x63, 0).map(|h| h.grip), Some(Grip::Hand));
        assert_eq!(held(0x63, 2), None);
        assert_eq!(held(0x3b, 0).map(|h| h.grip), Some(Grip::Hand));
        assert_eq!(held(0x3b, 5), None);
        // Peach's Bob-omb and beam sword, in their picked-up states only
        assert!(held(0x06, 7).is_some() && held(0x06, 1).is_none());
        assert!(held(0x0c, 2).is_some() && held(0x0c, 4).is_none());
        // a laser is never held
        assert_eq!(held(0x36, 0), None);
    }

    #[test]
    fn a_blaster_is_held_smaller_in_every_state() {
        for s in 0..9 {
            let h = held(0x4b, s).unwrap();
            assert_eq!((h.grip, h.scale), (Grip::Common(R_THUMB), 0.85));
        }
    }

    #[test]
    fn a_held_item_turns_with_the_hand_and_keeps_its_size() {
        let m = crate::item::tests::one_joint_model();
        let hand = Mat4::from_translation(Vec3::new(5.0, 6.0, 7.0))
            * Mat4::from_rotation_y(1.0)
            * Mat4::from_scale(Vec3::splat(3.0));
        let at = place(&m, 1, &Look::plain(0.0), hand, 0.5).unwrap();
        let j = m.joints(1, &Look::plain(0.0), at)[0];
        assert!(
            (j.w_axis.truncate() - Vec3::new(5.0, 6.0, 7.0)).length() < 1e-4,
            "{j}"
        );
        // as big as unheld at that scale, not as the hand
        let plain = m.joints(1, &Look::plain(0.0), Mat4::from_scale(Vec3::splat(0.5)))[0];
        assert!((j.x_axis.length() - plain.x_axis.length()).abs() < 1e-4);
        assert!((j.x_axis.normalize() - hand.x_axis.normalize()).length() < 1e-4);
        assert_eq!(place(&m, 1, &Look::plain(0.0), Mat4::ZERO, 1.0), None);
    }
}
