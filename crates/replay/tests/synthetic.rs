//! Replays built byte by byte, for the odd files no fixture covers: very old versions and
//! development builds (plan step 6.7).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers may panic

use svr_replay::read_frames_from_bytes;
use svr_replay::stage_events::StageEvents;

const PAYLOADS: u8 = 0x35;
const GAME_START: u8 = 0x36;
const PRE: u8 = 0x37;
const POST: u8 = 0x38;
const GAME_END: u8 = 0x39;
const FRAME_START: u8 = 0x3A;
const BOOKEND: u8 = 0x3C;
const STADIUM: u8 = 0x41;

/// Ports 0 and 2 are used (human players), 1 and 3 are empty.
const PORTS: [u8; 2] = [0, 2];

struct Builder {
    sizes: Vec<(u8, u16)>,
    raw: Vec<u8>,
}

impl Builder {
    fn new(version: (u8, u8, u8), sizes: &[(u8, u16)]) -> Self {
        let mut b = Builder {
            sizes: sizes.to_vec(),
            raw: vec![PAYLOADS, (sizes.len() * 3 + 1) as u8],
        };
        for &(code, size) in sizes {
            b.raw.push(code);
            b.raw.extend_from_slice(&size.to_be_bytes());
        }
        let mut start = vec![0u8; b.size(GAME_START)];
        start[0..3].copy_from_slice(&[version.0, version.1, version.2]);
        for i in 0..4 {
            let at = 0x64 + 0x24 * i; // character, player type (offsets from the event code)
            start[at] = 2; // Fox
            start[at + 1] = if PORTS.contains(&(i as u8)) { 0 } else { 3 };
        }
        b.event(GAME_START, &start);
        b
    }

    fn size(&self, code: u8) -> usize {
        self.sizes.iter().find(|s| s.0 == code).unwrap().1 as usize
    }

    /// An event with the given leading bytes, zero-filled to its size.
    fn event(&mut self, code: u8, head: &[u8]) {
        let mut payload = vec![0u8; self.size(code)];
        payload[..head.len()].copy_from_slice(head);
        self.raw.push(code);
        self.raw.extend_from_slice(&payload);
    }

    /// A frame's events: Frame Start and Bookend only from v3.0 on (`modern`).
    fn frame(&mut self, id: i32, modern: bool, extra: &[(u8, Vec<u8>)]) {
        let f = id.to_be_bytes();
        if modern {
            self.event(FRAME_START, &f);
        }
        for code in [PRE, POST] {
            for port in PORTS {
                self.event(code, &[&f[..], &[port, 0]].concat());
            }
        }
        for (code, rest) in extra {
            self.event(*code, &[&f[..], rest].concat());
        }
        if modern {
            self.event(BOOKEND, &[&f[..], &f[..]].concat());
        }
    }

    fn finish(mut self) -> Vec<u8> {
        self.event(GAME_END, &[2]);
        let mut out = b"{U\x03raw[$U#l".to_vec();
        out.extend_from_slice(&(self.raw.len() as u32).to_be_bytes());
        out.extend_from_slice(&self.raw);
        out.push(b'}');
        out
    }
}

/// Slippi v0.1.0: no Frame Start, so a frame opens with its first pre-frame update. The scan
/// used to lose track after frame −123 and keep only that one frame.
#[test]
fn v0_1_replays_read_every_frame() {
    let mut b = Builder::new(
        (0, 1, 0),
        &[(GAME_START, 320), (PRE, 58), (POST, 33), (GAME_END, 1)],
    );
    for id in -123..-63 {
        b.frame(id, false, &[]);
    }
    let r = read_frames_from_bytes(&b.finish()).unwrap();
    assert_eq!(r.summary.report.damage, None);
    assert_eq!(r.frame_count(), 60);
    assert_eq!(r.last_frame(), Some(-64));
}

/// Events shorter than their version says (here a pre-frame update without the v1.2 raw stick
/// byte) are read with the missing fields as zero instead of failing the whole file.
#[test]
fn events_shorter_than_their_version_are_padded() {
    let mut b = Builder::new(
        (1, 2, 0),
        &[(GAME_START, 760), (PRE, 58), (POST, 37), (GAME_END, 1)],
    );
    for id in -123..-100 {
        b.frame(id, false, &[]);
    }
    let r = read_frames_from_bytes(&b.finish()).unwrap();
    assert_eq!(r.frame_count(), 23);
    assert_eq!(r.summary.start.slippi.version.1, 2);
}

/// A development build (v3.17) that already wrote Pokémon Stadium transformations: peppi only
/// keeps them from v3.18 on. The file reads in full, with its events and its real version.
#[test]
fn stage_events_before_v3_18_are_kept() {
    let sizes = [
        (GAME_START, 760),
        (PRE, 66),
        (POST, 84),
        (GAME_END, 2),
        (FRAME_START, 12),
        (BOOKEND, 8),
        (STADIUM, 8),
    ];
    let mut b = Builder::new((3, 17, 0), &sizes);
    for id in -123..0 {
        let extra = if id == -50 {
            vec![(STADIUM, vec![0, 2, 0, 4])]
        } else {
            vec![]
        };
        b.frame(id, true, &extra);
    }
    let r = read_frames_from_bytes(&b.finish()).unwrap();
    assert_eq!(r.summary.report.damage, None);
    assert_eq!(r.frame_count(), 123);
    let v = &r.summary.start.slippi.version;
    assert_eq!((v.0, v.1, v.2), (3, 17, 0));
    let stadium = StageEvents::read(&r).stadium;
    assert_eq!(stadium.len(), 1);
    assert_eq!((stadium[0].frame, stadium[0].event, stadium[0].kind), (-50, 2, 4));
}

/// A Game Start too short to hold the players (a damaged payload table): an error, not a panic.
#[test]
fn a_short_game_start_is_an_error() {
    for size in [1u8, 3, 0x64, 0xD0] {
        let mut b = b"{U\x03raw[$U#l".to_vec();
        b.extend_from_slice(&(5 + 1 + u32::from(size)).to_be_bytes());
        b.extend_from_slice(&[PAYLOADS, 4, GAME_START, 0, size]);
        b.push(GAME_START);
        b.extend(std::iter::repeat_n(0, size.into()));
        assert!(read_frames_from_bytes(&b).is_err(), "{size}");
    }
}
