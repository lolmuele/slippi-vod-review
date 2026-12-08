//! Melee names for ids found in replays: characters (external ids, as in slippi-js
//! `characterId`), stages (internal stage ids, as in slippi-js `stageId`) and moves (attack ids,
//! as in slippi-js `moveId`). Tables taken from slippi-js 9.1.3 `characters` / `stages` / `moves`.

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

/// Readable names of the common action states (ids 0–340, the same for every character), in
/// the order of libmelee's `Action` enum / the SSBM action state list. Ids from 341 on are
/// character-specific specials.
pub const ACTION_STATES: [&str; 341] = [
    "Dead (bottom)",
    "Dead (left)",
    "Dead (right)",
    "Dead (top)",
    "Star KO",
    "Star KO (ice)",
    "Screen KO fall",
    "Screen KO",
    "Screen KO (flat)",
    "Screen KO (ice)",
    "Screen KO (flat, ice)",
    "Nothing",
    "Respawn platform",
    "Respawn platform wait",
    "Stand",
    "Walk (slow)",
    "Walk",
    "Walk (fast)",
    "Turn",
    "Run turn",
    "Dash",
    "Run",
    "Run (direct)",
    "Run brake",
    "Jumpsquat",
    "Jump forward",
    "Jump backward",
    "Double jump forward",
    "Double jump backward",
    "Fall",
    "Fall forward",
    "Fall backward",
    "Fall (after double jump)",
    "Fall forward (after double jump)",
    "Fall backward (after double jump)",
    "Special fall",
    "Special fall forward",
    "Special fall backward",
    "Tumble",
    "Crouch start",
    "Crouch",
    "Crouch end",
    "Landing",
    "Special landing",
    "Jab 1",
    "Jab 2",
    "Jab 3",
    "Rapid jab start",
    "Rapid jab",
    "Rapid jab end",
    "Dash attack",
    "Forward tilt (high)",
    "Forward tilt (mid-high)",
    "Forward tilt",
    "Forward tilt (mid-low)",
    "Forward tilt (low)",
    "Up tilt",
    "Down tilt",
    "Forward smash (high)",
    "Forward smash (mid-high)",
    "Forward smash",
    "Forward smash (mid-low)",
    "Forward smash (low)",
    "Up smash",
    "Down smash",
    "Nair",
    "Fair",
    "Bair",
    "Uair",
    "Dair",
    "Nair landing",
    "Fair landing",
    "Bair landing",
    "Uair landing",
    "Dair landing",
    "Hitstun (high 1)",
    "Hitstun (high 2)",
    "Hitstun (high 3)",
    "Hitstun (1)",
    "Hitstun (2)",
    "Hitstun (3)",
    "Hitstun (low 1)",
    "Hitstun (low 2)",
    "Hitstun (low 3)",
    "Hitstun (air 1)",
    "Hitstun (air 2)",
    "Hitstun (air 3)",
    "Launched (high)",
    "Launched",
    "Launched (low)",
    "Launched (top)",
    "Launched (spin)",
    "Item pickup (light)",
    "Item pickup (heavy)",
    "Item throw forward",
    "Item throw back",
    "Item throw up",
    "Item throw down",
    "Item throw (dash)",
    "Item drop",
    "Item throw forward (air)",
    "Item throw back (air)",
    "Item throw up (air)",
    "Item throw down (air)",
    "Heavy item throw forward",
    "Heavy item throw back",
    "Heavy item throw up",
    "Heavy item throw down",
    "Item smash throw forward",
    "Item smash throw back",
    "Item smash throw up",
    "Item smash throw down",
    "Item smash throw forward (air)",
    "Item smash throw back (air)",
    "Item smash throw up (air)",
    "Item smash throw down (air)",
    "Heavy item smash throw forward",
    "Heavy item smash throw back",
    "Heavy item smash throw up",
    "Heavy item smash throw down",
    "Beam sword swing 1",
    "Beam sword swing 2",
    "Beam sword swing 3",
    "Beam sword dash swing",
    "Bat swing 1",
    "Bat swing 2",
    "Bat swing 3",
    "Bat dash swing",
    "Parasol swing 1",
    "Parasol swing 2",
    "Parasol swing 3",
    "Parasol dash swing",
    "Fan swing 1",
    "Fan swing 2",
    "Fan swing 3",
    "Fan dash swing",
    "Star rod swing 1",
    "Star rod swing 2",
    "Star rod swing 3",
    "Star rod dash swing",
    "Lip's stick swing 1",
    "Lip's stick swing 2",
    "Lip's stick swing 3",
    "Lip's stick dash swing",
    "Parasol open",
    "Parasol fall",
    "Parasol special fall",
    "Parasol tumble",
    "Ray gun shoot",
    "Ray gun shoot (air)",
    "Ray gun empty",
    "Ray gun empty (air)",
    "Fire flower shoot",
    "Fire flower shoot (air)",
    "Screw attack item",
    "Screw attack item (air)",
    "Hit by screw attack",
    "Hit by screw attack (air)",
    "Super scope start",
    "Super scope rapid",
    "Super scope fire",
    "Super scope end",
    "Super scope start (air)",
    "Super scope rapid (air)",
    "Super scope fire (air)",
    "Super scope end (air)",
    "Super scope start (empty)",
    "Super scope rapid (empty)",
    "Super scope fire (empty)",
    "Super scope end (empty)",
    "Super scope start (air, empty)",
    "Super scope rapid (air, empty)",
    "Super scope fire (air, empty)",
    "Super scope end (air, empty)",
    "Carry heavy item",
    "Carry walk 1",
    "Carry walk 2",
    "Carry turn",
    "Shield start",
    "Shield",
    "Shield release",
    "Shieldstun",
    "Shield reflect",
    "Missed tech (face up)",
    "Lying (face up)",
    "Hit while lying (face up)",
    "Get up (face up)",
    "Get-up attack (face up)",
    "Roll forward (face up)",
    "Roll backward (face up)",
    "Jab reset (face up)",
    "Missed tech (face down)",
    "Lying (face down)",
    "Hit while lying (face down)",
    "Get up (face down)",
    "Get-up attack (face down)",
    "Roll forward (face down)",
    "Roll backward (face down)",
    "Jab reset (face down)",
    "Tech in place",
    "Tech forward",
    "Tech backward",
    "Wall tech",
    "Wall tech jump",
    "Ceiling tech",
    "Shield break fly",
    "Shield break fall",
    "Shield break lying (face up)",
    "Shield break lying (face down)",
    "Shield break get up (face up)",
    "Shield break get up (face down)",
    "Shield break dizzy",
    "Grab",
    "Grab (pulling)",
    "Dash grab",
    "Dash grab (pulling)",
    "Grab hold",
    "Pummel",
    "Grab release",
    "Forward throw",
    "Back throw",
    "Up throw",
    "Down throw",
    "Grabbed (pulled, high)",
    "Grabbed (high)",
    "Pummeled (high)",
    "Grabbed (pulled)",
    "Grabbed",
    "Pummeled",
    "Grab escape",
    "Grab escape jump",
    "Grabbed (neck)",
    "Grabbed (foot)",
    "Roll forward",
    "Roll backward",
    "Spot dodge",
    "Air dodge",
    "Rebound stop",
    "Rebound",
    "Thrown forward",
    "Thrown back",
    "Thrown up",
    "Thrown down",
    "Thrown down (2)",
    "Platform drop",
    "Teeter start",
    "Teeter",
    "Wall bounce",
    "Ceiling bounce",
    "Wall bump",
    "Ceiling bump",
    "Slip off edge",
    "Ledge catch",
    "Ledge hang",
    "Ledge get-up (slow)",
    "Ledge get-up",
    "Ledge attack (slow)",
    "Ledge attack",
    "Ledge roll (slow)",
    "Ledge roll",
    "Ledge jump 1 (slow)",
    "Ledge jump 2 (slow)",
    "Ledge jump 1",
    "Ledge jump 2",
    "Taunt (right)",
    "Taunt (left)",
    "Carried (DK cargo)",
    "Carried walk (slow)",
    "Carried walk",
    "Carried walk (fast)",
    "Carried turn",
    "Cargo thrown forward",
    "Cargo thrown back",
    "Cargo thrown up",
    "Cargo thrown down",
    "Captured (Falcon/Ganon side B)",
    "Captured (Yoshi neutral B)",
    "Yoshi egg",
    "Captured (Bowser side B)",
    "Captured hit (Bowser side B)",
    "Captured wait (Bowser side B)",
    "Thrown forward (Bowser side B)",
    "Thrown back (Bowser side B)",
    "Captured (Bowser side B, air)",
    "Captured hit (Bowser side B, air)",
    "Captured wait (Bowser side B, air)",
    "Thrown forward (Bowser side B, air)",
    "Thrown back (Bowser side B, air)",
    "Inhaled (Kirby)",
    "Inhaled wait (Kirby)",
    "Spat out (Kirby star)",
    "Spat out (Kirby copy)",
    "Spat out (Kirby)",
    "Barrel wait",
    "Buried",
    "Buried wait",
    "Buried jump out",
    "Asleep (sing)",
    "Asleep wait (sing)",
    "Wake up (sing)",
    "Disabled (Mewtwo)",
    "Captured (Mewtwo)",
    "Captured (Mewtwo, air)",
    "Thrown (Mewtwo)",
    "Thrown (Mewtwo, air)",
    "Warp star jump",
    "Warp star fall",
    "Hammer stand",
    "Hammer walk",
    "Hammer turn",
    "Hammer jumpsquat",
    "Hammer fall",
    "Hammer jump",
    "Hammer landing",
    "Mushroom grow",
    "Mushroom grow (air)",
    "Mushroom grow end",
    "Mushroom grow end (air)",
    "Mushroom shrink",
    "Mushroom shrink (air)",
    "Mushroom shrink end",
    "Mushroom shrink end (air)",
    "Entry",
    "Entry start",
    "Entry end",
    "Frozen",
    "Frozen jump",
    "Captured (Master Hand)",
    "Captured hit (Master Hand)",
    "Captured wait (Master Hand)",
    "Thrown (Master Hand)",
    "Captured (Kirby Yoshi)",
    "Kirby Yoshi egg",
    "Captured (ReDead)",
    "Captured (Like Like)",
    "Down reflect",
    "Captured (Crazy Hand)",
    "Captured hit (Crazy Hand)",
    "Captured wait (Crazy Hand)",
    "Thrown (Crazy Hand)",
    "Barrel cannon wait",
];

