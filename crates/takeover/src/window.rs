//! Dolphin's window over the view of our window (X11): no borders, moved along with ours, on top
//! of it but not of other programs, and Dolphin's main window (menu and toolbar) out of sight.
//!
//! Done from outside, through the window manager: Dolphin has settings for where its window goes
//! but none for its borders.

use std::collections::HashSet;
use svr_core::msg::ViewSpot;
use x11rb::connection::Connection;
use x11rb::errors::ReplyOrIdError;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, EventMask, GrabMode, ModMask, PropMode,
    UNMAP_NOTIFY_EVENT, UnmapNotifyEvent, Window,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_ACTIVE_WINDOW,
        _NET_CLIENT_LIST,
        _NET_WM_PID,
        _NET_WM_NAME,
        _NET_WM_STATE,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STATE_SKIP_PAGER,
        _MOTIF_WM_HINTS,
        UTF8_STRING,
    }
}

const ESCAPE: u32 = 0xff1b;
/// "This request comes from the user", so the window manager lets the window have the focus.
const FROM_USER: u32 = 2;
/// `_NET_WM_STATE`: add.
const ADD: u32 = 1;
/// How often a window that isn't where it should be is moved again before giving up (a window
/// manager may have its own idea).
const TRIES: u32 = 40;

type Place = (i32, i32, u32, u32);

/// Keeps the windows of one Dolphin in place.
pub struct Placer {
    conn: RustConnection,
    root: Window,
    atoms: Atoms,
    pid: u32,
    spot: ViewSpot,
    /// Dolphin's main windows already put away.
    hidden: HashSet<Window>,
    game: Option<Window>,
    /// Where the game window was last asked to go, and how often.
    asked: Option<(Place, u32)>,
}

/// Dolphin's game window is called "Dolphin" until the game runs, then has its state in the title
/// ("… | JIT64 SC | OpenGL | …"). The main window has the version alone.
fn is_game(title: &str) -> bool {
    title == "Dolphin" || title.contains(" | ")
}

impl Placer {
    /// For the Dolphin with process id `pid`. `None` without an X server.
    pub fn new(pid: u32, spot: ViewSpot) -> Option<Self> {
        spot.x11_window?;
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots.get(screen)?.root;
        let atoms = Atoms::new(&conn).ok()?.reply().ok()?;
        Some(Self {
            conn,
            root,
            atoms,
            pid,
            spot,
            hidden: HashSet::new(),
            game: None,
            asked: None,
        })
    }

    pub fn set_spot(&mut self, spot: ViewSpot) {
        self.spot = spot;
    }

    /// Look for new windows and put them in place; call this often. Returns whether Escape was
    /// pressed in the game window.
    pub fn step(&mut self) -> bool {
        // A window can go away between two requests: whatever fails is tried again next time.
        let _ = self.find();
        let _ = self.follow();
        let mut escape = false;
        while let Ok(Some(event)) = self.conn.poll_for_event() {
            escape |= matches!(event, Event::KeyPress(_));
        }
        escape
    }

    fn number(&self, window: Window, property: u32) -> Result<Option<u32>, ReplyOrIdError> {
        let reply = self
            .conn
            .get_property(false, window, property, AtomEnum::CARDINAL, 0, 1)?
            .reply()?;
        Ok(reply.value32().and_then(|mut v| v.next()))
    }

    fn title(&self, window: Window) -> Result<String, ReplyOrIdError> {
        for (property, kind) in [
            (self.atoms._NET_WM_NAME, self.atoms.UTF8_STRING),
            (AtomEnum::WM_NAME.into(), AtomEnum::STRING.into()),
        ] {
            let reply = self
                .conn
                .get_property(false, window, property, kind, 0, 256)?
                .reply()?;
            if !reply.value.is_empty() {
                return Ok(String::from_utf8_lossy(&reply.value).into_owned());
            }
        }
        Ok(String::new())
    }

    fn find(&mut self) -> Result<(), ReplyOrIdError> {
        let list = self
            .conn
            .get_property(
                false,
                self.root,
                self.atoms._NET_CLIENT_LIST,
                AtomEnum::WINDOW,
                0,
                4096,
            )?
            .reply()?;
        let windows: Vec<Window> = list.value32().map(Iterator::collect).unwrap_or_default();
        if self.game.is_some_and(|g| !windows.contains(&g)) {
            self.game = None;
        }
        for w in windows {
            if self.game == Some(w)
                || self.hidden.contains(&w)
                || !matches!(self.number(w, self.atoms._NET_WM_PID), Ok(Some(p)) if p == self.pid)
            {
                continue;
            }
            // The main window stays until there is a game window: if the game can't start,
            // Dolphin's message has something to belong to.
            let Ok(title) = self.title(w) else { continue };
            if is_game(&title) {
                self.adopt(w)?;
            } else if self.game.is_some() && !title.is_empty() {
                self.hide(w)?;
            }
        }
        Ok(())
    }

