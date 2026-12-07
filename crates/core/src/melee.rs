//! Melee names for ids found in replays: characters (external ids, as in slippi-js
//! `characterId`) and stages (internal stage ids, as in slippi-js `stageId`). Tables taken from
//! slippi-js 9.1.3 `characters` / `stages`.

/// `(name, short name)` of the playable characters, indexed by external character id.
pub const CHARACTERS: [(&str, &str); 26] = [
    ("Captain Falcon", "Falcon"),
    ("Donkey Kong", "DK"),
    ("Fox", "Fox"),
    ("Mr. Game & Watch", "G&W"),
    ("Kirby", "Kirby"),
    ("Bowser", "Bowser"),
    ("Link", "Link"),
    ("Luigi", "Luigi"),
    ("Mario", "Mario"),
    ("Marth", "Marth"),
    ("Mewtwo", "Mewtwo"),
    ("Ness", "Ness"),
    ("Peach", "Peach"),
    ("Pikachu", "Pikachu"),
    ("Ice Climbers", "ICs"),
    ("Jigglypuff", "Puff"),
    ("Samus", "Samus"),
    ("Yoshi", "Yoshi"),
    ("Zelda", "Zelda"),
    ("Sheik", "Sheik"),
    ("Falco", "Falco"),
    ("Young Link", "YLink"),
    ("Dr. Mario", "Doc"),
    ("Roy", "Roy"),
    ("Pichu", "Pichu"),
    ("Ganondorf", "Ganon"),
];

/// Full character name, e.g. `"Captain Falcon"`; `"Unknown"` for ids outside the table.
pub fn character_name(id: u8) -> &'static str {
    CHARACTERS.get(usize::from(id)).map_or("Unknown", |c| c.0)
}

/// Short character name for narrow columns, e.g. `"Falcon"`.
pub fn character_short_name(id: u8) -> &'static str {
    CHARACTERS.get(usize::from(id)).map_or("?", |c| c.1)
}

/// Stage ids that appear in versus replays, legal stages first.
pub const VERSUS_STAGES: [u16; 30] = [
    31, 32, 8, 2, 3, 28, // Battlefield, FD, Yoshi's Story, FoD, Stadium, Dream Land
    4, 5, 6, 7, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 22, 23, 24, 25, 26, 27, 29, 30,
];

/// Stage name, e.g. `"Final Destination"`; `None` for unknown ids.
pub fn stage_name(id: u16) -> Option<&'static str> {
    Some(match id {
        2 => "Fountain of Dreams",
        3 => "Pokémon Stadium",
        4 => "Princess Peach's Castle",
        5 => "Kongo Jungle",
        6 => "Brinstar",
        7 => "Corneria",
        8 => "Yoshi's Story",
        9 => "Onett",
        10 => "Mute City",
        11 => "Rainbow Cruise",
        12 => "Jungle Japes",
        13 => "Great Bay",
        14 => "Hyrule Temple",
        15 => "Brinstar Depths",
        16 => "Yoshi's Island",
        17 => "Green Greens",
        18 => "Fourside",
        19 => "Mushroom Kingdom I",
        20 => "Mushroom Kingdom II",
        22 => "Venom",
        23 => "Poké Floats",
        24 => "Big Blue",
        25 => "Icicle Mountain",
        26 => "Icetop",
        27 => "Flat Zone",
        28 => "Dream Land N64",
        29 => "Yoshi's Island N64",
        30 => "Kongo Jungle N64",
        31 => "Battlefield",
        32 => "Final Destination",
        33..=58 => return target_test_name(id),
        84 => "Home-Run Contest",
        _ => return None,
    })
}

fn target_test_name(id: u16) -> Option<&'static str> {
    const NAMES: [&str; 26] = [
        "Target Test (Mario)",
        "Target Test (Captain Falcon)",
        "Target Test (Young Link)",
        "Target Test (Donkey Kong)",
        "Target Test (Dr. Mario)",
        "Target Test (Falco)",
        "Target Test (Fox)",
        "Target Test (Ice Climbers)",
        "Target Test (Kirby)",
        "Target Test (Bowser)",
        "Target Test (Link)",
        "Target Test (Luigi)",
        "Target Test (Marth)",
        "Target Test (Mewtwo)",
        "Target Test (Ness)",
        "Target Test (Peach)",
        "Target Test (Pichu)",
        "Target Test (Pikachu)",
        "Target Test (Jigglypuff)",
        "Target Test (Samus)",
        "Target Test (Sheik)",
        "Target Test (Yoshi)",
        "Target Test (Zelda)",
        "Target Test (Mr. Game & Watch)",
        "Target Test (Roy)",
        "Target Test (Ganondorf)",
    ];
    NAMES.get(usize::from(id.checked_sub(33)?)).copied()
}

/// Short stage name for narrow columns, e.g. `"FD"`.
pub fn stage_short_name(id: u16) -> Option<&'static str> {
    Some(match id {
        2 => "FoD",
        3 => "Stadium",
        8 => "Yoshi's",
        28 => "Dream Land",
        31 => "Battlefield",
        32 => "FD",
        _ => return stage_name(id),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn character_names() {
        assert_eq!(character_name(0), "Captain Falcon");
        assert_eq!(character_name(2), "Fox");
        assert_eq!(character_name(9), "Marth");
        assert_eq!(character_name(15), "Jigglypuff");
        assert_eq!(character_name(25), "Ganondorf");
        assert_eq!(character_name(26), "Unknown");
        assert_eq!(character_short_name(19), "Sheik");
        assert_eq!(character_short_name(200), "?");
    }

    #[test]
    fn stage_names() {
        assert_eq!(stage_name(32), Some("Final Destination"));
        assert_eq!(stage_name(3), Some("Pokémon Stadium"));
        assert_eq!(stage_name(21), None);
        assert_eq!(stage_name(33), Some("Target Test (Mario)"));
        assert_eq!(stage_name(58), Some("Target Test (Ganondorf)"));
        assert_eq!(stage_name(84), Some("Home-Run Contest"));
        assert_eq!(stage_short_name(32), Some("FD"));
        assert_eq!(stage_short_name(16), Some("Yoshi's Island"));
        for s in VERSUS_STAGES {
            assert!(stage_name(s).is_some(), "{s}");
        }
        let mut sorted = VERSUS_STAGES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), VERSUS_STAGES.len());
    }
}
