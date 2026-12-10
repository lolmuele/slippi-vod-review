//! Effects the game shows while a fighter is in an action (its special moves' reflectors, flames
//! and the like). The game's code starts these, not the action scripts, so they were matched by
//! watching the game in Dolphin next to the replay's action states, and are keyed by the
//! animation the action plays (`SpecialLwLoop`, from the fighter's own animation file), so
//! clones that share a move's animations (Fox and Falco) share its effects.
//!
//! Each entry names the effect file whose model or particle generator shows (`EfFxData.dat`,
//! read from the user's disc like the rest).

/// How an action's effect shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// An effect model at the fighter's middle, played from the action's start.
    Model(usize),
    /// An effect model at the fighter's middle, played from when the fighter entered the first
    /// of the run of actions it is shown for (a loop that changes action keeps its look).
    ModelThrough(usize),
    /// As [`Show::ModelThrough`], turned so the model's up points back along the fighter's path
    /// (a flame trailing a fighter flying in any direction).
    ModelTrailing(usize),
    /// A particle generator started at the fighter's middle every `every` frames of the action
    /// (a stream the fighter leaves along its path).
    Stream { id: u32, every: u8 },
}

/// One action effect.
#[derive(Clone, Copy, Debug)]
pub struct ActionEffect {
    /// The fighters (codes) it is for.
    pub fighters: &'static [&'static str],
    /// The animations (as the fighter's animation file names them) it shows during.
    pub animations: &'static [&'static str],
    /// The effect file it is in.
    pub file: &'static str,
    pub show: Show,
}

const SPACIES: &[&str] = &["Fx", "Fc"];

/// The matched action effects:
/// - Fox's and Falco's up special in flight: the fireballs left along the path (EfFxData
///   generator 3004, started every 3 frames); the bird-shaped flame around the fighter isn't
///   matched yet;
/// - Fox's and Falco's reflector (down special): a white hexagon flashes as it starts (model 1),
///   then the blue hexagon stays while it is held, hit or turned (model 0); seen with Falco on
///   Final Destination and Fox on Fountain of Dreams.
pub const ACTION_EFFECTS: &[ActionEffect] = &[
    ActionEffect {
        fighters: SPACIES,
        animations: &["SpecialHi"],
        file: "EfFxData.dat",
        show: Show::Stream { id: 3004, every: 3 },
    },
    ActionEffect {
        fighters: SPACIES,
        animations: &["SpecialLwStart", "SpecialAirLwStart"],
        file: "EfFxData.dat",
        show: Show::Model(1),
    },
    ActionEffect {
        fighters: SPACIES,
        animations: &[
            "SpecialLwLoop",
            "SpecialAirLwLoop",
            "SpecialLwHit",
            "SpecialAirLwHit",
        ],
        file: "EfFxData.dat",
        show: Show::ModelThrough(0),
    },
];

/// The action effects of fighter `code` while its action plays `animation`.
pub fn action_effects<'a>(
    code: &'a str,
    animation: &'a str,
) -> impl Iterator<Item = &'static ActionEffect> + 'a {
    ACTION_EFFECTS
        .iter()
        .filter(move |e| e.fighters.contains(&code) && e.animations.contains(&animation))
}

/// The effect files the action effects of the fighters `codes` need (each once).
pub fn files_for<'a>(codes: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for code in codes {
        for e in ACTION_EFFECTS.iter().filter(|e| e.fighters.contains(&code)) {
            if !out.contains(&e.file) {
                out.push(e.file);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effects_by_fighter_and_animation() {
        let shine: Vec<_> = action_effects("Fc", "SpecialAirLwLoop").map(|e| e.show).collect();
        assert_eq!(shine, vec![Show::ModelThrough(0)]);
        assert_eq!(action_effects("Fx", "SpecialLwStart").count(), 1);
        assert_eq!(action_effects("Ms", "SpecialLwStart").count(), 0);
        assert_eq!(action_effects("Fx", "Wait1").count(), 0);
        let fire: Vec<_> = action_effects("Fx", "SpecialHi").map(|e| e.show).collect();
        assert_eq!(fire, vec![Show::Stream { id: 3004, every: 3 }]);
        assert_eq!(files_for(["Fx", "Fc", "Ms"]), vec!["EfFxData.dat"]);
        assert!(files_for(["Ms"]).is_empty());
    }
}
