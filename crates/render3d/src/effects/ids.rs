//! What an action script's effect id shows (plan step 6.7).
//!
//! Script effect ids below 1000 are particle ids of `EfCoData.dat`'s bank (bank 0): ids such as
//! 160, 298 and 416 show, when started from their generators, what the game shows on those
//! moves (a blue glint on Fox's side special, the fire of his up special's charge, a sleep
//! bubble), found by looking at them next to the game in Dolphin. Ids from 1000 up are the game's
//! own effect numbers, which its code turns into models and particles; each one listed here was
//! matched by eye against frame dumps of the playback Dolphin (see plan.md's decision log). Ids
//! not listed show nothing yet.

use std::collections::HashMap;
use std::sync::OnceLock;

/// One thing an effect shows, in `EfCoData.dat`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// An effect model (its index in the file's model table).
    Model(usize),
    /// A particle generator (its particle id).
    Particle(u32),
}

/// The matched effect ids (see the module notes), each found by putting candidates next to the
/// game in Dolphin on the frames the scripts start them (`SVR_FX_PARTS`):
/// - 1023, a dash's dust: the white puffs left behind (generator 63);
/// - 1028, a normal landing: the white spikes splaying from the feet (model 24; the game adds a
///   flat grey smoke ring we haven't matched);
/// - 1031, the landing of a wavedash or an aerial: the white cloud along the ground
///   (generator 60).
const TABLE: &[(u32, &[Part])] = &[
    (1023, &[Part::Particle(63)]),
    (1028, &[Part::Model(24)]),
    (1031, &[Part::Particle(60)]),
];

/// What effect `id` shows.
pub fn parts(id: u32) -> Vec<Part> {
    if let Some(p) = overrides().get(&id) {
        return p.clone();
    }
    if id < 1000 {
        return vec![Part::Particle(id)];
    }
    TABLE
        .iter()
        .find(|(i, _)| *i == id)
        .map(|(_, p)| p.to_vec())
        .unwrap_or_default()
}

/// A development aid for matching ids against the game: `SVR_FX_PARTS="1031=m21+p60;1023=m3"`
/// shows model 21 and particle 60 for id 1031, and model 3 for 1023, instead of the table.
fn overrides() -> &'static HashMap<u32, Vec<Part>> {
    static O: OnceLock<HashMap<u32, Vec<Part>>> = OnceLock::new();
    O.get_or_init(|| {
        std::env::var("SVR_FX_PARTS")
            .map(|s| parse_overrides(&s))
            .unwrap_or_default()
    })
}

fn parse_overrides(s: &str) -> HashMap<u32, Vec<Part>> {
    let mut out = HashMap::new();
    for entry in s.split(';') {
        let Some((id, parts)) = entry.split_once('=') else {
            continue;
        };
        let Ok(id) = id.trim().parse::<u32>() else {
            continue;
        };
        let parts = parts
            .split('+')
            .filter_map(|p| {
                let p = p.trim();
                let n = p.get(1..)?.parse().ok()?;
                match p.as_bytes().first()? {
                    b'm' => Some(Part::Model(n as usize)),
                    b'p' => Some(Part::Particle(n)),
                    _ => None,
                }
            })
            .collect();
        out.insert(id, parts);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_ids_are_particles_and_unknown_ids_show_nothing() {
        assert_eq!(parts(298), vec![Part::Particle(298)]);
        assert!(parts(65000).is_empty());
        assert_eq!(parts(1031), vec![Part::Particle(60)]);
        assert_eq!(parts(1028), vec![Part::Model(24)]);
    }

    #[test]
    fn overrides_parse() {
        let o = parse_overrides("1031=m21+p60; 1023=m3;bad;7=x1");
        assert_eq!(o[&1031], vec![Part::Model(21), Part::Particle(60)]);
        assert_eq!(o[&1023], vec![Part::Model(3)]);
        assert!(o[&7].is_empty());
        assert_eq!(o.len(), 3);
    }
}
