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
/// Bytes added to every event by [`Scan::padded`]: more than any one Slippi version has added
/// to an event so far.
const PAD: usize = 16;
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
    /// The last complete frame (closed by its Frame Bookend, or its last post-frame update before v3.0).
    pub last_complete_frame: Option<i32>,
    /// Stocks and percent of each port's leader at `last_complete_frame`.
    pub final_state: [Option<PortEnd>; 4],
    /// Stage events in a replay older than v3.18 (made by a Slippi development build, like
    /// slippi-js's test replays): the offset of the Game Start's minor version. peppi only keeps
    /// stage events from v3.18 on (and panics on them before), and v3.18 changed nothing else
    /// it reads, so [`Scan::cleaned`] claims v3.18 there; the caller restores the real version.
    pub early_stage_events: Option<usize>,
}

/// A player's state on the last complete frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortEnd {
    pub stocks: u8,
    pub percent: f32,
}

/// Post-frame update offsets (from the event code byte).
const POST_PERCENT: usize = 0x16;
const POST_STOCKS: usize = 0x21;

fn post_state(ev: &[u8]) -> Option<PortEnd> {
    let p = ev.get(POST_PERCENT..POST_PERCENT + 4)?;
    Some(PortEnd {
        stocks: *ev.get(POST_STOCKS)?,
        percent: f32::from_be_bytes([p[0], p[1], p[2], p[3]]),
    })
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

fn be_u32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4)
        .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be_u16(b: &[u8], at: usize) -> Option<u16> {
    b.get(at..at + 2).map(|s| u16::from_be_bytes([s[0], s[1]]))
}

/// Event sizes from the Event Payloads table, and where the table ends.
fn payload_sizes(b: &[u8], raw_end: usize) -> Result<([Option<usize>; 256], usize), String> {
    // Event Payloads: code, size byte, then (code, u16 size) triples.
    if b.get(RAW_START) != Some(&EV_PAYLOADS) {
        return Err("raw stream doesn't start with Event Payloads".into());
    }
    let payloads_size = b[RAW_START + 1] as usize;
    let mut sizes: [Option<usize>; 256] = [None; 256];
    sizes[EV_PAYLOADS as usize] = Some(payloads_size);
    let table_end = RAW_START + 1 + payloads_size;
    if table_end > raw_end.min(b.len()) || payloads_size == 0 || !(payloads_size - 1).is_multiple_of(3) {
        return Err("Event Payloads table is truncated or malformed".into());
    }
    let mut p = RAW_START + 2;
    while p + 3 <= table_end {
        let size = be_u16(b, p + 1).unwrap_or(0) as usize;
        sizes[b[p] as usize] = Some(size);
        p += 3;
    }
    Ok((sizes, table_end))
}

/// The raw stream's length field and end offset (`None` = still being written).
pub fn raw_end(head: &[u8]) -> Option<usize> {
    if !head.starts_with(HEADER) || head.len() < RAW_START {
        return None;
    }
    let len = u32::from_be_bytes([head[11], head[12], head[13], head[14]]);
    (len != 0).then(|| RAW_START + len as usize)
}

