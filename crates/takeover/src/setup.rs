//! The Dolphin user folder of take-overs: Slippi Launcher's playback settings, the controllers the
//! user set up for netplay, our codes and our keys. Written anew for each take-over; the user's own
//! Dolphin folders are only read.

use std::io;
use std::path::{Path, PathBuf};
use svr_core::msg::ViewSpot;
use svr_dolphin::comm::write_atomic;
use svr_dolphin::ini;
use svr_dolphin::userdir::{Profile, UserDir};

/// Values of `SIDevice<port>`: what is plugged into a port.
const STANDARD: &str = "6";
const ADAPTER: &str = "12";

/// The keyboard as Dolphin names it, and its names for some keys.
struct Keyboard {
    device: &'static str,
    start: &'static str,
    /// Up, down, left, right.
    arrows: [&'static str; 4],
    shift: &'static str,
    ctrl: &'static str,
}

const KEYBOARD: Keyboard = if cfg!(windows) {
    Keyboard {
        device: "DInput/0/Keyboard Mouse",
        start: "RETURN",
        arrows: ["UP", "DOWN", "LEFT", "RIGHT"],
        shift: "LSHIFT",
        ctrl: "LCONTROL",
    }
} else {
    Keyboard {
        device: "XInput2/0/Virtual core pointer",
        start: "Return",
        arrows: ["Up", "Down", "Left", "Right"],
        shift: "Shift_L",
        ctrl: "Control_L",
    }
};

/// What can play in a take-over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Controls {
    /// Ports (0-3) that read the GameCube adapter.
    pub adapter: Vec<u8>,
    /// Ports set up in Dolphin as another controller or keyboard.
    pub standard: Vec<u8>,
    /// The port our own keyboard controls were put on, when no other is set up.
    pub keyboard: Option<u8>,
    /// Dolphin's window has no borders, so also no close button.
    pub borderless: bool,
}

impl Controls {
    /// What to tell the user.
    pub fn notes(&self) -> Vec<String> {
        let ports = |p: &[u8]| {
            let names: Vec<String> = p.iter().map(|p| (p + 1).to_string()).collect();
            let s = if names.len() == 1 { "" } else { "s" };
            format!("port{s} {}", names.join(", "))
        };
        let mut out = Vec::new();
        if !self.adapter.is_empty() {
            out.push(format!(
                "GameCube adapter: {}. Plug the controller in first, and close Slippi Dolphin: only one \
                 program can use the adapter.",
                ports(&self.adapter)
            ));
        }
        if !self.standard.is_empty() {
            out.push(format!(
                "Controller or keyboard as set up in Slippi Dolphin: {}.",
                ports(&self.standard)
            ));
        }
        if self.keyboard.is_some() {
            out.push(
                "Without a controller, the keyboard plays: arrows move (left Shift = tilt), X = A, Z = B, C and \
                 S jump, D = Z, Q and W shield, I/J/K/L = C-stick, Enter = Start."
                    .into(),
            );
        }
        out.push(
            "In Dolphin's window: F1 goes back to the start of the take-over, F2 makes the current moment the \
             one F1 goes back to."
                .into(),
        );
        if self.borderless {
            out.push("Esc in Dolphin's window ends it.".into());
        }
        out
    }
}

/// The folders a take-over's settings come from.
pub struct Sources {
    /// Slippi Launcher's playback user folder.
    pub playback: Option<PathBuf>,
    /// Slippi Launcher's netplay user folder.
    pub netplay: Option<PathBuf>,
}

/// A file's text; empty if there is no such file.
fn read(path: &Path) -> io::Result<String> {
    match std::fs::read(path) {
        Ok(b) => Ok(String::from_utf8_lossy(&b).into_owned()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e),
    }
}

/// `text` with the user's controllers (`theirs` = the netplay `Dolphin.ini`, `pads` = its
/// `GCPadNew.ini`), and what they are. With no usable controller or keyboard set up besides the
/// adapter, a free port gets the keyboard, so there is always something to play with.
fn with_controllers(mut text: String, theirs: &str, mut pads: String) -> (String, String, Controls) {
    let mut controls = Controls {
        adapter: Vec::new(),
        standard: Vec::new(),
        keyboard: None,
        borderless: false,
    };
    for port in 0..4u8 {
        // Dolphin's own default is the adapter on every port.
        let key = format!("SIDevice{port}");
        let device = ini::get(theirs, "Core", &key).unwrap_or(ADAPTER);
        text = ini::set(&text, "Core", &key, device);
        let rumble = format!("AdapterRumble{port}");
        if let Some(v) = ini::get(theirs, "Core", &rumble) {
            text = ini::set(&text, "Core", &rumble, v);
        }
        match device {
            "0" => {}
            ADAPTER => controls.adapter.push(port),
            _ => {
                // A pipe is a program playing, not a person.
                let pad = ini::get(&pads, &format!("GCPad{}", port + 1), "Device");
                if pad.is_some_and(|d| !d.is_empty() && !d.starts_with("Pipe/")) {
                    controls.standard.push(port);
                }
            }
        }
    }
    if controls.standard.is_empty() {
        // The last port: controllers are tried in port order, so the adapter's go first.
        let port = 3;
        controls.adapter.retain(|p| *p != port);
        controls.keyboard = Some(port);
        text = ini::set(&text, "Core", &format!("SIDevice{port}"), STANDARD);
        pads = with_keyboard(&pads, &format!("GCPad{}", port + 1));
    }
    (text, pads, controls)
}

