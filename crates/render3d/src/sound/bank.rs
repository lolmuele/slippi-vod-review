//! Sound banks (`audio/*.ssm`): recordings packed as the GameCube's 4-bit ADPCM.
//!
//! A bank starts with the size of its table, the size of its data, how many recordings it has and
//! the number of the first (they are numbered through all banks). The table has for each its
//! channels and rate, then 0x40 bytes a channel: whether it loops, the places it loops from, ends
//! and starts at (in half bytes of the data), and the decoder's coefficients. The data comes 0x10
//! bytes after the table.

use super::{be16, be32};

/// More recordings than any bank has.
const MAX_SOUNDS: u32 = 8192;
/// More samples than any recording has (about two minutes).
const MAX_SAMPLES: usize = 32_000 * 120;
const CHANNEL_SIZE: usize = 0x40;

/// One channel of a recording.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channel {
    pub pcm: Vec<i16>,
    /// The sample it goes on from after its last one (`None`: it ends).
    pub repeats: Option<usize>,
}

/// A decoded recording: one channel, or a left and a right one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recording {
    pub rate: u32,
    pub channels: Vec<Channel>,
}

/// A bank's bytes and where its recordings are described.
#[derive(Clone, Debug)]
pub struct Bank {
    bytes: Vec<u8>,
    /// The number of its first recording.
    pub first: u32,
    /// Each recording's place in the table.
    entries: Vec<usize>,
    data: usize,
}

impl Bank {
    /// `None` when it isn't a sound bank.
    pub fn parse(bytes: Vec<u8>) -> Option<Bank> {
        let table = be32(&bytes, 0)? as usize;
        let count = be32(&bytes, 8)?;
        let first = be32(&bytes, 12)?;
        let data = table.checked_add(0x10)?;
        if count > MAX_SOUNDS || data > bytes.len() {
            return None;
        }
        let mut entries = Vec::new();
        let mut at = 0x10;
        for _ in 0..count {
            let channels = be32(&bytes, at)? as usize;
            if !(1..=2).contains(&channels) {
                return None;
            }
            entries.push(at);
            at += 8 + channels * CHANNEL_SIZE;
            if at > data {
                return None;
            }
        }
        Some(Bank {
            bytes,
            first,
            entries,
            data,
        })
    }

    /// Whether it has recording `number`.
    pub fn holds(&self, number: u32) -> bool {
        number
            .checked_sub(self.first)
            .is_some_and(|i| (i as usize) < self.entries.len())
    }

    /// Decode recording `number`; `None` when it isn't here or is damaged.
    pub fn recording(&self, number: u32) -> Option<Recording> {
        let at = *self.entries.get(number.checked_sub(self.first)? as usize)?;
        let channels = be32(&self.bytes, at)? as usize;
        let rate = be32(&self.bytes, at + 4)?;
        if !(1_000..=200_000).contains(&rate) {
            return None;
        }
        let channels = (0..channels)
            .map(|c| self.channel(at + 8 + c * CHANNEL_SIZE))
            .collect::<Option<_>>()?;
        Some(Recording { rate, channels })
    }

