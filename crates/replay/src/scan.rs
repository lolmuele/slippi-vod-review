//! Pre-scan of the raw event stream before peppi parses it.
//!
//! peppi stops with an error on truncated files and unknown events, and *panics* on some corrupt
//! ones (its frame-id and port `assert`s). This scan walks the stream with the event sizes from the
//! Event Payloads table, checks every event against the same rules, and finds the last byte up to
//! which the replay is sound. If anything is wrong, [`Scan::cleaned`] builds a copy that peppi can
//! parse: cut after the last complete frame, unknown game-end methods replaced, raw length fixed.

use crate::{Damage, MAX_PLAUSIBLE_FRAME};
use std::borrow::Cow;

/// `{"raw":[$U#l` + 4-byte length: every .slp starts like this.
const HEADER: &[u8] = b"{U\x03raw[$U#l";
const RAW_START: usize = HEADER.len() + 4;

const EV_SPLITTER: u8 = 0x10;
const EV_PAYLOADS: u8 = 0x35;
const EV_GAME_START: u8 = 0x36;
const EV_PRE: u8 = 0x37;
const EV_POST: u8 = 0x38;
const EV_GAME_END: u8 = 0x39;
const EV_FRAME_START: u8 = 0x3A;
const EV_ITEM: u8 = 0x3B;
const EV_BOOKEND: u8 = 0x3C;
const EV_FOD_PLATFORM: u8 = 0x3F;
const EV_WHISPY: u8 = 0x40;
const EV_STADIUM: u8 = 0x41;

const FIRST_FRAME: i32 = -123;
/// External character id of the Ice Climbers (the only character with a follower).
const ICE_CLIMBERS: u8 = 14;
/// Game-end methods peppi 2.1 understands.
const KNOWN_END_METHODS: [u8; 5] = [0, 1, 2, 3, 7];

#[derive(Debug)]
pub struct Scan {
    /// Where the sound part of the raw stream ends (absolute file offset).
    good_end: usize,
    /// Where the original raw stream ends.
    raw_end: usize,
    raw_len_field: u32,
    pub damage: Option<Damage>,
    /// Offset and value of a game-end method peppi doesn't know.
    pub unknown_end_method: Option<(usize, u8)>,
    pub has_game_end: bool,
}

#[derive(Clone, Copy)]
struct Player {
    present: bool,
    ice_climbers: bool,
}

fn be_i32(b: &[u8], at: usize) -> Option<i32> {
    b.get(at..at + 4)
        .map(|s| i32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be_u16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|s| u16::from_be_bytes([s[0], s[1]]))
}