/// `pads` with Dolphin's default keyboard controls in `section` (which is replaced).
fn with_keyboard(pads: &str, section: &str) -> String {
    let k = KEYBOARD;
    let [up, down, left, right] = k.arrows;
    let mut skip = false;
    let mut out = String::new();
    for line in pads.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            skip = l.eq_ignore_ascii_case(&format!("[{section}]"));
        }
        if !skip {
            out.push_str(line);
            out.push('\n');
        }
    }
    let keys = [
        ("Device", k.device),
        ("Buttons/A", "X"),
        ("Buttons/B", "Z"),
        ("Buttons/X", "C"),
        ("Buttons/Y", "S"),
        ("Buttons/Z", "D"),
        ("Buttons/Start", k.start),
        ("Main Stick/Up", up),
        ("Main Stick/Down", down),
        ("Main Stick/Left", left),
        ("Main Stick/Right", right),
        ("Main Stick/Modifier", k.shift),
        ("Main Stick/Modifier/Range", "50.0"),
        ("C-Stick/Up", "I"),
        ("C-Stick/Down", "K"),
        ("C-Stick/Left", "J"),
        ("C-Stick/Right", "L"),
        ("C-Stick/Modifier", k.ctrl),
        ("C-Stick/Modifier/Range", "50.0"),
        ("Triggers/L", "Q"),
        ("Triggers/R", "W"),
        ("D-Pad/Up", "T"),
        ("D-Pad/Down", "G"),
        ("D-Pad/Left", "F"),
        ("D-Pad/Right", "H"),
    ];
    out.push_str(&format!("[{section}]\n"));
    for (key, value) in keys {
        out.push_str(&format!("{key} = {value}\n"));
    }
    out
}

/// Our hotkeys, and none of Dolphin's: playback Dolphin seeks with the arrow keys and pauses with
/// Space, which someone may be playing with. `remote` is the device our app presses keys on.
fn hotkeys(remote: &str) -> String {
    let kb = KEYBOARD.device;
    format!(
        "[Hotkeys1]\nDevice = {kb}\n\
         Keys/Save State Slot 1 = `{remote}:Button A` | `{kb}:F2`\n\
         Keys/Load State Slot 1 = `{remote}:Button B` | `{kb}:F1`\n"
    )
}