    fn channel(&self, at: usize) -> Option<Channel> {
        let b = &self.bytes;
        let loops = be16(b, at)? != 0;
        // (0 is the ADPCM; the game has no other)
        if be16(b, at + 2)? != 0 {
            return None;
        }
        let from = be32(b, at + 4)? as usize;
        let end = be32(b, at + 8)? as usize;
        let start = be32(b, at + 12)? as usize;
        let mut coefficients = [[0i32; 2]; 8];
        for (i, pair) in coefficients.iter_mut().enumerate() {
            for (j, c) in pair.iter_mut().enumerate() {
                *c = i32::from(be16(b, at + 0x10 + i * 4 + j * 2)? as i16);
            }
        }
        let past = |o: usize| Some(i32::from(be16(b, at + o)? as i16));
        let (mut y1, mut y2) = (past(0x34)?, past(0x36)?);
        if end < start || end - start > MAX_SAMPLES {
            return None;
        }
        let data = b.get(self.data..)?;
        let mut header = *data.get(start / 16 * 8)?;
        let mut pcm = Vec::with_capacity(end - start);
        let mut repeats = None;
        for place in start..=end {
            // each 16 half bytes start with two of how the other 14 are packed
            if place % 16 < 2 {
                header = *data.get(place / 16 * 8)?;
                continue;
            }
            if loops && place == from {
                repeats = Some(pcm.len());
            }
            let byte = *data.get(place / 2)?;
            let half = if place % 2 == 0 { byte >> 4 } else { byte & 15 };
            let value = i32::from((half << 4) as i8 >> 4);
            let [c1, c2] = coefficients[usize::from(header >> 4 & 7)];
            let scaled = (value << (header & 15)) << 11;
            let y = (scaled + 1024 + c1 * y1 + c2 * y2) >> 11;
            let y = y.clamp(-32768, 32767);
            y2 = y1;
            y1 = y;
            pcm.push(y as i16);
        }
        Some(Channel { pcm, repeats })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A bank with one-channel recordings, numbered from `first`: `samples` each a value from -8
    /// to 7 times 256, at 32 kHz; `repeats` from a sample on.
    pub(crate) fn synthetic(first: u32, sounds: &[(&[i8], Option<usize>)]) -> Vec<u8> {
        let mut table = Vec::new();
        let mut data: Vec<u8> = Vec::new();
        let place = |base: usize, i: usize| (base * 2 + i / 14 * 16 + 2 + i % 14) as u32;
        for (samples, repeats) in sounds {
            let base = data.len();
            for block in samples.chunks(14) {
                data.push(8); // no prediction, times 256
                let mut halves: Vec<u8> = block.iter().map(|v| *v as u8 & 15).collect();
                halves.resize(14, 0);
                data.extend(halves.chunks(2).map(|h| h[0] << 4 | h[1]));
            }
            table.extend(1u32.to_be_bytes());
            table.extend(32_000u32.to_be_bytes());
            table.extend(u16::from(repeats.is_some()).to_be_bytes());
            table.extend(0u16.to_be_bytes());
            table.extend(place(base, repeats.unwrap_or(0)).to_be_bytes());
            table.extend(place(base, samples.len() - 1).to_be_bytes());
            table.extend(place(base, 0).to_be_bytes());
            table.extend([0u8; 0x30]);
        }
        let mut out = Vec::new();
        for v in [table.len() as u32, data.len() as u32, sounds.len() as u32, first] {
            out.extend(v.to_be_bytes());
        }
        out.extend(table);
        out.extend(data);
        out
    }

    #[test]
    fn decodes_recordings() {
        let long: Vec<i8> = (0..20).map(|i| i % 8).collect();
        let bank = Bank::parse(synthetic(7, &[(&[1, -2, 7], None), (&long, Some(15))])).unwrap();
        assert!(!bank.holds(6) && bank.holds(7) && bank.holds(8) && !bank.holds(9));
        let r = bank.recording(7).unwrap();
        assert_eq!(r.rate, 32_000);
        assert_eq!(r.channels[0].pcm, [256, -512, 1792]);
        assert_eq!(r.channels[0].repeats, None);
        let r = bank.recording(8).unwrap();
        assert_eq!(r.channels[0].pcm.len(), 20);
        assert_eq!(r.channels[0].pcm[17], 256);
        assert_eq!(r.channels[0].repeats, Some(15));
        assert_eq!(bank.recording(9), None);
    }

    #[test]
    fn predicts_from_what_came_before() {
        let mut b = synthetic(0, &[(&[1, 0, 0], None)]);
        // coefficients 0: the whole of the last sample, as 2048
        b[0x10 + 8 + 0x10..][..2].copy_from_slice(&2048u16.to_be_bytes());
        let r = Bank::parse(b).unwrap().recording(0).unwrap();
        assert_eq!(r.channels[0].pcm, [256, 256, 256]);
    }

    #[test]
    fn damaged_banks_are_none_not_a_panic() {
        let good = synthetic(0, &[(&[1, 2, 3], None), (&[4; 40], Some(2))]);
        for n in 0..good.len() {
            if let Some(b) = Bank::parse(good[..n].to_vec()) {
                let _ = (b.recording(0), b.recording(1));
            }
            let mut b = good.clone();
            b[n] ^= 0xff;
            if let Some(b) = Bank::parse(b) {
                let _ = (b.recording(0), b.recording(1));
            }
        }
    }
}
