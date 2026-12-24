//! Replay reader: peppi wrapper with a lenient fallback for truncated/corrupt replays (plan step 0.4).
//!
//! Every replay slippi-js can read, this reads too, and nothing here can crash the app:
//! - A pre-scan ([`scan`]) checks the event stream with the same rules peppi `assert`s on. Damaged
//!   replays are cut after their last complete frame and parsed from that repaired copy, flagged
//!   with a [`Damage`].
//! - Game-end methods peppi doesn't know are read as [`EndMethod::Unknown`].
//! - Every peppi call runs under `catch_unwind` as a last line of defence.
//! - Netplay rollbacks are resolved like slippi-js does: the last version of each frame wins, so
//!   [`Replay::row`] gives exactly one row per frame index.
//!
//! The rest of the app reads replays only through this crate, never through peppi directly.

#![forbid(unsafe_code)]

pub mod items;
mod scan;
pub mod stage_events;

pub use peppi;
pub use scan::PortEnd;

use peppi::frame::Rollbacks;
use peppi::game::immutable::Game;
use peppi::io::slippi::de::Opts;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use svr_core::Frame;

/// Frame numbers above this are treated as corruption (≈ 11.5 hours of play).
pub const MAX_PLAUSIBLE_FRAME: i32 = 60 * 60 * 60 * 12;

/// Why a replay's frames end early.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Damage {
    /// The file stops mid-game (an unfinished recording). Frames up to the cut are kept.
    Truncated { valid_bytes: usize },
    /// Bytes in the middle of the file are garbage. Frames before them are kept.
    Corrupt {
        at_byte: usize,
        valid_bytes: usize,
        reason: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndMethod {
    Unresolved,
    Time,
    /// A player lost all stocks.
    Game,
    Resolved,
    /// LRAS (someone quit).
    NoContest,
    /// A method peppi doesn't know (seen: 4, 9 in Home-Run Contest and similar modes).
    Unknown(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameEnd {
    pub method: EndMethod,
    /// Port index (0 = P1) of the player who quit with LRAS, if known.
    pub lras_initiator: Option<u8>,
    /// `(port index, placement)` with placement 0 = winner (Slippi ≥ 3.13).
    pub placements: Option<Vec<(u8, u8)>>,
}

/// What reading found out about the file itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReadReport {
    pub damage: Option<Damage>,
    /// False for the fast header-only summary: damage inside the frames is then unknown.
    pub frames_checked: bool,
}

/// Everything about a replay except the frame data.
#[derive(Clone, Debug)]
pub struct Summary {
    pub start: peppi::game::Start,
    pub end: Option<GameEnd>,
    pub metadata: Option<serde_json::Map<String, serde_json::Value>>,
    pub report: ReadReport,
}

/// A fully read replay: summary plus peppi's column arrays (arrow layout).
pub struct Replay {
    pub summary: Summary,
    /// peppi's frame columns. Rows include rolled-back frames; use [`Replay::row`] to find the
    /// row for a frame index.
    pub frames: peppi::frame::immutable::Frame,
    /// `rows[frame - FIRST_FRAME]` = row in `frames`, or `u32::MAX` if that frame is missing.
    rows: Vec<u32>,
}

#[derive(Debug)]
pub enum ReadError {
    Io(std::io::Error),
    /// Not a replay, or broken before the first frame (e.g. no Game Start).
    Invalid(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "couldn't read the file: {e}"),
            Self::Invalid(e) => write!(f, "unreadable replay: {e}"),
        }
    }
}

impl std::error::Error for ReadError {}

impl From<std::io::Error> for ReadError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// Run peppi, turning a panic into an error.
fn peppi_read(bytes: &[u8], opts: &Opts) -> Result<Game, String> {
    let result = catch_unwind(AssertUnwindSafe(|| {
        peppi::io::slippi::read(std::io::Cursor::new(bytes), Some(opts))
    }));
    match result {
        Ok(Ok(game)) => Ok(game),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("peppi panicked".into()),
    }
}

fn convert_end(end: &peppi::game::End, unknown_method: Option<u8>) -> GameEnd {
    use peppi::game::EndMethod as P;
    let method = match (unknown_method, end.method) {
        (Some(m), _) => EndMethod::Unknown(m),
        (None, P::Unresolved) => EndMethod::Unresolved,
        (None, P::Time) => EndMethod::Time,
        (None, P::Game) => EndMethod::Game,
        (None, P::Resolved) => EndMethod::Resolved,
        (None, P::NoContest) => EndMethod::NoContest,
    };
    GameEnd {
        method,
        lras_initiator: end.lras_initiator.flatten().map(|p| p as u8),
        placements: end
            .players
            .as_ref()
            .map(|ps| ps.iter().map(|p| (p.port as u8, p.placement)).collect()),
    }
}

