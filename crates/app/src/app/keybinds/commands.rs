//! The command registry: every command a key can trigger, with its stable id, label, where it
//! applies, and its default key. Keys, buttons and menus all name commands from here.

use super::chord::KeyChord;
use eframe::egui::Key;

/// Something the user can ask for with a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CommandId {
    // Playback
    TogglePlay,
    SkipBack,
    SkipForward,
    NudgeBack,
    NudgeForward,
    StepBack,
    StepForward,
    Slower,
    Faster,
    NormalSpeed,
    ToggleMute,
    // View
    Fullscreen,
    SidePanel,
    SwitchSource,
    Presentation,
    Back,
    // Drawing
    ToggleDrawMode,
    ToggleDrawings,
    ToolPen,
    ToolArrow,
    ToolLine,
    ToolRectangle,
    ToolEllipse,
    ToolText,
    ToolEraser,
    Undo,
    Redo,
    ClearLayer,
    // Markers and events
    AddMarker,
    NextMarker,
    PreviousMarker,
    BindDrawings,
    NextEvent,
    PreviousEvent,
    TakeOver,
    // App
    SaveSession,
    SaveSessionAs,
    OpenSession,
    NextTab,
    PreviousTab,
    CloseTab,
    Shortcuts,
}

/// Where a command's key works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Everywhere.
    Global,
    /// While a replay is shown.
    Viewer,
    /// While a replay is shown in draw mode.
    Draw,
}

/// Headings of the cheat sheet and the shortcuts window, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Playback,
    View,
    Drawing,
    Markers,
    App,
}

impl Group {
    pub const ALL: [Group; 5] = [
        Group::Playback,
        Group::View,
        Group::Drawing,
        Group::Markers,
        Group::App,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Group::Playback => "Playback",
            Group::View => "View",
            Group::Drawing => "Drawing",
            Group::Markers => "Markers and events",
            Group::App => "Tabs and app",
        }
    }
}

/// What the registry knows about one command.
#[derive(Clone, Copy, Debug)]
pub struct CommandDef {
    pub cmd: CommandId,
    /// Stable id used in the settings file (`keybind_overrides`). Never rename one.
    pub id: &'static str,
    pub label: &'static str,
    pub group: Group,
    pub scope: Scope,
    pub default: Option<KeyChord>,
    /// Whether holding the key repeats the command (stepping, skipping), or it fires once per
    /// press (toggles).
    pub repeats: bool,
    /// `false` until the step that builds the feature lands (the key is reserved and listed,
    /// but does nothing yet).
    pub available: bool,
}

const fn def(
    cmd: CommandId,
    id: &'static str,
    label: &'static str,
    group: Group,
    scope: Scope,
    default: Option<KeyChord>,
) -> CommandDef {
    CommandDef {
        cmd,
        id,
        label,
        group,
        scope,
        default,
        repeats: false,
        available: true,
    }
}

const fn repeating(mut d: CommandDef) -> CommandDef {
    d.repeats = true;
    d
}

const fn later(mut d: CommandDef) -> CommandDef {
    d.available = false;
    d
}

const fn key(k: Key) -> Option<KeyChord> {
    Some(KeyChord::new(k))
}

const fn shift(k: Key) -> Option<KeyChord> {
    Some(KeyChord::shift(k))
}

const fn ctrl(k: Key) -> Option<KeyChord> {
    Some(KeyChord::ctrl(k))
}

use CommandId as C;
use Group as G;
use Scope as S;