/// Errors that mean the file can't be read at all (not even the Game Start).
pub fn scan(b: &[u8]) -> Result<Scan, String> {
    if !b.starts_with(HEADER) || b.len() < RAW_START + 2 {
        return Err("not a Slippi replay (missing raw header)".into());
    }
    let raw_len_field = u32::from_be_bytes([b[11], b[12], b[13], b[14]]);
    let claimed_end = RAW_START.saturating_add(raw_len_field as usize);
    let raw_end = if raw_len_field == 0 {
        b.len()
    } else {
        claimed_end.min(b.len())
    };

    // Event Payloads: code, size byte, then (code, u16 size) triples.
    if b[RAW_START] != EV_PAYLOADS {
        return Err("raw stream doesn't start with Event Payloads".into());
    }
    let payloads_size = b[RAW_START + 1] as usize;
    let mut sizes: [Option<usize>; 256] = [None; 256];
    sizes[EV_PAYLOADS as usize] = Some(payloads_size);
    let table_end = RAW_START + 1 + payloads_size;
    if table_end > raw_end || payloads_size == 0 || !(payloads_size - 1).is_multiple_of(3) {
        return Err("Event Payloads table is truncated or malformed".into());
    }
    let mut p = RAW_START + 2;
    while p + 3 <= table_end {
        let size = be_u16(b, p + 1).unwrap_or(0) as usize;
        sizes[b[p] as usize] = Some(size);
        p += 3;
    }

    // Game Start: version and which ports are used.
    let gs = table_end;
    let gs_size = sizes[EV_GAME_START as usize].ok_or("no Game Start in the payload table")?;
    if b.get(gs) != Some(&EV_GAME_START) {
        return Err("Game Start missing".into());
    }
    if gs + 1 + gs_size > raw_end {
        return Err("file ends inside the Game Start event".into());
    }
    let version = (b[gs + 1], b[gs + 2]);
    let mut players = [Player {
        present: false,
        ice_climbers: false,
    }; 4];
    for (i, pl) in players.iter_mut().enumerate() {
        let at = gs + 0x65 + 0x24 * i;
        let (character, kind) = (b[at], b[at + 1]);
        pl.present = kind <= 2; // 0 human, 1 CPU, 2 demo; 3 = empty
        pl.ice_climbers = character == ICE_CLIMBERS;
    }
    let ge = |maj: u8, min: u8| version >= (maj, min);

    let mut scan = Scan {
        good_end: gs + 1 + gs_size,
        raw_end,
        raw_len_field,
        damage: None,
        unknown_end_method: None,
        has_game_end: false,
    };

    let mut pos = scan.good_end;
    let mut current: Option<i32> = None; // frame id of the open frame
    let mut max_id = FIRST_FRAME - 1;
    let corrupt = |pos: usize, good_end: usize, reason: String| Damage::Corrupt {
        at_byte: pos,
        valid_bytes: good_end,
        reason,
    };

    while pos < raw_end {
        let code = b[pos];
        let Some(size) = sizes[code as usize] else {
            scan.damage = Some(corrupt(pos, scan.good_end, format!("unknown event {code:#04x}")));
            break;
        };
        let end = pos + 1 + size;
        if end > raw_end {
            scan.damage = Some(Damage::Truncated {
                valid_bytes: scan.good_end,
            });
            break;
        }
        let ev = &b[pos..end];
        let id = be_i32(ev, 1);
        let same_frame = |id: Option<i32>| id.is_some() && id == current;
        let bad = |why: &str| Some(format!("{why} in event {code:#04x}"));
        let problem: Option<String> = match code {
            EV_PAYLOADS => bad("duplicate Event Payloads"),
            EV_GAME_START => bad("duplicate Game Start"),
            EV_SPLITTER => match (size, be_u16(ev, 1 + 512)) {
                (516, Some(actual)) if actual <= 512 => None,
                _ => bad("malformed message splitter"),
            },
            EV_FRAME_START => match id {
                Some(id) if (FIRST_FRAME..=MAX_PLAUSIBLE_FRAME).contains(&id) && id <= max_id + 1 => {
                    current = Some(id);
                    max_id = max_id.max(id);
                    None
                }
                _ => bad("implausible frame number"),
            },
            EV_PRE | EV_POST => {
                let port = ev.get(5).copied().unwrap_or(255) as usize;
                let follower = ev.get(6).copied().unwrap_or(0) != 0;
                let port_ok = port < 4 && players[port].present && (!follower || players[port].ice_climbers);
                let id_ok = if ge(2, 2) {
                    same_frame(id)
                } else {
                    // Before v2.2 there is no Frame Start: a frame opens with its first pre-frame update.
                    match (id, current) {
                        (Some(id), None) => id == FIRST_FRAME,
                        (Some(id), Some(cur)) if id == cur + 1 && code == EV_PRE => {
                            current = Some(id);
                            true
                        }
                        (Some(id), Some(cur)) => id == cur,
                        _ => false,
                    }
                };
                if !port_ok {
                    bad("unused port or bad follower flag")
                } else if !id_ok {
                    bad("frame number doesn't match the open frame")
                } else {
                    if !ge(3, 0) {
                        scan.good_end = end; // no Frame Bookend before 3.0
                    }
                    None
                }
            }
            EV_ITEM if !ge(3, 0) => bad("item event before v3.0"),
            EV_BOOKEND if !ge(3, 0) => bad("frame bookend before v3.0"),
            EV_FOD_PLATFORM | EV_WHISPY | EV_STADIUM if !ge(3, 18) => bad("stage event before v3.18"),
            EV_ITEM | EV_FOD_PLATFORM | EV_WHISPY | EV_STADIUM => {
                if same_frame(id) {
                    None
                } else {
                    bad("frame number doesn't match the open frame")
                }
            }
            EV_BOOKEND => {
                if same_frame(id) {
                    scan.good_end = end; // a frame is complete once its bookend arrives
                    None
                } else {
                    bad("frame number doesn't match the open frame")
                }
            }
            EV_GAME_END => {
                let method = ev.get(1).copied().unwrap_or(0);
                if !KNOWN_END_METHODS.contains(&method) {
                    scan.unknown_end_method = Some((pos + 1, method));
                }
                scan.has_game_end = true;
                scan.good_end = end;
                break;
            }
            // Gecko codes and events peppi doesn't know about are skipped by peppi too.
            _ => None,
        };
        if let Some(reason) = problem {
            scan.damage = Some(corrupt(pos, scan.good_end, reason));
            break;
        }
        pos = end;
    }

    if scan.damage.is_none() && !scan.has_game_end {
        // The stream simply stops (an unfinished recording, or a file cut at an event boundary).
        let complete = raw_len_field != 0 && claimed_end <= b.len() && pos == claimed_end;
        if !complete || scan.good_end < pos {
            scan.damage = Some(Damage::Truncated {
                valid_bytes: scan.good_end,
            });
        }
    }
    Ok(scan)
}

impl Scan {
    /// Bytes for peppi: the original file if it is sound, otherwise a repaired copy. With
    /// `keep_metadata = false` the metadata block is dropped (for a retry when it is broken too).
    pub fn cleaned<'a>(&self, b: &'a [u8], keep_metadata: bool) -> Cow<'a, [u8]> {
        let sound = self.damage.is_none() && self.unknown_end_method.is_none();
        if sound && keep_metadata {
            return Cow::Borrowed(b);
        }
        let mut out = Vec::with_capacity(self.good_end + 64);
        out.extend_from_slice(HEADER);
        let raw_len = u32::try_from(self.good_end - RAW_START).unwrap_or(u32::MAX);
        out.extend_from_slice(&raw_len.to_be_bytes());
        out.extend_from_slice(&b[RAW_START..self.good_end]);
        if let Some((at, _)) = self.unknown_end_method
            && at < self.good_end
        {
            out[at] = 0; // Unresolved; the real value is reported separately
        }
        // The metadata (`U\x08metadata{…}}`) follows the raw stream in complete files.
        let has_metadata = self.raw_len_field != 0 && b.get(self.raw_end) == Some(&b'U');
        if keep_metadata && has_metadata {
            out.extend_from_slice(&b[self.raw_end..]);
        } else {
            out.push(b'}');
        }
        Cow::Owned(out)
    }

    pub fn is_sound(&self) -> bool {
        self.damage.is_none() && self.unknown_end_method.is_none()
    }
}