/// What the lenient path found besides the game.
struct Lenient {
    game: Game,
    report: ReadReport,
    unknown_end_method: Option<u8>,
    last_frame: Option<Frame>,
    final_state: [Option<PortEnd>; 4],
}

/// Parse in-memory replay bytes with the lenient path. `frames: false` skips frame data.
fn read_lenient(bytes: &[u8], frames: bool) -> Result<Lenient, ReadError> {
    let scan = scan::scan(bytes).map_err(ReadError::Invalid)?;
    let opts = Opts {
        skip_frames: !frames && scan.is_sound(),
        ..Default::default()
    };
    // Retries: without the metadata (broken metadata after a fine stream), then with events
    // padded (events shorter than their version says; see `Scan::padded`).
    let first = peppi_read(&scan.cleaned(bytes, true), &opts);
    let mut game = match first {
        Ok(g) => g,
        Err(e) => peppi_read(&scan.cleaned(bytes, false), &opts)
            .or_else(|_| peppi_read(&scan.padded(bytes, true), &opts))
            .or_else(|_| peppi_read(&scan.padded(bytes, false), &opts))
            .map_err(|_| ReadError::Invalid(e))?,
    };
    if let Some(at) = scan.early_stage_events
        && let Some(v) = bytes.get(at - 1..at + 2)
    {
        game.start.slippi.version = peppi::io::slippi::Version(v[0], v[1], v[2]);
    }
    let report = ReadReport {
        damage: scan.damage.clone(),
        frames_checked: true,
    };
    Ok(Lenient {
        game,
        report,
        unknown_end_method: scan.unknown_end_method.map(|(_, m)| m),
        last_frame: scan.last_complete_frame,
        final_state: scan.final_state,
    })
}

fn summary_of(game: &Game, report: ReadReport, unknown_end_method: Option<u8>) -> Summary {
    Summary {
        start: game.start.clone(),
        end: game.end.as_ref().map(|e| convert_end(e, unknown_end_method)),
        metadata: game.metadata.clone(),
        report,
    }
}

/// Fast summary without frame data. Reads only the start and end of the file when it is sound
/// (≈ 25,000 replays per second warm in R0b); falls back to reading the whole file leniently.
///
/// The fast path doesn't look at the frames (`report.frames_checked == false`), so a replay whose
/// middle is corrupt but whose Game End is intact gets its real result here, while
/// [`read_frames`] stops at the damage and reports `end: None`.
pub fn read_summary(path: &Path) -> Result<Summary, ReadError> {
    let fast = catch_unwind(AssertUnwindSafe(|| -> Result<Game, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let opts = Opts {
            skip_frames: true,
            ..Default::default()
        };
        peppi::io::slippi::read(BufReader::new(file), Some(&opts)).map_err(|e| e.to_string())
    }));
    if let Ok(Ok(game)) = fast {
        return Ok(summary_of(
            &game,
            ReadReport {
                damage: None,
                frames_checked: false,
            },
            None,
        ));
    }
    let bytes = std::fs::read(path)?;
    let l = read_lenient(&bytes, false)?;
    Ok(summary_of(&l.game, l.report, l.unknown_end_method))
}

/// A summary plus how the game stood at its end: enough for a library list (winner, stock
/// difference, duration) without reading the frames.
#[derive(Clone, Debug)]
pub struct Overview {
    pub summary: Summary,
    /// The last complete frame (the game's length).
    pub last_frame: Option<Frame>,
    /// Stocks and percent of each port's player (not the Ice Climbers' follower) on `last_frame`.
    /// Indexed by port (0 = P1); `None` for unused ports.
    pub final_state: [Option<PortEnd>; 4],
}

/// How much of the file's end to read for the final state: one frame is < 2 KB even with
/// four Ice Climbers and many items.
const TAIL_BYTES: u64 = 16 * 1024;
const HEAD_BYTES: u64 = 4 * 1024;