/// Set up `user` for a take-over with the codes in `game_settings`. `record_to`: also save what
/// happens as a replay there. `spot`: where Dolphin's window should open.
pub fn prepare(
    user: &UserDir,
    from: &Sources,
    game_settings: &str,
    remote: &str,
    record_to: Option<&Path>,
    spot: Option<&ViewSpot>,
) -> io::Result<Controls> {
    user.prepare(Profile::Watch, from.playback.as_deref())?;
    let config = user.root.join("Config");
    let path = config.join("Dolphin.ini");
    let mut text = read(&path)?;
    let record = if record_to.is_some() { "True" } else { "False" };
    for (section, key, value) in [
        ("Core", "EnableCheats", "True"),
        ("Core", "SlippiRegenerateReplays", record),
        ("Interface", "ShowSeekbar", "False"),
        // The controller also works while the coach has our window in front.
        ("Input", "BackgroundInput", "True"),
    ] {
        text = ini::set(&text, section, key, value);
    }
    if let Some(spot) = spot {
        text = ini::set(&text, "Display", "Fullscreen", "False");
        text = ini::set(&text, "Display", "RenderToMain", "False");
        text = ini::set(&text, "Display", "RenderWindowAutoSize", "False");
        let [w, h] = spot.size;
        text = ini::set(&text, "Display", "RenderWindowWidth", &w.to_string());
        text = ini::set(&text, "Display", "RenderWindowHeight", &h.to_string());
        if let Some([x, y]) = spot.screen {
            text = ini::set(&text, "Display", "RenderWindowXPos", &x.to_string());
            text = ini::set(&text, "Display", "RenderWindowYPos", &y.to_string());
        }
    }
    if let Some(dir) = record_to {
        text = ini::set(&text, "Core", "SlippiReplayRegenerateDir", &dir.to_string_lossy());
    }
    let mut theirs = String::new();
    let mut pads = String::new();
    if let Some(netplay) = &from.netplay {
        theirs = read(&netplay.join("Config").join("Dolphin.ini"))?;
        pads = read(&netplay.join("Config").join("GCPadNew.ini"))?;
    }
    let (text, pads, controls) = with_controllers(text, &theirs, pads);
    write_atomic(&path, text.as_bytes())?;
    write_atomic(&config.join("GCPadNew.ini"), pads.as_bytes())?;
    write_atomic(&config.join("Hotkeys.ini"), hotkeys(remote).as_bytes())?;
    write_atomic(
        &user.root.join("GameSettings").join("GALE01.ini"),
        game_settings.as_bytes(),
    )?;
    Ok(controls)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_adapter_and_the_keyboard_without_any_setup() {
        let (dolphin, pads, controls) = with_controllers(String::new(), "", String::new());
        assert_eq!(controls.adapter, [0, 1, 2]);
        assert_eq!(controls.standard, [] as [u8; 0]);
        assert_eq!(controls.keyboard, Some(3));
        assert_eq!(ini::get(&dolphin, "Core", "SIDevice0"), Some(ADAPTER));
        assert_eq!(ini::get(&dolphin, "Core", "SIDevice3"), Some(STANDARD));
        assert_eq!(ini::get(&pads, "GCPad4", "Buttons/A"), Some("X"));
        assert_eq!(controls.notes().len(), 3);
    }

    #[test]
    fn the_users_own_setup_is_kept() {
        let theirs = "[Core]\nSIDevice0 = 6\nSIDevice1 = 0\nSIDevice2 = 12\nAdapterRumble2 = False\n";
        let their_pads = "[GCPad1]\nDevice = SDL/0/Pad\nButtons/A = `Button 1`\n";
        let (dolphin, pads, controls) = with_controllers(
            "[Core]\nSIDevice0 = 12\nAdapterRumble2 = True\n".into(),
            theirs,
            their_pads.into(),
        );
        assert_eq!((controls.adapter, controls.standard), (vec![2, 3], vec![0]));
        assert_eq!(controls.keyboard, None);
        assert_eq!(pads, their_pads);
        assert_eq!(ini::get(&dolphin, "Core", "SIDevice0"), Some(STANDARD));
        assert_eq!(ini::get(&dolphin, "Core", "SIDevice1"), Some("0"));
        assert_eq!(ini::get(&dolphin, "Core", "AdapterRumble2"), Some("False"));
    }

    #[test]
    fn a_pipe_is_not_a_controller() {
        let theirs = "[Core]\nSIDevice3 = 6\n";
        let their_pads = "[GCPad4]\nDevice = Pipe/0/bot\nButtons/A = Button A\n[GCPad1]\nDevice = x\n";
        let (_, pads, controls) = with_controllers(String::new(), theirs, their_pads.into());
        assert_eq!(controls.keyboard, Some(3));
        assert_eq!(ini::get(&pads, "GCPad4", "Device"), Some(KEYBOARD.device));
        assert_eq!(pads.matches("[GCPad4]").count(), 1);
        assert_eq!(ini::get(&pads, "GCPad1", "Device"), Some("x"));
    }

    #[test]
    fn the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let netplay = dir.path().join("SlippiOnline");
        std::fs::create_dir_all(netplay.join("Config")).unwrap();
        std::fs::write(
            netplay.join("Config/Dolphin.ini"),
            "[Core]\nSIDevice0 = 6\nEnableCheats = False\n",
        )
        .unwrap();
        std::fs::write(
            netplay.join("Config/GCPadNew.ini"),
            "[GCPad1]\nDevice = SDL/0/Pad\n",
        )
        .unwrap();
        let user = UserDir::new(dir.path().join("ours"));
        let from = Sources {
            playback: None,
            netplay: Some(netplay.clone()),
        };
        let text = |name: &str| std::fs::read_to_string(user.root.join(name)).unwrap();

        let spot = ViewSpot {
            x11_window: None,
            offset: [0, 40],
            size: [900, 600],
            screen: Some([100, 140]),
        };
        let recorded = dir.path().join("rec");
        prepare(
            &user,
            &from,
            "[Gecko]\n",
            "Pipe/0/svr",
            Some(&recorded),
            Some(&spot),
        )
        .unwrap();
        let dolphin = text("Config/Dolphin.ini");
        assert_eq!(ini::get(&dolphin, "Core", "EnableCheats"), Some("True"));
        assert_eq!(
            ini::get(&dolphin, "Core", "SlippiRegenerateReplays"),
            Some("True")
        );
        assert_eq!(ini::get(&dolphin, "Display", "RenderWindowYPos"), Some("140"));
        assert_eq!(ini::get(&dolphin, "Display", "RenderWindowWidth"), Some("900"));
        assert_eq!(text("GameSettings/GALE01.ini"), "[Gecko]\n");
        assert!(text("Config/Hotkeys.ini").contains("`Pipe/0/svr:Button A`"));

        // The next one starts over: another controller, no recording.
        std::fs::remove_dir_all(&netplay).unwrap();
        let controls = prepare(&user, &from, "[Gecko]\nx\n", "Pipe/0/svr", None, None).unwrap();
        assert_eq!(controls.keyboard, Some(3));
        let dolphin = text("Config/Dolphin.ini");
        assert_eq!(ini::get(&dolphin, "Core", "SIDevice0"), Some(ADAPTER));
        assert_eq!(
            ini::get(&dolphin, "Core", "SlippiRegenerateReplays"),
            Some("False")
        );
        assert_eq!(text("GameSettings/GALE01.ini"), "[Gecko]\nx\n");
    }
}
