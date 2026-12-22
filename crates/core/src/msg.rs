//! The UI ⇄ service message contract. The UI thread never blocks: it sends a [`Command`] to the
//! background services and receives [`Event`]s, then repaints. One enum pair per service; add a
//! variant to [`Command`] / [`Event`] when a step adds a service (indexer 1.2, analysis 5.x,
//! Dolphin 6.x, take-over 7.x).

use crate::settings::{ReplayDir, ReplayDirStatus, Settings};
use crate::types::{Frame, LibraryEntry};
pub use crate::types::{Reaction, TakeOverRole};
use std::path::PathBuf;

/// UI → services.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Settings(SettingsCommand),
    Index(IndexCommand),
    Dolphin(DolphinCommand),
    TakeOver(TakeOverCommand),
    /// Stop all services (sent when the app closes).
    Shutdown,
}

/// Services → UI.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Settings(SettingsEvent),
    Index(IndexEvent),
    Dolphin(DolphinEvent),
    TakeOver(TakeOverEvent),
}

// Sent once per settings change, so the size of `Update` doesn't matter (and boxing would change the API).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsCommand {
    /// Ask for the current settings; answered with [`SettingsEvent::Loaded`].
    Get,
    /// Replace the settings. They are sanitized, saved atomically, and echoed back with
    /// [`SettingsEvent::Loaded`] so every view shows what was actually stored.
    Update(Settings),
    /// Count the replays in every configured folder again; answered with one
    /// [`SettingsEvent::ReplayDirChecked`] per folder. The service also does this by itself after
    /// every [`SettingsEvent::Loaded`].
    CheckReplayDirs,
}

// Like `SettingsCommand`: sent once per settings change, and boxing would change the API.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum SettingsEvent {
    Loaded {
        settings: Settings,
        /// Problems found while loading or saving that the user should know about (e.g. the file
        /// was corrupt and has been backed up and reset). Empty when all is well.
        warnings: Vec<String>,
    },
    /// Saving failed; the settings in memory are unchanged.
    SaveFailed(String),
    /// What's on disk for one replay folder. Counting runs off the settings thread, so these
    /// arrive after `Loaded`, one per folder.
    ReplayDirChecked { dir: ReplayDir, status: ReplayDirStatus },
}

#[derive(Clone, Debug, PartialEq)]
pub enum IndexCommand {
    /// Index these folders. The settings service sends this whenever the folder list changes,
    /// so the UI never needs to.
    SetDirs(Vec<ReplayDir>),
    /// Look at every folder again (e.g. after a drive was plugged back in).
    Rescan,
    /// Read this library replay whole and correct its entry. Scans read only a replay's start
    /// and end, so damage in the middle shows only when the replay is opened; the app sends
    /// this then, so the list shows the real length and result.
    ReadWhole(PathBuf),
}

/// The library as the indexer sees it. The UI keeps a map path → [`LibraryEntry`]: `Reset`
/// replaces it, `Upserted` and `Removed` change it.
#[derive(Clone, Debug, PartialEq)]
pub enum IndexEvent {
    /// Every replay in the configured folders that is already known (from the cache). Sent at
    /// the start of each scan; files that still need reading follow as `Upserted`.
    Reset(Vec<LibraryEntry>),
    /// New or changed files.
    Upserted(Vec<LibraryEntry>),
    /// Files that are gone.
    Removed(Vec<PathBuf>),
    /// `done` of `total` files read in the current scan; `done == total` means idle.
    Progress { done: usize, total: usize },
    /// Something the user should know (e.g. the cache can't be written); indexing goes on.
    Warning(String),
}

/// Slippi playback Dolphin (6.1). The paths are the settings' overrides; `None` means
/// auto-detect (Slippi Launcher's install and its `Settings` file).
#[derive(Clone, Debug, PartialEq)]
pub enum DolphinCommand {
    /// Find Dolphin and check the ISO; answered with [`DolphinEvent::Status`] (twice for a plain
    /// ISO: once after its header was read, again once its hash is known).
    Check {
        dolphin: Option<PathBuf>,
        iso: Option<PathBuf>,
    },
    /// Show `replay` in playback Dolphin from `frame` on. A Dolphin this app started that is still
    /// open is reused (it jumps in about a second). Answered with `Opened` or `OpenFailed`.
    Open {
        replay: PathBuf,
        frame: Frame,
        dolphin: Option<PathBuf>,
        iso: Option<PathBuf>,
    },
    /// Render `replay` (the whole game) to a video in the render cache (6.2). Renders run one at
    /// a time, in the order asked; a replay already rendered is answered at once. Answered with
    /// [`DolphinEvent::Render`] updates.
    Render {
        replay: PathBuf,
        dolphin: Option<PathBuf>,
        iso: Option<PathBuf>,
        /// Run Dolphin where its window can't be seen (Linux: a virtual X server, slower).
        hidden: bool,
    },
    /// Stop rendering `replay` (or take it off the queue).
    CancelRender { replay: PathBuf },
    /// How much the render cache holds; answered with [`DolphinEvent::RenderCache`].
    RenderCacheUsage,
    /// Delete every rendered video (not one being made); answered with `RenderCache`.
    ClearRenderCache,
    /// Whether the render cache has a video of `replay` (made in an earlier run): answered with
    /// [`DolphinEvent::RenderLookup`] (6.4).
    FindRender { replay: PathBuf },
}

