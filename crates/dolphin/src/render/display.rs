//! A virtual X server for renders the user doesn't want to see (Linux, when `Xvfb` is installed).
//! Dolphin draws there in software, so a render takes several times longer than in a window
//! (measured for 6.2: ~10 frames/s instead of 60). R1's other idea, a nested KWin, fails with
//! NVIDIA's driver (`wl_drm: invalid format`), so it isn't used.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The display numbers tried, away from the ones desktops and test runners use.
const NUMBERS: std::ops::Range<u32> = 140..200;

pub struct VirtualDisplay {
    child: Child,
    /// `:<n>`, for `DISPLAY`.
    pub name: String,
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// Whether hidden renders are possible here (looked up once per run).
pub fn available() -> bool {
    static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| cfg!(target_os = "linux") && on_path("Xvfb").is_some())
}

fn taken(n: u32) -> bool {
    Path::new(&format!("/tmp/.X11-unix/X{n}")).exists() || Path::new(&format!("/tmp/.X{n}-lock")).exists()
}

impl VirtualDisplay {
    /// Start `Xvfb` on a free display and wait until it accepts connections.
    pub fn start() -> io::Result<Self> {
        let xvfb =
            on_path("Xvfb").ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Xvfb isn't installed"))?;
        let n = NUMBERS
            .clone()
            .find(|n| !taken(*n))
            .ok_or_else(|| io::Error::other("no free X display number"))?;
        let name = format!(":{n}");
        let mut child = Command::new(xvfb)
            .args([name.as_str(), "-screen", "0", "800x600x24", "-nolisten", "tcp"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let socket = PathBuf::from(format!("/tmp/.X11-unix/X{n}"));
        let start = Instant::now();
        while !socket.exists() {
            if let Ok(Some(status)) = child.try_wait() {
                return Err(io::Error::other(format!("Xvfb stopped: {status}")));
            }
            if start.elapsed() > Duration::from_secs(10) {
                let _ = child.kill();
                return Err(io::Error::other("Xvfb didn't start"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(Self { child, name })
    }
}

impl Drop for VirtualDisplay {
    /// SIGTERM, so Xvfb removes its socket and lock file (a killed one leaves them and the
    /// number looks taken); killed if it hasn't stopped after two seconds.
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use rustix::process::{Pid, Signal, kill_process};
            let _ = kill_process(Pid::from_child(&self.child), Signal::TERM);
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(2) {
                if matches!(self.child.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_and_stops_when_installed() {
        if !available() {
            eprintln!("no Xvfb; skipped");
            return;
        }
        let d = VirtualDisplay::start().unwrap();
        let n: u32 = d.name[1..].parse().unwrap();
        assert!(NUMBERS.contains(&n));
        assert!(taken(n));
        drop(d);
        let start = Instant::now();
        while taken(n) && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !Path::new(&format!("/tmp/.X11-unix/X{n}")).exists(),
            "Xvfb removes its socket"
        );
    }
}
