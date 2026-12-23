//! What a sound does (`audio/smash2.sem`): each is a short script of commands that play a
//! recording, wait, and change its volume, side, pitch and echo.
//!
//! The file has two lists the game leaves empty, the place of each group's first script, the
//! place of every script in the file, then the scripts: words of a command (the top byte) and its
//! value.

use super::{SoundId, be32};
use std::ops::Range;

const MAX_GROUPS: u32 = 1024;
const MAX_SCRIPTS: u32 = 65_536;
/// Longer than any script (in commands).
const MAX_LENGTH: usize = 4096;

/// One command of a script: how long it waits first (ticks of 5 ms), and what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub wait: u32,
    pub act: Act,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Nothing,
    /// Play this recording (its number through all banks).
    Play(u32),
    /// What follows repeats this often (0: until it is stopped).
    Repeat(u16),
    /// Back this many commands, while there are repeats left.
    Back(u32),
    Volume(u8),
    VolumeBy(i8),
    /// 0 left, 255 right.
    Pan(u8),
    PanBy(i8),
    /// In cents.
    Pitch(i16),
    PitchBy(i16),
    /// How much of it echoes.
    Echo(u8),
    EchoBy(i8),
    /// What the echo is a share of.
    EchoScale(u8),
    DelayScale(u8),
    Delay(u8),
    DelayBy(i8),
    /// The script ends; the recording plays on.
    End,
    /// It ends, and the recording with it.
    Stop,
}

impl Command {
    fn of(word: u32) -> Command {
        let low = word & 0x00ff_ffff;
        let byte = word as u8;
        let signed = byte as i8;
        let half = word as u16;
        let far = (word >> 8) & 0xffff;
        let (wait, act) = match word >> 24 {
            0 => (low, Act::Nothing),
            1 => (0, Act::Play(u32::from(half))),
            2 => (0, Act::Repeat(half)),
            3 => (0, Act::Back(low)),
            6 => (far, Act::Volume(byte)),
            7 => (far, Act::VolumeBy(signed)),
            8 => (far, Act::Pan(byte)),
            9 => (far, Act::PanBy(signed)),
            10 | 11 => (far, Act::Nothing),
            12 => ((word >> 16) & 0xff, Act::Pitch(half as i16)),
            13 => ((word >> 16) & 0xff, Act::PitchBy(half as i16)),
            14 => (0, Act::End),
            15 => (0, Act::Stop),
            16 => (far, Act::Echo(byte)),
            17 => (far, Act::EchoBy(signed)),
            18 => (far, Act::Delay(byte)),
            19 => (far, Act::DelayBy(signed)),
            20 => (0, Act::EchoScale(byte)),
            21 => (0, Act::DelayScale(byte)),
            _ => (0, Act::Nothing),
        };
        Command { wait, act }
    }
}

/// Every sound's script.
#[derive(Clone, Debug, Default)]
pub struct Programs {
    /// Where each group's scripts start in `scripts`.
    groups: Vec<usize>,
    /// Each script's commands.
    scripts: Vec<Range<usize>>,
    commands: Vec<Command>,
}

impl Programs {
    /// `None` when it isn't the game's file.
    pub fn parse(b: &[u8]) -> Option<Programs> {
        let list = |at: &mut usize, most: u32| -> Option<Vec<u32>> {
            let n = be32(b, *at)?;
            if n > most {
                return None;
            }
            let v = (0..n as usize).map(|i| be32(b, *at + 4 + i * 4));
            let v = v.collect::<Option<Vec<_>>>()?;
            *at += 4 + n as usize * 4;
            Some(v)
        };
        let mut at = 0;
        list(&mut at, MAX_SCRIPTS)?;
        list(&mut at, MAX_SCRIPTS)?;
        let groups = list(&mut at, MAX_GROUPS)?;
        let places = list(&mut at, MAX_SCRIPTS)?;
        let mut commands = Vec::new();
        let mut scripts = Vec::new();
        for place in places {
            let from = commands.len();
            for i in 0..MAX_LENGTH {
                let Some(word) = be32(b, (place as usize).checked_add(i * 4)?) else {
                    break;
                };
                let c = Command::of(word);
                commands.push(c);
                if matches!(c.act, Act::End | Act::Stop) {
                    break;
                }
            }
            scripts.push(from..commands.len());
        }
        Some(Programs {
            groups: groups.into_iter().map(|g| g as usize).collect(),
            scripts,
            commands,
        })
    }