/// Every command, in display order within its group (plan 2.4's default table).
#[rustfmt::skip]
pub const COMMANDS: &[CommandDef] = &[
    def(C::TogglePlay, "viewer.togglePlay", "Play / pause", G::Playback, S::Viewer, key(Key::Space)),
    repeating(def(C::SkipBack, "viewer.skipBack", "Back 10 seconds", G::Playback, S::Viewer, key(Key::ArrowLeft))),
    repeating(def(C::SkipForward, "viewer.skipForward", "Forward 10 seconds", G::Playback, S::Viewer, key(Key::ArrowRight))),
    repeating(def(C::NudgeBack, "viewer.nudgeBack", "Back 1 second", G::Playback, S::Viewer, shift(Key::ArrowLeft))),
    repeating(def(C::NudgeForward, "viewer.nudgeForward", "Forward 1 second", G::Playback, S::Viewer, shift(Key::ArrowRight))),
    repeating(def(C::StepBack, "viewer.stepBack", "Previous frame (pauses)", G::Playback, S::Viewer, key(Key::Comma))),
    repeating(def(C::StepForward, "viewer.stepForward", "Next frame (pauses)", G::Playback, S::Viewer, key(Key::Period))),
    def(C::Slower, "viewer.slower", "Slower", G::Playback, S::Viewer, key(Key::OpenBracket)),
    def(C::Faster, "viewer.faster", "Faster", G::Playback, S::Viewer, key(Key::CloseBracket)),
    def(C::NormalSpeed, "viewer.normalSpeed", "Normal speed (1×)", G::Playback, S::Viewer, key(Key::Backslash)),
    def(C::ToggleMute, "viewer.toggleMute", "Mute / unmute the HQ video", G::Playback, S::Viewer, shift(Key::M)),
    def(C::Fullscreen, "viewer.fullscreen", "Fullscreen", G::View, S::Viewer, key(Key::F)),
    def(C::SidePanel, "viewer.sidePanel", "Show / hide the side panel", G::View, S::Viewer, None),
    def(C::SwitchSource, "viewer.switchSource", "Switch 2D / HQ video", G::View, S::Viewer, key(Key::V)),
    def(C::Presentation, "viewer.presentation", "Presentation mode", G::View, S::Viewer, key(Key::P)),
    def(C::Back, "app.back", "Leave fullscreen, draw or presentation mode", G::View, S::Global, key(Key::Escape)),
    def(C::ToggleDrawMode, "draw.toggleMode", "Draw mode (pauses)", G::Drawing, S::Viewer, key(Key::D)),
    def(C::ToggleDrawings, "draw.toggleVisible", "Show / hide all drawings", G::Drawing, S::Viewer, key(Key::H)),
    def(C::ToolPen, "draw.toolPen", "Pen", G::Drawing, S::Draw, key(Key::Num1)),
    def(C::ToolArrow, "draw.toolArrow", "Arrow", G::Drawing, S::Draw, key(Key::Num2)),
    def(C::ToolLine, "draw.toolLine", "Line", G::Drawing, S::Draw, key(Key::Num3)),
    def(C::ToolRectangle, "draw.toolRectangle", "Rectangle", G::Drawing, S::Draw, key(Key::Num4)),
    def(C::ToolEllipse, "draw.toolEllipse", "Ellipse", G::Drawing, S::Draw, key(Key::Num5)),
    def(C::ToolText, "draw.toolText", "Text", G::Drawing, S::Draw, key(Key::Num6)),
    def(C::ToolEraser, "draw.toolEraser", "Eraser", G::Drawing, S::Draw, key(Key::Num7)),
    repeating(def(C::Undo, "draw.undo", "Undo", G::Drawing, S::Viewer, ctrl(Key::Z))),
    repeating(def(C::Redo, "draw.redo", "Redo", G::Drawing, S::Viewer, Some(KeyChord::ctrl_shift(Key::Z)))),
    later(def(C::ClearLayer, "draw.clearLayer", "Clear the active layer here (asks first)", G::Drawing, S::Viewer, key(Key::Delete))),
    def(C::AddMarker, "marker.add", "Add a marker here", G::Markers, S::Viewer, key(Key::M)),
    repeating(def(C::NextMarker, "marker.next", "Next marker", G::Markers, S::Viewer, key(Key::N))),
    repeating(def(C::PreviousMarker, "marker.previous", "Previous marker", G::Markers, S::Viewer, shift(Key::N))),
    def(C::BindDrawings, "marker.bindDrawings", "Bind new drawings to the marker paused on", G::Markers, S::Viewer, key(Key::B)),
    repeating(def(C::NextEvent, "event.next", "Next event", G::Markers, S::Viewer, key(Key::E))),
    repeating(def(C::PreviousEvent, "event.previous", "Previous event", G::Markers, S::Viewer, shift(Key::E))),
    later(def(C::TakeOver, "viewer.takeOver", "Take over a player…", G::Markers, S::Viewer, key(Key::T))),
    def(C::SaveSession, "session.save", "Save session", G::App, S::Global, ctrl(Key::S)),
    def(C::SaveSessionAs, "session.saveAs", "Save session as…", G::App, S::Global, Some(KeyChord::ctrl_shift(Key::S))),
    def(C::OpenSession, "session.open", "Open session…", G::App, S::Global, ctrl(Key::O)),
    repeating(def(C::NextTab, "app.nextTab", "Next tab", G::App, S::Global, ctrl(Key::Tab))),
    repeating(def(C::PreviousTab, "app.previousTab", "Previous tab", G::App, S::Global, Some(KeyChord::ctrl_shift(Key::Tab)))),
    def(C::CloseTab, "app.closeTab", "Close tab", G::App, S::Global, ctrl(Key::W)),
    def(C::Shortcuts, "app.shortcuts", "Keyboard shortcuts", G::App, S::Global, key(Key::Questionmark)),
];