/// Readable action-state name, e.g. `"Ledge hang"` for 253; `None` for character-specific
/// states (≥ 341).
pub fn action_state_name(id: u16) -> Option<&'static str> {
    ACTION_STATES.get(usize::from(id)).copied()
}

/// External character id (as in [`CHARACTERS`]) for an in-game internal character id, which is
/// what post-frame updates carry (it changes when Zelda/Sheik transform). Nana maps to Ice
/// Climbers. `None` for non-playable ids (Master Hand, Sandbag, …).
pub fn external_character(internal: u8) -> Option<u8> {
    const MAP: [u8; 27] = [
        8, 2, 0, 1, 4, 5, 6, 19, 11, 12, 14, 14, 13, 16, 17, 15, 10, 7, 9, 18, 21, 22, 20, 24, 3, 25, 23,
    ];
    MAP.get(usize::from(internal)).copied()
}

/// Name of an attack id (post-frame `last_attack_landed`, slippi-js `moveId`), e.g.
/// `"Forward Smash"` for 10; `"Unknown Move"` for ids slippi-js doesn't name (as its `getMoveName`).
pub fn move_name(id: u8) -> &'static str {
    match id {
        1 => "Miscellaneous",
        2..=4 => "Jab",
        5 => "Rapid Jabs",
        6 => "Dash Attack",
        7 => "Forward Tilt",
        8 => "Up Tilt",
        9 => "Down Tilt",
        10 => "Forward Smash",
        11 => "Up Smash",
        12 => "Down Smash",
        13 => "Neutral Air",
        14 => "Forward Air",
        15 => "Back Air",
        16 => "Up Air",
        17 => "Down Air",
        18 => "Neutral B",
        19 => "Side B",
        20 => "Up B",
        21 => "Down B",
        50 => "Getup Attack",
        51 => "Getup Attack (Slow)",
        52 => "Grab Pummel",
        53 => "Forward Throw",
        54 => "Back Throw",
        55 => "Up Throw",
        56 => "Down Throw",
        61 => "Edge Attack (Slow)",
        62 => "Edge Attack",
        _ => "Unknown Move",
    }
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

    #[test]
    fn move_names() {
        assert_eq!(move_name(2), "Jab");
        assert_eq!(move_name(10), "Forward Smash");
        assert_eq!(move_name(21), "Down B");
        assert_eq!(move_name(56), "Down Throw");
        assert_eq!(move_name(62), "Edge Attack");
        assert_eq!(move_name(0), "Unknown Move");
        assert_eq!(move_name(22), "Unknown Move");
    }

    #[test]
    fn action_states() {
        assert_eq!(action_state_name(14), Some("Stand"));
        assert_eq!(action_state_name(20), Some("Dash"));
        assert_eq!(action_state_name(179), Some("Shield"));
        assert_eq!(action_state_name(199), Some("Tech in place"));
        assert_eq!(action_state_name(236), Some("Air dodge"));
        assert_eq!(action_state_name(253), Some("Ledge hang"));
        assert_eq!(action_state_name(340), Some("Barrel cannon wait"));
        assert_eq!(action_state_name(341), None);
    }

    #[test]
    fn internal_to_external_characters() {
        // (post-frame internal id, Game Start external id) pairs seen in the sound fixtures.
        for (internal, external) in [
            (1, 2),
            (15, 15),
            (22, 20),
            (13, 16),
            (0, 8),
            (21, 22),
            (25, 25),
            (2, 0),
            (26, 23),
        ] {
            assert_eq!(external_character(internal), Some(external), "{internal}");
        }
        assert_eq!(character_name(external_character(7).unwrap_or(99)), "Sheik");
        assert_eq!(character_name(external_character(19).unwrap_or(99)), "Zelda");
        assert_eq!(external_character(11), Some(14)); // Nana
        assert_eq!(external_character(32), None);
    }
}