    /// The script of sound `id`.
    pub fn script(&self, id: SoundId) -> Option<&[Command]> {
        let (group, place) = ((id / 10_000) as usize, (id % 10_000) as usize);
        let i = self.groups.get(group)?.checked_add(place)?;
        if self.groups.get(group + 1).is_some_and(|next| i >= *next) {
            return None;
        }
        self.commands.get(self.scripts.get(i)?.clone())
    }

    /// The recordings sound `id` plays.
    pub fn recordings(&self, id: SoundId) -> impl Iterator<Item = u32> + '_ {
        let commands = self.script(id).unwrap_or_default().iter();
        commands.filter_map(|c| match c.act {
            Act::Play(n) => Some(n),
            _ => None,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A file with groups of scripts, each a list of words.
    pub(crate) fn synthetic(groups: &[&[&[u32]]]) -> Vec<u8> {
        let mut words = vec![0u32, 0, groups.len() as u32];
        let mut n = 0;
        for g in groups {
            words.push(n);
            n += g.len() as u32;
        }
        words.push(n);
        let mut at = (words.len() as u32 + n) * 4;
        for s in groups.iter().flat_map(|g| g.iter()) {
            words.push(at);
            at += s.len() as u32 * 4;
        }
        words.extend(groups.iter().flat_map(|g| g.iter()).flat_map(|s| s.iter()));
        words.into_iter().flat_map(u32::to_be_bytes).collect()
    }

    pub(crate) fn word(code: u32, value: u32) -> u32 {
        code << 24 | value & 0x00ff_ffff
    }

    #[test]
    fn finds_a_sounds_script() {
        let a = [word(1, 5), word(6, 200), word(14, 0)];
        let b = [
            word(1, 6),
            word(6, 3 << 8 | 40),
            word(13, 2 << 16 | 0xfff6),
            word(0, 100),
            word(15, 0),
            word(1, 99),
        ];
        let p = Programs::parse(&synthetic(&[&[&a, &b], &[&b]])).unwrap();
        let acts = |id| -> Vec<(u32, Act)> {
            let s = p.script(id).unwrap_or_default();
            s.iter().map(|c| (c.wait, c.act)).collect()
        };
        assert_eq!(acts(0), [(0, Act::Play(5)), (0, Act::Volume(200)), (0, Act::End)]);
        let other = [
            (0, Act::Play(6)),
            (3, Act::Volume(40)),
            (2, Act::PitchBy(-10)),
            (100, Act::Nothing),
            (0, Act::Stop),
        ];
        assert_eq!(acts(1), other);
        // (not the next group's first)
        assert_eq!(p.script(2), None);
        assert_eq!(acts(10_000), other);
        assert_eq!(p.script(20_000), None);
        assert_eq!(p.recordings(10_000).collect::<Vec<_>>(), [6]);
    }

    #[test]
    fn damaged_files_are_none_not_a_panic() {
        let good = synthetic(&[&[&[word(1, 5), word(14, 0)]], &[&[word(15, 0)]]]);
        for n in 0..good.len() {
            let _ = Programs::parse(&good[..n]).map(|p| p.script(10_000).map(<[_]>::len));
            let mut b = good.clone();
            b[n] ^= 0xff;
            let _ = Programs::parse(&b).map(|p| p.script(10_000).map(<[_]>::len));
        }
    }
}