#[derive(Clone, Debug, PartialEq)]
pub enum DolphinEvent {
    Status(DolphinStatus),
    Opened {
        replay: PathBuf,
        frame: Frame,
        /// A running Dolphin was told to jump instead of starting a new one.
        reused: bool,
    },
    OpenFailed(OpenProblem),
    /// A render's progress or outcome (6.2).
    Render {
        replay: PathBuf,
        state: RenderState,
    },
    RenderCache(RenderCacheUsage),
    /// The answer to [`DolphinCommand::FindRender`]: the video and its sidecar, if there is one.
    RenderLookup {
        replay: PathBuf,
        video: Option<(PathBuf, RenderInfo)>,
    },
}

/// Where a render is (6.2).
#[derive(Clone, Debug, PartialEq)]
pub enum RenderState {
    /// Waiting for the renders before it.
    Queued,
    /// Dolphin is starting.
    Starting,
    /// Dolphin is playing the game into a frame dump, in real time; `frame` is the one shown.
    Dumping {
        frame: Frame,
        last: Frame,
    },
    /// The dump is being checked and turned into the final video.
    Encoding {
        done: u32,
        total: u32,
    },
    Done {
        video: PathBuf,
        info: RenderInfo,
    },
    Failed(String),
    Cancelled,
}

/// What a rendered video holds; saved next to it as JSON (R1's sidecar). Video frame `k` shows
/// replay frame `start_frame + k`.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderInfo {
    pub start_frame: Frame,
    pub frame_count: u32,
    pub fps: u32,
    /// Dolphin showed every frame once, in order, and the dump had the frames expected.
    pub verified: bool,
    /// Frames at the start that Dolphin doesn't dump, filled with a copy of the first one.
    #[serde(default)]
    pub padded_head: u32,
    /// Frames at the end (the frozen "GAME!" screen) filled with a copy of the last one.
    #[serde(default)]
    pub padded_tail: u32,
}

/// The render cache's contents.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RenderCacheUsage {
    pub videos: u32,
    pub bytes: u64,
    /// Clearing it failed.
    pub error: Option<String>,
}

/// What the app found for Dolphin and the ISO.
#[derive(Clone, Debug, PartialEq)]
pub struct DolphinStatus {
    pub dolphin: DolphinFound,
    pub iso: IsoStatus,
}

#[derive(Clone, Debug, PartialEq)]
pub enum DolphinFound {
    Found {
        path: PathBuf,
        /// Found in Slippi Launcher's install rather than set by the user.
        auto: bool,
    },
    /// Nothing set and nothing in these folders.
    NotFound { searched: Vec<PathBuf> },
    /// Set by the user but not usable.
    Invalid { path: PathBuf, reason: String },
}

#[derive(Clone, Debug, PartialEq)]
pub enum IsoStatus {
    /// No ISO set, and Slippi Launcher's settings name none.
    NotSet,
    /// The file can't be read (missing, no permission, too short).
    Unreadable { path: PathBuf, reason: String },
    /// Not Melee NTSC 1.02 (`found` is e.g. "GALE01 revision 0" or "a Wii/RVZ image").
    Wrong { path: PathBuf, found: String },
    /// Melee NTSC 1.02. `vanilla`: `None` until the hash is known (or can't be, for a compressed
    /// image), then whether it is the unmodified dump.
    Ok {
        path: PathBuf,
        auto: bool,
        vanilla: Option<bool>,
    },
}

impl IsoStatus {
    pub fn usable_path(&self) -> Option<&PathBuf> {
        match self {
            IsoStatus::Ok { path, .. } => Some(path),
            _ => None,
        }
    }
}

/// Why "Open in Dolphin" didn't happen.
#[derive(Clone, Debug, PartialEq)]
pub enum OpenProblem {
    NoDolphin(DolphinFound),
    /// No usable ISO: the UI asks the user for one.
    NoIso(IsoStatus),
    /// Dolphin couldn't be started or its files written.
    Failed(String),
}

/// Play on from a frame of a replay.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeOver {
    pub replay: PathBuf,
    /// The first frame the controller plays.
    pub frame: Frame,
    /// Frames of the replay shown before that, to get ready.
    pub lead_in: u32,
    /// By port (0 = P1). Ports nobody plays on are ignored.
    pub roles: [TakeOverRole; 4],
    /// Use this controller port (0-3) for [`TakeOverRole::You`] instead of the first plugged in.
    pub controller: Option<u8>,
    /// For the players that react.
    pub reaction: Reaction,
}

/// Where the view is, for putting Dolphin's window over it. In pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewSpot {
    /// Our window's X11 id, if it is an X11 window.
    pub x11_window: Option<u32>,
    /// The view's corner inside our window.
    pub offset: [i32; 2],
    pub size: [u32; 2],
    /// The view's corner on the screen, where that can be known.
    pub screen: Option<[i32; 2]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TakeOverCommand {
    /// Start it (a take-over still running is closed first). The paths are the settings'
    /// overrides, as in [`DolphinCommand`].
    Start {
        setup: TakeOver,
        dolphin: Option<PathBuf>,
        iso: Option<PathBuf>,
        /// Put Dolphin's window here instead of where it opens by itself.
        spot: Option<ViewSpot>,
    },
    /// The view moved inside our window or changed size.
    Place(ViewSpot),
    /// Go back to the start of the lead-in, like the key in Dolphin's window does.
    Again,
    /// Close the take-over's Dolphin.
    Stop,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TakeOverEvent {
    /// Dolphin is starting and running through the replay up to the lead-in. `notes` are for the
    /// user: which controller plays and which keys do what.
    Starting {
        setup: TakeOver,
        notes: Vec<String>,
    },
    /// The lead-in is on screen. `again`: whether the retry point was saved.
    Running {
        again: bool,
    },
    /// Dolphin was closed.
    Ended,
    Failed(OpenProblem),
}
