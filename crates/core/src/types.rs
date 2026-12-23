//! The shared data model (plan §4). Steps 3.4 and 4.1 extend it; keep changes backwards compatible
//! (new fields get `#[serde(default)]`).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

/// A Slippi frame index. −123 is the first frame of every replay. The only time unit we store.
pub type Frame = i32;

/// A reference to a replay file: path plus content hash, so moved files can be found again (4.2).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayRef {
    pub path: PathBuf,
    /// Lower-case hex SHA-256 of the whole file.
    pub sha256: String,
    pub size: u64,
}

/// sRGB colour with alpha, 0–255 per channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const WHITE: Rgba = Rgba([255, 255, 255, 255]);
    pub const RED: Rgba = Rgba([230, 50, 50, 255]);
}

/// A point in viewport-normalised coordinates: (0, 0) top-left, (1, 1) bottom-right of the
/// source's aspect-ratio box, so drawings survive window resizes (3.1).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NPoint {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub id: Uuid,
    pub frame: Frame,
    pub label: String,
    pub color: Rgba,
    #[serde(default)]
    pub note: Option<String>,
    /// Run when playback reaches the frame (never on seeks), in order.
    #[serde(default)]
    pub actions: Vec<MarkerAction>,
    /// A take-over prepared here, started with one key (7.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take_over: Option<TakeOverPoint>,
}

/// Who plays a port during a take-over (7.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TakeOverRole {
    /// Keeps doing what the replay recorded, until the replay ends.
    #[default]
    Replay,
    /// The person taking over: the first controller plugged in.
    You,
    /// Freed from the replay: the next controller plugged in plays it, else it stands still.
    Free,
    /// Replays until the person taking over hits it, then goes by the `Reaction`.
    Reacts,
}

/// What a player that reacts does once hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Reaction {
    pub di: Di,
    pub tech: Tech,
    /// The game's CPU brings it back when it is off the stage.
    pub recover: bool,
    pub after: After,
}

impl Default for Reaction {
    fn default() -> Self {
        Self {
            di: Di::Random,
            tech: Tech::Random,
            recover: true,
            after: After::Escapes,
        }
    }
}

/// Where the stick is held while being launched, chosen anew for each hit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Di {
    #[default]
    Random,
    Away,
    Toward,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tech {
    /// In place, left, right, or missed.
    #[default]
    Random,
    /// In place, left or right.
    Always,
    Never,
}

/// What it does as soon as it can act again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum After {
    Nothing,
    /// Shields, or jumps when in the air, for a moment.
    #[default]
    Escapes,
    /// The game's CPU plays it (level 9).
    Fights,
}

/// How a take-over goes, wherever it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakeOverPoint {
    /// By port (0 = P1).
    pub roles: [TakeOverRole; 4],
    /// Frames of the replay shown before the controller plays.
    pub lead_in: u32,
    /// For the players that react.
    #[serde(default, skip_serializing_if = "is_default")]
    pub reaction: Reaction,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MarkerAction {
    Pause { auto_resume_after_ms: Option<u32> },
    ShowLayer { layer_id: Uuid },
    HideLayer { layer_id: Uuid },
    SetSpeed { speed: f32 },
}

/// Which view a layer was drawn over (the camera isn't the same in 2D, 3D and the video).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LayerSource {
    #[default]
    Any,
    TwoD,
    /// (11.2; layers drawn over the 3D view before that say `TwoD`)
    ThreeD,
    Video,
}

/// When a layer is shown (3.2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Visibility {
    Manual { visible: bool },
    Range { from: Frame, to: Frame },
    Marker { marker_id: Uuid, until: VisibleUntil },
}

