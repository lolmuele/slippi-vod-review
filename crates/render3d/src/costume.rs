//! Which model file a fighter wears: `PlXx<Colour>.dat` by the replay's costume index.
//!
//! The Slippi spec says the costume index "does not map to an actual color": it is a position in
//! each character's own list of costumes. The lists below are those positions as melee-3d-viewer
//! (MIT, `src/render3d/fighter.ts` `FIGHTERS`) has them, keyed here by file code; every name in
//! them is a model file on the NTSC 1.02 disc (`costume_files_exist_when_available` checks that
//! against the user's disc), and the order is the in-game costume order players know from the
//! character select screen.
//!
//! Team battles need nothing extra: in a teams game the costume index the replay records is
//! already the team colour's costume (the doubles fixture: a red-team Mario and Samus on index 0,
//! the default red; a blue-team Dr. Mario and Ganondorf on index 2, `Bu`).

/// The costume colour codes of the fighter with file code `code` (`"Fx"`), in costume-index
/// order; empty for an unknown code.
pub fn costumes(code: &str) -> &'static [&'static str] {
    match code {
        "Mr" => &["Nr", "Ye", "Bk", "Bu", "Gr"],
        "Fx" => &["Nr", "Or", "La", "Gr"],
        "Ca" => &["Nr", "Gy", "Re", "Wh", "Gr", "Bu"],
        "Dk" => &["Nr", "Bk", "Re", "Bu", "Gr"],
        "Kb" => &["Nr", "Ye", "Bu", "Re", "Gr", "Wh"],
        "Kp" => &["Nr", "Re", "Bu", "Bk"],
        "Lk" => &["Nr", "Re", "Bu", "Bk", "Wh"],
        "Sk" => &["Nr", "Re", "Bu", "Gr", "Wh"],
        "Ns" => &["Nr", "Ye", "Bu", "Gr"],
        "Pe" => &["Nr", "Ye", "Wh", "Bu", "Gr"],
        // the Ice Climbers: Popo's costume and Nana's in the same position go together
        "Pp" => &["Nr", "Gr", "Or", "Re"],
        "Nn" => &["Nr", "Ye", "Aq", "Wh"],
        "Pk" => &["Nr", "Re", "Bu", "Gr"],
        "Ss" => &["Nr", "Pi", "Bk", "Gr", "La"],
        "Ys" => &["Nr", "Re", "Bu", "Ye", "Pi", "Aq"],
        "Pr" => &["Nr", "Re", "Bu", "Gr", "Ye"],
        "Mt" => &["Nr", "Re", "Bu", "Gr"],
        "Lg" => &["Nr", "Wh", "Aq", "Pi"],
        "Ms" => &["Nr", "Re", "Gr", "Bk", "Wh"],
        "Zd" => &["Nr", "Re", "Bu", "Gr", "Wh"],
        "Cl" => &["Nr", "Re", "Bu", "Wh", "Bk"],
        "Dr" => &["Nr", "Re", "Bu", "Gr", "Bk"],
        "Fc" => &["Nr", "Re", "Bu", "Gr"],
        "Pc" => &["Nr", "Re", "Bu", "Gr"],
        "Gw" => &["Nr"],
        "Gn" => &["Nr", "Re", "Bu", "Gr", "La"],
        "Fe" => &["Nr", "Re", "Bu", "Gr", "Ye"],
        _ => &[],
    }
}

/// The colour code of costume `costume` for file code `code`; the default (`Nr`) for an index
/// the character doesn't have (a damaged replay, or a modded game with more costumes).
pub fn costume_code(code: &str, costume: u8) -> &'static str {
    costumes(code).get(usize::from(costume)).copied().unwrap_or("Nr")
}

/// The model file of fighter `code` in costume `costume`: `PlFxOr.dat`.
pub fn model_file(code: &str, costume: u8) -> String {
    format!("Pl{code}{}.dat", costume_code(code, costume))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fighter::{NANA, character_code};

    #[test]
    fn costume_files_by_index() {
        assert_eq!(model_file("Fx", 0), "PlFxNr.dat");
        assert_eq!(model_file("Fx", 2), "PlFxLa.dat");
        assert_eq!(model_file("Ca", 5), "PlCaBu.dat");
        // past the end, and Game & Watch's single costume
        assert_eq!(model_file("Fx", 4), "PlFxNr.dat");
        assert_eq!(model_file("Gw", 3), "PlGwNr.dat");
        assert_eq!(model_file("??", 1), "Pl??Nr.dat");
        // Popo and Nana pair up by position
        assert_eq!(costume_code("Pp", 3), "Re");
        assert_eq!(costume_code(NANA, 3), "Wh");
    }

    #[test]
    fn every_character_has_costumes() {
        for id in 0..26 {
            let code = character_code(id).unwrap();
            let list = costumes(code);
            assert_eq!(list.first(), Some(&"Nr"), "{code}");
            let mut seen = list.to_vec();
            seen.sort_unstable();
            seen.dedup();
            assert_eq!(seen.len(), list.len(), "{code}: a colour twice");
        }
        assert_eq!(costumes(NANA).len(), costumes("Pp").len());
    }

    /// Every costume file named here is on the user's disc; skipped (passes) without one.
    #[test]
    fn costume_files_exist_when_available() {
        let Some(mut files) = crate::iso::GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let codes = (0..26).filter_map(character_code).chain([NANA]);
        for code in codes {
            for c in 0..costumes(code).len() {
                let name = model_file(code, c as u8);
                assert!(files.read(&name).is_ok(), "{name} missing");
            }
        }
    }
}
