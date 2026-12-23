//! The sounds of a match, read from the disc: every sound's script, and the recordings of those
//! that are wanted.

use super::bank::{Bank, Recording};
use super::program::{Command, Programs};
use super::{SoundId, is_sound};
use crate::LoadError;
use crate::hsd::archive::HsdError;
use crate::iso::GameFiles;
use std::collections::HashMap;
use std::sync::Arc;

const SCRIPTS: &str = "smash2.sem";

/// Each group's bank: the sounds 10000 to 19999 play recordings of the second, and so on.
const BANKS: [&str; 55] = [
    "main",
    "pokemon",
    "nr_title",
    "nr_select",
    "nr_1p",
    "nr_vs",
    "captain",
    "clink",
    "dk",
    "drmario",
    "falco",
    "fox",
    "gkoopa",
    "ice",
    "kirby",
    "koopa",
    "link",
    "luigi",
    "mario",
    "mars",
    "mewtwo",
    "ness",
    "peach",
    "pichu",
    "pikachu",
    "purin",
    "samus",
    "zs",
    "yoshi",
    "gw",
    "ganon",
    "emblem",
    "mhands",
    "kirbytm",
    "castle",
    "corneria",
    "greatbay",
    "kongo",
    "mutecity",
    "onett",
    "zebes",
    "garden",
    "klaid",
    "greens",
    "venom",
    "bigblue",
    "fourside",
    "pupupu",
    "pstadium",
    "1padv",
    "ending",
    "nr_name",
    "1pend",
    "last",
    "end",
];

/// Scripts and recordings, ready for a [`super::mixer::Mixer`].
#[derive(Clone, Debug, Default)]
pub struct Library {
    programs: Programs,
    recordings: HashMap<u32, Arc<Recording>>,
}

/// An `audio` file: the American version's, else the common one.
fn read(files: &mut GameFiles, name: &str) -> Result<Vec<u8>, LoadError> {
    files
        .read(&format!("audio/us/{name}"))
        .or_else(|_| files.read(&format!("audio/{name}")))
        .map_err(|e| LoadError::read(name, e))
}

impl Library {
    pub fn new(programs: Programs, recordings: HashMap<u32, Arc<Recording>>) -> Library {
        Library { programs, recordings }
    }

    /// Read the sounds `ids`. A bank that isn't there or is damaged is left out: its sounds are
    /// silent.
    pub fn load(files: &mut GameFiles, ids: impl IntoIterator<Item = SoundId>) -> Result<Library, LoadError> {
        let programs = Programs::parse(&read(files, SCRIPTS)?).ok_or_else(|| LoadError::Damaged {
            file: SCRIPTS.into(),
            source: HsdError::Malformed("not a list of sounds".into()),
        })?;
        let mut wanted: HashMap<usize, Vec<u32>> = HashMap::new();
        for id in ids.into_iter().filter(|id| is_sound(*id)) {
            let of = wanted.entry((id / 10_000) as usize).or_default();
            of.extend(programs.recordings(id));
        }
        let mut recordings = HashMap::new();
        for (group, mut numbers) in wanted {
            numbers.sort_unstable();
            numbers.dedup();
            let Some(name) = BANKS.get(group).filter(|_| !numbers.is_empty()) else {
                continue;
            };
            let bank = match read(files, &format!("{name}.ssm")) {
                Ok(b) => Bank::parse(b),
                Err(e) => {
                    eprintln!("3D view: no sounds of {name}: {e}");
                    continue;
                }
            };
            let Some(bank) = bank else {
                eprintln!("3D view: no sounds of {name}: it is damaged");
                continue;
            };
            let read = |n: u32| Some((n, Arc::new(bank.recording(n)?)));
            recordings.extend(numbers.into_iter().filter_map(read));
        }
        Ok(Library { programs, recordings })
    }

    pub fn script(&self, id: SoundId) -> Option<&[Command]> {
        self.programs.script(id)
    }

    pub fn recording(&self, number: u32) -> Option<&Arc<Recording>> {
        self.recordings.get(&number)
    }

    /// How many recordings it holds.
    pub fn len(&self) -> usize {
        self.recordings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.recordings.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real sounds from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn real_sounds_when_available() {
        let Some(mut files) = GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        // a landing, "GO!", and a sound of every group's
        let ids = [70, 510_039].into_iter().chain((0..54).map(|g| g * 10_000));
        let lib = Library::load(&mut files, ids.clone()).unwrap();
        for id in ids {
            let numbers: Vec<u32> = lib.programs.recordings(id).collect();
            assert!(!numbers.is_empty(), "{id}");
            for n in numbers {
                let r = lib
                    .recording(n)
                    .unwrap_or_else(|| panic!("{id}: no recording {n}"));
                assert!(r.channels.iter().all(|c| c.pcm.len() > 100), "{id}: {n}");
            }
        }
        assert!(lib.script(10_000_000).is_none());
    }
}