/// Read the start and end of the file (fast path), or the whole file when it is damaged, being
/// written, or older than v3.0.
fn tail_overview(path: &Path) -> Option<(Frame, [Option<PortEnd>; 4])> {
    let mut f = File::open(path).ok()?;
    let mut head = Vec::new();
    (&mut f).take(HEAD_BYTES).read_to_end(&mut head).ok()?;
    let raw_end = scan::raw_end(&head)?;
    let start = (raw_end as u64).saturating_sub(TAIL_BYTES).max(head.len() as u64);
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    // (a file so short that its stream ends in what was read as the head has no tail)
    let len = (raw_end as u64).checked_sub(start)?;
    f.take(len).read_to_end(&mut tail).ok()?;
    if start + tail.len() as u64 != raw_end as u64 {
        return None;
    }
    scan::tail_state(&head, &tail, raw_end)
}

/// Summary and end state of a replay; see [`Overview`]. Reads only the start and end of sound
/// files (as [`read_summary`] does), the whole file otherwise.
pub fn read_overview(path: &Path) -> Result<Overview, ReadError> {
    let summary = read_summary(path)?;
    if !summary.report.frames_checked
        && let Some((frame, final_state)) = tail_overview(path)
    {
        // The tail read only counts if it found every player.
        let all = summary
            .start
            .players
            .iter()
            .all(|p| final_state.get(p.port as usize).is_some_and(Option::is_some));
        if all {
            return Ok(Overview {
                summary,
                last_frame: Some(frame),
                final_state,
            });
        }
    }
    read_whole_overview(path)
}

/// Like [`read_overview`], but always reads the whole file: finds damage in the middle of a
/// file whose start and end look sound (`read_overview` can't see it).
pub fn read_whole_overview(path: &Path) -> Result<Overview, ReadError> {
    let bytes = std::fs::read(path)?;
    let l = read_lenient(&bytes, false)?;
    Ok(Overview {
        summary: summary_of(&l.game, l.report, l.unknown_end_method),
        last_frame: l.last_frame,
        final_state: l.final_state,
    })
}

/// Read a replay with all frames.
pub fn read_frames(path: &Path) -> Result<Replay, ReadError> {
    let mut bytes = Vec::new();
    File::open(path)?.read_to_end(&mut bytes)?;
    read_frames_from_bytes(&bytes)
}

pub fn read_frames_from_bytes(bytes: &[u8]) -> Result<Replay, ReadError> {
    let l = read_lenient(bytes, true)?;
    let summary = summary_of(&l.game, l.report, l.unknown_end_method);
    let rows = frame_rows(&l.game.frames);
    Ok(Replay {
        summary,
        frames: l.game.frames,
        rows,
    })
}

/// Map each frame index to its last row (rollbacks resolved like slippi-js: the last one wins).
fn frame_rows(frames: &peppi::frame::immutable::Frame) -> Vec<u32> {
    let rolled_back = frames.rollbacks(Rollbacks::ExceptLast);
    let mut rows: Vec<u32> = Vec::new();
    for (row, id) in frames.id.values_iter().enumerate() {
        if rolled_back.get(row).copied().unwrap_or(false) {
            continue;
        }
        let Ok(idx) = usize::try_from(i64::from(*id) - i64::from(svr_core::consts::FIRST_FRAME)) else {
            continue;
        };
        if idx >= rows.len() {
            rows.resize(idx + 1, u32::MAX);
        }
        rows[idx] = u32::try_from(row).unwrap_or(u32::MAX);
    }
    rows
}

impl Replay {
    /// The row in `frames` holding frame `frame`, if the replay has it.
    pub fn row(&self, frame: Frame) -> Option<usize> {
        let idx = usize::try_from(i64::from(frame) - i64::from(svr_core::consts::FIRST_FRAME)).ok()?;
        self.rows
            .get(idx)
            .filter(|&&r| r != u32::MAX)
            .map(|&r| r as usize)
    }

    /// Number of distinct frames (rollbacks counted once).
    pub fn frame_count(&self) -> usize {
        self.rows.iter().filter(|&&r| r != u32::MAX).count()
    }

    pub fn first_frame(&self) -> Option<Frame> {
        self.rows
            .iter()
            .position(|&r| r != u32::MAX)
            .map(|i| svr_core::consts::FIRST_FRAME + i as Frame)
    }

    pub fn last_frame(&self) -> Option<Frame> {
        self.rows
            .iter()
            .rposition(|&r| r != u32::MAX)
            .map(|i| svr_core::consts::FIRST_FRAME + i as Frame)
    }
}