impl CommandId {
    pub fn def(self) -> &'static CommandDef {
        // Every command is in COMMANDS (checked by a test); fall back to the first to stay
        // panic-free.
        COMMANDS.iter().find(|d| d.cmd == self).unwrap_or(&COMMANDS[0])
    }

    pub fn from_id(id: &str) -> Option<Self> {
        COMMANDS.iter().find(|d| d.id == id).map(|d| d.cmd)
    }
}

impl Scope {
    /// Whether both scopes can be active at once (then the same key in both is a conflict).
    pub fn overlaps(self, other: Scope) -> bool {
        match (self, other) {
            (Scope::Global, _) | (_, Scope::Global) => true,
            // Draw mode is part of the viewer.
            (Scope::Viewer | Scope::Draw, Scope::Viewer | Scope::Draw) => true,
        }
    }

    /// More specific scopes win when a key is bound in several (draw mode over the viewer
    /// over global).
    pub fn specificity(self) -> u8 {
        match self {
            Scope::Global => 0,
            Scope::Viewer => 1,
            Scope::Draw => 2,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_and_every_command_is_listed_once() {
        let ids: HashSet<_> = COMMANDS.iter().map(|d| d.id).collect();
        assert_eq!(ids.len(), COMMANDS.len());
        let cmds: HashSet<_> = COMMANDS.iter().map(|d| d.cmd).collect();
        assert_eq!(cmds.len(), COMMANDS.len());
        for d in COMMANDS {
            assert_eq!(d.cmd.def().id, d.id);
            assert_eq!(CommandId::from_id(d.id), Some(d.cmd));
        }
        // Variants are numbered 0..n in declaration order and `Shortcuts` is the last one, so a
        // variant missing from COMMANDS makes these numbers disagree.
        let mut numbers: Vec<_> = COMMANDS.iter().map(|d| d.cmd as usize).collect();
        numbers.sort();
        assert_eq!(numbers, (0..COMMANDS.len()).collect::<Vec<_>>());
        assert_eq!(CommandId::Shortcuts as usize, COMMANDS.len() - 1);
    }

    #[test]
    fn defaults_match_the_plan() {
        let k = |c: CommandId| c.def().default.map(|k| k.to_setting());
        assert_eq!(k(C::TogglePlay).as_deref(), Some("Space"));
        assert_eq!(k(C::NudgeBack).as_deref(), Some("Shift+Left"));
        assert_eq!(k(C::Slower).as_deref(), Some("OpenBracket"));
        assert_eq!(k(C::NormalSpeed).as_deref(), Some("Backslash"));
        assert_eq!(k(C::Redo).as_deref(), Some("Ctrl+Shift+Z"));
        assert_eq!(k(C::ToolEraser).as_deref(), Some("7"));
        assert_eq!(k(C::NextTab).as_deref(), Some("Ctrl+Tab"));
        assert_eq!(k(C::PreviousTab).as_deref(), Some("Ctrl+Shift+Tab"));
        assert_eq!(k(C::Shortcuts).as_deref(), Some("Questionmark"));
        assert_eq!(k(C::SaveSession).as_deref(), Some("Ctrl+S"));
        assert_eq!(k(C::SaveSessionAs).as_deref(), Some("Ctrl+Shift+S"));
        assert_eq!(k(C::OpenSession).as_deref(), Some("Ctrl+O"));
    }
}