impl Default for Visibility {
    fn default() -> Self {
        Visibility::Manual { visible: true }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VisibleUntil {
    /// Hidden again when playback resumes.
    Resume,
    NextMarker,
    Frame {
        frame: Frame,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub color: Rgba,
    /// Width in viewport-normalised units (fraction of the viewport height).
    pub width: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Shape {
    Pen {
        points: Vec<NPoint>,
        stroke: Stroke,
    },
    Line {
        from: NPoint,
        to: NPoint,
        stroke: Stroke,
    },
    Arrow {
        from: NPoint,
        to: NPoint,
        stroke: Stroke,
    },
    Rect {
        min: NPoint,
        max: NPoint,
        stroke: Stroke,
    },
    Ellipse {
        min: NPoint,
        max: NPoint,
        stroke: Stroke,
    },
    Text {
        at: NPoint,
        text: String,
        color: Rgba,
        size: f32,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnnotationLayer {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub source: LayerSource,
    #[serde(default)]
    pub visibility: Visibility,
    /// Switched off by the user (the layer panel's eye): hidden whatever `visibility` says,
    /// which is kept for when it is switched on again (3.2).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    #[serde(default)]
    pub shapes: Vec<Shape>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// What the viewer shows: the built-in 2D or 3D view, or the pre-rendered HQ video.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    #[default]
    TwoD,
    ThreeD,
    Video,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewState {
    pub frame: Frame,
    pub speed: f32,
    #[serde(default)]
    pub source: SourceKind,
    /// Event type ids (5.1 registry) shown in the timeline.
    #[serde(default)]
    pub enabled_event_types: Vec<String>,
    /// The app's display options for the tab (2D camera, HUD, side panel, marker switches …),
    /// which the core doesn't interpret. Unknown keys are kept as they are (4.1).
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub display: serde_json::Map<String, serde_json::Value>,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            frame: crate::consts::FIRST_FRAME,
            speed: 1.0,
            source: SourceKind::TwoD,
            enabled_event_types: Vec::new(),
            display: serde_json::Map::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ViewerTabState {
    pub id: Uuid,
    /// The title the tab showed when it was saved.
    pub title: String,
    /// `title` is a name the user gave the tab (else it was the automatic one) (4.1).
    #[serde(default, skip_serializing_if = "is_false")]
    pub custom_title: bool,
    pub replay: ReplayRef,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub layers: Vec<AnnotationLayer>,
    /// What the coach said about the verdicts on why each punish happened (9.7).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<VerdictReview>,
    #[serde(default)]
    pub view: ViewState,
}

/// The coach's word on one verdict of `svr_analysis::attribution` (9.2): it stands instead of the
/// detector's, also when a later version would say something else (9.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerdictReview {
    /// Which punish: the frame the verdict is about, and the punished player's port index.
    pub frame: Frame,
    pub port: u8,
    pub status: ReviewStatus,
    /// The class and subcategory ids that hold (for a dismissed one: what was dismissed).
    pub class: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcategory: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReviewStatus {
    /// The detector was right.
    Confirmed,
    /// It was something else.
    Changed,
    /// Not worth mentioning: left out of the timeline and the counts.
    Dismissed,
}

/// A saved review session (`.svrsession`; I/O and migrations in [`crate::session`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionFile {
    pub schema_version: u32,
    pub name: String,
    pub tabs: Vec<ViewerTabState>,
    /// Index into `tabs` of the tab that was shown; `None` = the Library (4.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tab: Option<usize>,
    /// RFC 3339 timestamps.
    pub created_at: String,
    pub updated_at: String,
}

/// Something that happened in a game, found by an event detector (5.1, `svr_analysis::events`).
/// Shown as timeline tracks (5.2) and turned into markers (5.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GameEvent {
    /// The event type's id in the registry (`svr_analysis::events::EVENT_TYPES`), e.g. `"edgeguard"`;
    /// the same ids as [`ViewState::enabled_event_types`].
    #[serde(rename = "type")]
    pub kind: String,
    pub frame_start: Frame,
    /// Last frame of an event that lasts (a punish, an edgeguard); `None` for a moment (a death).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_end: Option<Frame>,
    /// Port index (0 = P1) of the player who did it, if anyone did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_port: Option<u8>,
    /// Port index of the player it happened to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_port: Option<u8>,
    /// A short description for tooltips and marker labels, e.g. "Fox edgeguards Marth — success".
    pub label: String,
    /// Details that depend on the type (`result`, `hits`, `damage`, `move`, …).
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub data: serde_json::Map<String, serde_json::Value>,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn game_event_json_is_compact_and_round_trips() {
        let moment = GameEvent {
            kind: "stock-taken".into(),
            frame_start: 1234,
            frame_end: None,
            actor_port: Some(1),
            target_port: Some(0),
            label: "Falcon takes a stock from Puff".into(),
            data: serde_json::Map::new(),
        };
        let json = serde_json::to_string(&moment).unwrap();
        assert_eq!(
            json,
            r#"{"type":"stock-taken","frame_start":1234,"actor_port":1,"target_port":0,"label":"Falcon takes a stock from Puff"}"#
        );
        assert_eq!(serde_json::from_str::<GameEvent>(&json).unwrap(), moment);

        let mut data = serde_json::Map::new();
        data.insert("result".into(), "success".into());
        let span = GameEvent {
            kind: "edgeguard".into(),
            frame_end: Some(1300),
            data,
            ..moment
        };
        let back: GameEvent = serde_json::from_str(&serde_json::to_string(&span).unwrap()).unwrap();
        assert_eq!(back, span);
    }

    pub(crate) fn sample_tab() -> ViewerTabState {
        let marker_id = Uuid::new_v4();
        let layer_id = Uuid::new_v4();
        let stroke = Stroke {
            color: Rgba::RED,
            width: 0.004,
        };
        ViewerTabState {
            id: Uuid::new_v4(),
            title: "Fox vs Puff – FoD".into(),
            custom_title: true,
            replay: ReplayRef {
                path: "a/b.slp".into(),
                sha256: "ab".repeat(32),
                size: 123,
            },
            markers: vec![Marker {
                id: marker_id,
                frame: 1200,
                label: "edgeguard".into(),
                color: Rgba::WHITE,
                note: Some("look at the ledge".into()),
                actions: vec![
                    MarkerAction::Pause {
                        auto_resume_after_ms: None,
                    },
                    MarkerAction::ShowLayer { layer_id },
                    MarkerAction::SetSpeed { speed: 0.25 },
                ],
                take_over: None,
            }],
            layers: vec![AnnotationLayer {
                id: layer_id,
                name: "arrows".into(),
                source: LayerSource::TwoD,
                visibility: Visibility::Marker {
                    marker_id,
                    until: VisibleUntil::Resume,
                },
                hidden: false,
                shapes: vec![
                    Shape::Arrow {
                        from: NPoint { x: 0.1, y: 0.2 },
                        to: NPoint { x: 0.5, y: 0.5 },
                        stroke,
                    },
                    Shape::Text {
                        at: NPoint { x: 0.5, y: 0.1 },
                        text: "DI out".into(),
                        color: Rgba::WHITE,
                        size: 0.04,
                    },
                ],
            }],
            reviews: vec![VerdictReview {
                frame: 1200,
                port: 1,
                status: ReviewStatus::Changed,
                class: "decision".into(),
                subcategory: Some("whiffed-move".into()),
            }],
            view: ViewState {
                frame: 1200,
                speed: 0.5,
                source: SourceKind::Video,
                enabled_event_types: vec!["edgeguard".into()],
                display: serde_json::json!({"camera": "follow"})
                    .as_object()
                    .cloned()
                    .unwrap(),
            },
        }
    }

    #[test]
    fn session_round_trips_through_json() {
        let s = SessionFile {
            schema_version: 1,
            name: "lesson 1".into(),
            tabs: vec![sample_tab()],
            active_tab: Some(0),
            created_at: "2026-12-07T20:00:00Z".into(),
            updated_at: "2026-12-07T20:00:00Z".into(),
        };
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<SessionFile>(&json).unwrap(), s);
    }

    #[test]
    fn a_markers_take_over_is_optional() {
        let old = r#"{"id":"00000000-0000-0000-0000-000000000001","frame":60,"label":"a","color":[1,2,3,4]}"#;
        let mut m: Marker = serde_json::from_str(old).unwrap();
        assert_eq!(m.take_over, None);
        assert!(!serde_json::to_string(&m).unwrap().contains("take_over"));
        use TakeOverRole::{Free, Replay, You};
        m.take_over = Some(TakeOverPoint {
            roles: [You, Free, Replay, Replay],
            lead_in: 60,
            reaction: Reaction::default(),
        });
        let json = serde_json::to_string(&m).unwrap();
        assert!(json.contains(r#""take_over":{"roles":["you","free","replay","replay"],"lead_in":60}"#));
        assert_eq!(serde_json::from_str::<Marker>(&json).unwrap(), m);
        m.take_over = Some(TakeOverPoint {
            roles: [You, TakeOverRole::Reacts, Replay, Replay],
            lead_in: 60,
            reaction: Reaction {
                di: Di::Away,
                ..Reaction::default()
            },
        });
        let json = serde_json::to_string(&m).unwrap();
        assert!(
            json.contains(r#""reaction":{"di":"away","tech":"random","recover":true,"after":"escapes"}"#)
        );
        assert_eq!(serde_json::from_str::<Marker>(&json).unwrap(), m);
    }

    #[test]
    fn enums_are_tagged_with_kind() {
        let json = serde_json::to_value(MarkerAction::Pause {
            auto_resume_after_ms: Some(2000),
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({"kind": "pause", "auto_resume_after_ms": 2000})
        );
    }

    #[test]
    fn optional_fields_default_when_missing() {
        let json = serde_json::json!({
            "id": Uuid::nil(), "title": "t",
            "replay": {"path": "x.slp", "sha256": "00", "size": 1}
        });
        let tab: ViewerTabState = serde_json::from_value(json).unwrap();
        assert!(tab.markers.is_empty() && tab.layers.is_empty() && !tab.custom_title);
        assert!(tab.reviews.is_empty());
        assert_eq!(tab.view, ViewState::default());
    }
}

/// One file in the replay library (1.2): what the indexer found, as the browser (1.3) lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LibraryEntry {
    pub path: PathBuf,
    pub size: u64,
    /// File modification time, milliseconds since the Unix epoch.
    pub mtime_ms: i64,
    /// The replay, or why it can't be read (shown as "unreadable", never a crash).
    pub replay: Result<ReplaySummary, String>,
}

/// What the library list needs to know about a replay, read without its frames.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReplaySummary {
    /// When the game started (metadata `startAt`), ms since the Unix epoch. `None` for replays
    /// without metadata (unfinished recordings); show the file's mtime instead.
    pub played_at_ms: Option<i64>,
    /// Stage id (Melee's internal stage numbering, as in slippi-js `stageId`).
    pub stage: u16,
    /// The last complete frame; the game lasted `last_frame - FIRST_PLAYABLE_FRAME + 1` frames.
    pub last_frame: Option<Frame>,
    pub is_teams: bool,
    /// One per used port, in port order.
    pub players: Vec<PlayerSummary>,
    pub end: GameEndKind,
    /// Ports (0 = P1) of the winners; empty if there is none (draw, no contest with 3+ players,
    /// unfinished game). Teams: every player of the winning team.
    pub winners: Vec<u8>,
    /// Stocks the winning side had left minus the stocks of the best other side, e.g. `+2`.
    /// `None` without a winner or end state.
    pub stock_diff: Option<i8>,
    /// Slippi version that recorded it, e.g. `3.19.1`.
    pub version: String,
    pub mode: MatchMode,
    /// The file is cut short or corrupt: it can be watched up to the damage.
    pub damaged: Option<DamageKind>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerSummary {
    /// 0 = P1.
    pub port: u8,
    /// External character id (as in slippi-js `characterId`).
    pub character: u8,
    pub costume: u8,
    pub cpu: bool,
    /// Team colour id in teams mode.
    pub team: Option<u8>,
    /// Slippi Online display name and connect code (`ABCD#123`), if played online.
    pub display_name: Option<String>,
    pub connect_code: Option<String>,
    /// In-game name tag.
    pub name_tag: Option<String>,
    /// Stocks and percent on the last frame.
    pub final_stocks: Option<u8>,
    pub final_percent: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum GameEndKind {
    /// Someone (or a whole team) lost all stocks.
    Ko,
    Time,
    /// LRAS: `quitter` (port) pressed L+R+A+Start, if known.
    Quit {
        quitter: Option<u8>,
    },
    /// No Game End event: the recording stops (crash, disconnect, still being written).
    Unfinished,
    /// Game End with another method ("unresolved", or values only special modes write).
    Other {
        method: u8,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum MatchMode {
    Ranked,
    Unranked,
    Direct,
    Teams,
    /// Another Slippi Online mode id prefix.
    OtherOnline(String),
    /// Offline (console, local Dolphin) or a replay from before match ids (v3.14).
    Offline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DamageKind {
    /// The file stops mid-game.
    Truncated,
    /// Garbage bytes in the file.
    Corrupt,
}