    /// Take the borders off the game window, tie it to ours and give it the focus.
    fn adopt(&mut self, window: Window) -> Result<(), ReplyOrIdError> {
        let Some(ours) = self.spot.x11_window else {
            return Ok(());
        };
        let c = &self.conn;
        let a = &self.atoms;
        // Flags: "the decorations field counts"; decorations: none.
        let hints = [2, 0, 0, 0, 0];
        c.change_property32(
            PropMode::REPLACE,
            window,
            a._MOTIF_WM_HINTS,
            a._MOTIF_WM_HINTS,
            &hints,
        )?;
        c.change_property32(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_TRANSIENT_FOR,
            AtomEnum::WINDOW,
            &[ours],
        )?;
        let state = [
            ADD,
            a._NET_WM_STATE_SKIP_TASKBAR,
            a._NET_WM_STATE_SKIP_PAGER,
            FROM_USER,
            0,
        ];
        self.tell_wm(window, a._NET_WM_STATE, state)?;
        self.tell_wm(window, a._NET_ACTIVE_WINDOW, [FROM_USER, 0, 0, 0, 0])?;
        self.grab_escape(window)?;
        self.conn.flush()?;
        self.game = Some(window);
        self.asked = None;
        Ok(())
    }

    fn tell_wm(&self, window: Window, what: u32, data: [u32; 5]) -> Result<(), ReplyOrIdError> {
        let event = ClientMessageEvent::new(32, window, what, data);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.conn.send_event(false, self.root, mask, event)?;
        Ok(())
    }

    /// Get Escape while the game window has the focus (and only then).
    fn grab_escape(&self, window: Window) -> Result<(), ReplyOrIdError> {
        let setup = self.conn.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let count = last.saturating_sub(first).saturating_add(1);
        let map = self.conn.get_keyboard_mapping(first, count)?.reply()?;
        let per_key = usize::from(map.keysyms_per_keycode.max(1));
        for (code, syms) in (first..=last).zip(map.keysyms.chunks(per_key)) {
            if syms.first() == Some(&ESCAPE) {
                self.conn.grab_key(
                    false,
                    window,
                    ModMask::ANY,
                    code,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )?;
            }
        }
        Ok(())
    }

    /// Take a window off the screen the way a program does it itself (ICCCM 4.1.4).
    fn hide(&mut self, window: Window) -> Result<(), ReplyOrIdError> {
        self.conn.unmap_window(window)?;
        let event = UnmapNotifyEvent {
            response_type: UNMAP_NOTIFY_EVENT,
            sequence: 0,
            event: self.root,
            window,
            from_configure: false,
        };
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.conn.send_event(false, self.root, mask, event)?;
        self.conn.flush()?;
        self.hidden.insert(window);
        Ok(())
    }

    fn place_of(&self, window: Window) -> Result<Place, ReplyOrIdError> {
        let at = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)?
            .reply()?;
        let size = self.conn.get_geometry(window)?.reply()?;
        Ok((
            at.dst_x.into(),
            at.dst_y.into(),
            size.width.into(),
            size.height.into(),
        ))
    }

    /// Move the game window to where the view is now.
    fn follow(&mut self) -> Result<(), ReplyOrIdError> {
        let (Some(game), Some(ours)) = (self.game, self.spot.x11_window) else {
            return Ok(());
        };
        let (x, y, ..) = self.place_of(ours)?;
        let [dx, dy] = self.spot.offset;
        let [w, h] = self.spot.size;
        let want = (x + dx, y + dy, w.max(1), h.max(1));
        if self.place_of(game)? == want {
            return Ok(());
        }
        let tries = match self.asked {
            Some((place, n)) if place == want => n,
            _ => 0,
        };
        if tries < TRIES {
            let to = ConfigureWindowAux::new()
                .x(want.0)
                .y(want.1)
                .width(want.2)
                .height(want.3);
            self.conn.configure_window(game, &to)?;
            self.conn.flush()?;
            self.asked = Some((want, tries + 1));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_games_window_by_its_title() {
        assert!(is_game(
            "Faster Melee - Slippi (3.7.0) - Playback | JIT64 SC | OpenGL | HLE | FPS: 60 - VPS: 60 - 100%"
        ));
        assert!(is_game("Dolphin"));
        assert!(!is_game("Faster Melee - Slippi (3.7.0) - Playback"));
        assert!(!is_game(""));
    }
}