/// Final state from the end of a sound replay, without reading the frames: the raw stream ends
/// with `… post-frame updates, Frame Bookend, Game End`, all of known size. `head` is the start of
/// the file (at least the payload table and Game Start), `tail` the bytes just before `raw_end`.
/// Every step is checked (event codes, one frame id); `None` if anything doesn't fit, and the
/// caller reads the whole file instead.
pub fn tail_state(head: &[u8], tail: &[u8], raw_end: usize) -> Option<(i32, [Option<PortEnd>; 4])> {
    let (sizes, table_end) = payload_sizes(head, usize::MAX).ok()?;
    // Versions before 3.0 have no Frame Bookend.
    let version = (*head.get(table_end + 1)?, *head.get(table_end + 2)?);
    if version < (3, 0) {
        return None;
    }
    let ge = 1 + sizes[EV_GAME_END as usize]?;
    let bk = 1 + sizes[EV_BOOKEND as usize]?;
    let post = 1 + sizes[EV_POST as usize]?;
    let tail_start = raw_end.checked_sub(tail.len())?;
    let at = |abs: usize| abs.checked_sub(tail_start).and_then(|i| tail.get(i..));
    let ge_pos = raw_end.checked_sub(ge)?;
    if at(ge_pos)?.first() != Some(&EV_GAME_END) {
        return None;
    }
    let bk_pos = ge_pos.checked_sub(bk)?;
    let bookend = at(bk_pos)?;
    if bookend.first() != Some(&EV_BOOKEND) {
        return None;
    }
    let frame = be_i32(bookend, 1)?;
    let mut state = [None; 4];
    let mut found = 0;
    let mut pos = bk_pos;
    while let Some(p) = pos.checked_sub(post) {
        let Some(ev) = at(p) else { break };
        if ev.first() != Some(&EV_POST) || be_i32(ev, 1) != Some(frame) {
            break;
        }
        let port = *ev.get(5)? as usize;
        let follower = *ev.get(6)? != 0;
        if port >= 4 {
            return None;
        }
        if !follower {
            state[port] = Some(post_state(ev)?);
        }
        found += 1;
        pos = p;
    }
    (found > 0).then_some((frame, state))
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

    let (sizes, table_end) = payload_sizes(b, raw_end)?;

    // Game Start: version and which ports are used.
    let gs = table_end;
    let gs_size = sizes[EV_GAME_START as usize].ok_or("no Game Start in the payload table")?;
    if b.get(gs) != Some(&EV_GAME_START) {
        return Err("Game Start missing".into());
    }
    if gs + 1 + gs_size > raw_end {
        return Err("file ends inside the Game Start event".into());
    }
    if gs_size < 2 {
        return Err("the Game Start event is too short".into());
    }
    let version = (b[gs + 1], b[gs + 2]);
    let mut players = [Player {
        present: false,
        ice_climbers: false,
    }; 4];
    for (i, pl) in players.iter_mut().enumerate() {
        let at = gs + 0x65 + 0x24 * i;
        // (the payload table may claim a Game Start too short for this)
        let Some(&[character, kind]) = b[..gs + 1 + gs_size].get(at..at + 2) else {
            return Err("the Game Start event is too short".into());
        };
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
        last_complete_frame: None,
        final_state: [None; 4],
        early_stage_events: None,
    };
    // Post-frame state of the frame being read, committed when the frame completes.
    let mut pending: [Option<PortEnd>; 4] = [None; 4];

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
                        (Some(id), None) if id == FIRST_FRAME => {
                            current = Some(id);
                            true
                        }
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
                    if code == EV_POST && !follower {
                        pending[port] = post_state(ev);
                    }
                    if !ge(3, 0) {
                        scan.good_end = end; // no Frame Bookend before 3.0
                        if code == EV_POST {
                            scan.commit(id, &pending);
                        }
                    }
                    None
                }
            }
            EV_ITEM if !ge(3, 0) => bad("item event before v3.0"),
            EV_BOOKEND if !ge(3, 0) => bad("frame bookend before v3.0"),
            EV_FOD_PLATFORM | EV_WHISPY | EV_STADIUM if !ge(3, 0) => bad("stage event before v3.0"),
            EV_ITEM | EV_FOD_PLATFORM | EV_WHISPY | EV_STADIUM => {
                if same_frame(id) {
                    if code != EV_ITEM && !ge(3, 18) {
                        scan.early_stage_events = Some(gs + 2);
                    }
                    None
                } else {
                    bad("frame number doesn't match the open frame")
                }
            }
            EV_BOOKEND => {
                if same_frame(id) {
                    scan.good_end = end; // a frame is complete once its bookend arrives
                    scan.commit(id, &pending);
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
    fn commit(&mut self, frame: Option<i32>, pending: &[Option<PortEnd>; 4]) {
        self.last_complete_frame = frame;
        for (slot, p) in self.final_state.iter_mut().zip(pending) {
            if p.is_some() {
                *slot = *p;
            }
        }
    }

    /// Bytes for peppi: the original file if it is sound, otherwise a repaired copy. With
    /// `keep_metadata = false` the metadata block is dropped (for a retry when it is broken too).
    pub fn cleaned<'a>(&self, b: &'a [u8], keep_metadata: bool) -> Cow<'a, [u8]> {
        if self.is_sound() && keep_metadata {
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
        if let Some(at) = self.early_stage_events {
            out[at] = 18;
            out[at + 1] = 0;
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

    /// Like [`Scan::cleaned`], with every event made [`PAD`] bytes longer (zeros at the end) and the
    /// Event Payloads table to match. Some replays have events shorter than their version says
    /// (e.g. slippi-js's v3.17 `stadiumTransformations.slp`, whose pre-frame updates lack the
    /// v3.17 c-stick bytes) and peppi reads past their end. Readers ignore trailing bytes, so this
    /// copy reads the missing fields as zero. Events after anything unexpected are copied as-is.
    pub fn padded(&self, b: &[u8], keep_metadata: bool) -> Vec<u8> {
        let clean = self.cleaned(b, keep_metadata);
        let c: &[u8] = &clean;
        let len_field = be_u32(c, HEADER.len()).unwrap_or(0) as usize;
        let raw_end = if len_field == 0 {
            self.good_end
        } else {
            RAW_START + len_field
        }
        .min(c.len());
        let Ok((sizes, table_end)) = payload_sizes(c, raw_end) else {
            return c.to_vec();
        };
        let grows = |code: u8| {
            code != EV_PAYLOADS
                && code != EV_SPLITTER
                && sizes[code as usize].is_some_and(|s| s + PAD <= 0xFFFF)
        };
        let mut out = Vec::with_capacity(c.len() + c.len() / 4);
        out.extend_from_slice(&c[..RAW_START + 2]);
        for t in c[RAW_START + 2..table_end].as_chunks::<3>().0 {
            let size = usize::from(u16::from_be_bytes([t[1], t[2]]));
            let size = if grows(t[0]) { size + PAD } else { size };
            out.push(t[0]);
            out.extend_from_slice(&u16::try_from(size).unwrap_or(u16::MAX).to_be_bytes());
        }
        let mut pos = table_end;
        while pos < raw_end {
            let code = c[pos];
            let Some(size) = sizes[code as usize] else { break };
            let end = pos + 1 + size;
            if end > raw_end || (code != EV_SPLITTER && !grows(code)) {
                break;
            }
            out.extend_from_slice(&c[pos..end]);
            if code != EV_SPLITTER {
                out.extend_from_slice(&[0; PAD]);
            }
            pos = end;
        }
        out.extend_from_slice(&c[pos..raw_end]);
        let raw_len = u32::try_from(out.len() - RAW_START).unwrap_or(u32::MAX);
        out[HEADER.len()..RAW_START].copy_from_slice(&raw_len.to_be_bytes());
        out.extend_from_slice(&c[raw_end..]);
        out
    }

    /// Whether peppi can read the file as it is.
    pub fn is_sound(&self) -> bool {
        self.damage.is_none() && self.unknown_end_method.is_none() && self.early_stage_events.is_none()
    }
}
