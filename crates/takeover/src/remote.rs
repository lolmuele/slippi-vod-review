//! Pressing Dolphin's save and load state hotkeys from here. Dolphin can read a controller from a
//! named pipe (made for bots); two hotkeys are bound to its buttons (`setup::hotkeys`).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::Duration;

/// How long a button is held: a few frames, so Dolphin sees it.
const HOLD: Duration = Duration::from_millis(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Save,
    Load,
}

impl Button {
    fn name(self) -> &'static str {
        match self {
            Button::Save => "A",
            Button::Load => "B",
        }
    }
}

/// Dolphin's name for the device.
pub const DEVICE: &str = if cfg!(windows) {
    // On Windows Dolphin makes the pipes itself, under fixed names.
    "Pipe/0/slippibot1"
} else {
    "Pipe/0/svr"
};

/// Our end of the pipe.
pub struct Remote {
    /// `None` on Windows until Dolphin made it.
    pipe: Option<File>,
}

impl Remote {
    /// Make the pipe, which must be there when Dolphin starts.
    #[cfg(unix)]
    pub fn new(user_dir: &Path) -> io::Result<Self> {
        use std::os::unix::fs::FileTypeExt;
        let dir = user_dir.join("Pipes");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("svr");
        if !std::fs::metadata(&path).is_ok_and(|m| m.file_type().is_fifo()) {
            let _ = std::fs::remove_file(&path);
            #[cfg(target_os = "linux")]
            rustix::fs::mkfifoat(rustix::fs::CWD, &path, rustix::fs::Mode::from_raw_mode(0o600))?;
            #[cfg(not(target_os = "linux"))]
            return Err(io::ErrorKind::Unsupported.into());
        }
        // Reading too: opening only to write would wait for Dolphin to open it.
        let pipe = OpenOptions::new().read(true).write(true).open(&path)?;
        Ok(Self { pipe: Some(pipe) })
    }

    #[cfg(not(unix))]
    pub fn new(_user_dir: &Path) -> io::Result<Self> {
        Ok(Self { pipe: None })
    }

    pub fn press(&mut self, button: Button) -> io::Result<()> {
        if self.pipe.is_none() {
            self.pipe = Some(OpenOptions::new().write(true).open(r"\\.\pipe\slippibot1")?);
        }
        let Some(pipe) = &mut self.pipe else {
            return Err(io::ErrorKind::NotConnected.into());
        };
        pipe.write_all(format!("PRESS {}\n", button.name()).as_bytes())?;
        std::thread::sleep(HOLD);
        pipe.write_all(format!("RELEASE {}\n", button.name()).as_bytes())
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn presses_arrive_and_the_pipe_is_reused() {
        let dir = tempfile::tempdir().unwrap();
        drop(Remote::new(dir.path()).unwrap());
        let mut remote = Remote::new(dir.path()).unwrap();
        let mut dolphin = File::open(dir.path().join("Pipes/svr")).unwrap();
        remote.press(Button::Save).unwrap();
        remote.press(Button::Load).unwrap();
        let expected = "PRESS A\nRELEASE A\nPRESS B\nRELEASE B\n";
        let mut got = vec![0; expected.len()];
        dolphin.read_exact(&mut got).unwrap();
        assert_eq!(got, expected.as_bytes());
    }
}
