//! Where the stage ends, for offstage checks (edgeguards, recoveries).
//!
//! Ledge x and main-surface height of the six legal stages, the same values the 2D renderer
//! measured from replays (`crates/app/src/viewer/sources/twod/stages.rs`); kept here too because
//! the analysis crate can't depend on the app. Other stages have no edges: the detectors that
//! need them find nothing there.

/// The main stage's edges: it spans `-half..=half` at height `y`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edges {
    pub half: f32,
    pub y: f32,
}

/// How far below the stage's surface a player must be to count as offstage while between the
/// ledges (under the stage). A player's position dips up to ~6 below the surface on the frame
/// before landing.
const BELOW: f32 = 10.0;

impl Edges {
    /// A position beyond a ledge or below the stage.
    pub fn offstage(&self, x: f32, y: f32) -> bool {
        x.abs() > self.half || y < self.y - BELOW
    }
}

/// Edges of a legal stage (Slippi stage ids), `None` for any other stage.
pub fn edges(stage: u16) -> Option<Edges> {
    let (half, y) = match stage {
        2 => (63.35, 0.0),    // Fountain of Dreams
        3 => (87.75, 0.0),    // Pokémon Stadium
        8 => (56.0, 0.0),     // Yoshi's Story
        28 => (77.27, 0.01),  // Dream Land
        31 => (68.4, 0.0),    // Battlefield
        32 => (85.5657, 0.0), // Final Destination
        _ => return None,
    };
    Some(Edges { half, y })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legal_stages_have_edges_and_offstage_means_past_a_ledge_or_below() {
        for id in [2, 3, 8, 28, 31, 32] {
            assert!(edges(id).is_some(), "stage {id}");
        }
        assert_eq!(edges(84), None);
        let fd = edges(32).unwrap();
        assert!(!fd.offstage(0.0, 0.0) && !fd.offstage(85.0, 30.0) && !fd.offstage(-85.0, -6.0));
        assert!(fd.offstage(86.0, 10.0) && fd.offstage(-90.0, 0.0) && fd.offstage(10.0, -11.0));
    }
}
