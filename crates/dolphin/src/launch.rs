//! Starting playback Dolphin. The command line follows R1 (and Slippi Launcher):
//! `<dolphin> -u <user dir> -b -e <iso> -i <comm file>`, plus `--cout --output-directory <dir>
//! -o <name>` for frame dumps (6.2).

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

/// Where a frame dump goes (6.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DumpTarget {
    pub output_dir: PathBuf,
    /// File name without extension: Dolphin writes `<name>.avi` and `<name>.wav`.
    pub base_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchSpec {
    pub dolphin: PathBuf,
    pub user_dir: PathBuf,
    pub iso: PathBuf,
    pub comm: PathBuf,
    pub dump: Option<DumpTarget>,
    /// Print the frames shown (`--cout`) to a piped stdout, which must then be read. Dumps
    /// always do.
    pub cout: bool,
    /// Applied after the AppImage cleanup (6.2: `DISPLAY` of a virtual X server).
    pub env: Vec<EnvChange>,
}

impl LaunchSpec {
    /// Dolphin's arguments. `-b` makes Dolphin quit when its game window is closed (instead of
    /// staying open on its game list).
    pub fn args(&self) -> Vec<OsString> {
        let mut a: Vec<OsString> = Vec::new();
        let mut push = |s: &OsStr| a.push(s.to_owned());
        push("-u".as_ref());
        push(self.user_dir.as_os_str());
        push("-b".as_ref());
        push("-e".as_ref());
        push(self.iso.as_os_str());
        push("-i".as_ref());
        push(self.comm.as_os_str());
        if self.cout || self.dump.is_some() {
            push("--cout".as_ref());
        }
        if let Some(d) = &self.dump {
            push("--output-directory".as_ref());
            push(d.output_dir.as_os_str());
            push("-o".as_ref());
            push(d.base_name.as_ref());
        }
        a
    }

    /// Start Dolphin in its own process group (so 6.2 can stop it, AppImage wrapper and all,
    /// with one signal), with the environment cleaned of our own AppImage's variables.
    /// stdout is piped only for dumps and [`LaunchSpec::cout`]. Retried briefly while the executable is
    /// "busy" (see [`retry_while_busy`]).
    pub fn spawn(&self) -> io::Result<Child> {
        let mut cmd = Command::new(&self.dolphin);
        cmd.args(self.args())
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(if self.cout || self.dump.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });
        for change in appimage_env_cleanup(std::env::vars_os())
            .into_iter()
            .chain(self.env.clone())
        {
            match change {
                EnvChange::Remove(k) => cmd.env_remove(k),
                EnvChange::Set(k, v) => cmd.env(k, v),
            };
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
        }
        retry_while_busy(|| cmd.spawn(), BUSY_RETRY_WAIT)
    }
}

/// How long to wait between attempts while the executable is busy.
const BUSY_RETRY_WAIT: std::time::Duration = std::time::Duration::from_millis(25);
/// Attempts in all (about half a second of waiting).
const BUSY_ATTEMPTS: u32 = 20;

/// Run `start` again while it fails with "text file busy" (`ETXTBSY`). Linux refuses to run a
/// file that some process still has open for writing. That happens for a moment after the file
/// was written when another thread forks meanwhile (the child holds the write handle until it
/// `exec`s): the tests' fake Dolphins hit it, and so could a Dolphin the Launcher just updated.
fn retry_while_busy<T>(mut start: impl FnMut() -> io::Result<T>, wait: std::time::Duration) -> io::Result<T> {
    let mut attempt = 1;
    loop {
        match start() {
            Err(e) if e.kind() == io::ErrorKind::ExecutableFileBusy && attempt < BUSY_ATTEMPTS => {
                attempt += 1;
                std::thread::sleep(wait);
            }
            result => return result,
        }
    }
}

/// Ask a Dolphin started by [`LaunchSpec::spawn`] to stop, so it finishes its frame dump (R1:
/// SIGINT to its process group; killing it leaves a broken AVI). On Windows the window is asked
/// to close (`taskkill` without `/F`), which Dolphin treats like the user closing it (untested).
pub fn interrupt(child: &Child) -> io::Result<()> {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};
        kill_process_group(Pid::from_child(child), Signal::INT).map_err(io::Error::from)
    }
    #[cfg(windows)]
    {
        let status = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("taskkill: {status}")))
        }
    }
}

/// [`interrupt`] a Dolphin and wait up to `limit` for it to go; `false` if it had to be killed.
pub fn stop(child: &mut Child, limit: std::time::Duration) -> bool {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return true;
    }
    let _ = interrupt(child);
    let start = std::time::Instant::now();
    while start.elapsed() < limit {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // The whole group: killing only an AppImage's wrapper would leave Dolphin running.
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};
        let _ = kill_process_group(Pid::from_child(child), Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvChange {
    Remove(OsString),
    Set(OsString, OsString),
}

const APPIMAGE_VARS: [&str; 4] = ["APPDIR", "APPIMAGE", "ARGV0", "OWD"];
const APPIMAGE_PATH_VARS: [&str; 6] = [
    "LD_LIBRARY_PATH",
    "QT_PLUGIN_PATH",
    "QT_QPA_PLATFORM_PLUGIN_PATH",
    "QML2_IMPORT_PATH",
    "PATH",
    "XDG_DATA_DIRS",
];

/// When this app runs as an AppImage (8.1), its runtime points library and plugin paths into our
/// mount; a Dolphin AppImage started with them loads the wrong libraries. Slippi Launcher has the
/// same problem and the same fix (`sanitizeAppImageEnv`): drop the AppImage variables and the
/// mount's entries from path lists. Nothing changes outside an AppImage, or off Linux.
pub fn appimage_env_cleanup(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<EnvChange> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let vars: Vec<(OsString, OsString)> = vars.collect();
    let app_dir = vars
        .iter()
        .find(|(k, _)| k == "APPDIR")
        .and_then(|(_, v)| v.to_str())
        .unwrap_or("")
        .to_string();
    let in_mount =
        |part: &str| (!app_dir.is_empty() && part.contains(&app_dir)) || part.contains("/tmp/.mount_");
    let mut out = Vec::new();
    for (k, v) in &vars {
        let Some(name) = k.to_str() else { continue };
        if APPIMAGE_VARS.contains(&name) {
            out.push(EnvChange::Remove(k.clone()));
        } else if APPIMAGE_PATH_VARS.contains(&name) {
            let Some(value) = v.to_str() else { continue };
            let kept: Vec<&str> = value.split(':').filter(|p| !in_mount(p)).collect();
            if kept.len() == value.split(':').count() {
                continue;
            }
            out.push(if kept.is_empty() {
                EnvChange::Remove(k.clone())
            } else {
                EnvChange::Set(k.clone(), kept.join(":").into())
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> LaunchSpec {
        LaunchSpec {
            dolphin: "dolphin".into(),
            user_dir: "user".into(),
            iso: "melee.iso".into(),
            comm: "comm.json".into(),
            dump: None,
            cout: false,
            env: Vec::new(),
        }
    }

    #[test]
    fn arguments() {
        let s = spec();
        assert_eq!(
            s.args(),
            ["-u", "user", "-b", "-e", "melee.iso", "-i", "comm.json"].map(OsString::from)
        );
        let watched = LaunchSpec { cout: true, ..spec() };
        assert_eq!(watched.args()[7..], ["--cout"].map(OsString::from));
        let d = LaunchSpec {
            dump: Some(DumpTarget {
                output_dir: "out".into(),
                base_name: "job1".into(),
            }),
            ..s
        };
        assert_eq!(
            d.args()[7..],
            ["--cout", "--output-directory", "out", "-o", "job1"].map(OsString::from)
        );
    }

    #[test]
    fn appimage_variables_are_removed() {
        let vars = [
            ("APPDIR", "/tmp/.mount_svrAbC"),
            ("APPIMAGE", "/home/u/svr.AppImage"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_svrAbC/usr/lib"),
            ("PATH", "/tmp/.mount_svrAbC/usr/bin:/usr/bin:/bin"),
            ("XDG_DATA_DIRS", "/usr/share"),
            ("HOME", "/home/u"),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        let changes = appimage_env_cleanup(vars.into_iter());
        if !cfg!(target_os = "linux") {
            assert!(changes.is_empty());
            return;
        }
        assert_eq!(
            changes,
            vec![
                EnvChange::Remove("APPDIR".into()),
                EnvChange::Remove("APPIMAGE".into()),
                EnvChange::Remove("LD_LIBRARY_PATH".into()),
                EnvChange::Set("PATH".into(), "/usr/bin:/bin".into()),
            ]
        );
        // Outside an AppImage nothing changes.
        let plain = [("PATH", "/usr/bin"), ("HOME", "/h")].map(|(k, v)| (k.into(), v.into()));
        assert!(appimage_env_cleanup(plain.into_iter()).is_empty());
    }

    #[test]
    fn a_busy_executable_is_retried_and_other_errors_are_not() {
        let busy = || io::Error::from(io::ErrorKind::ExecutableFileBusy);
        let no_wait = std::time::Duration::ZERO;

        let mut calls = 0;
        let started = retry_while_busy(
            || {
                calls += 1;
                if calls < 3 { Err(busy()) } else { Ok(calls) }
            },
            no_wait,
        );
        assert_eq!(started.ok(), Some(3));

        let mut calls = 0;
        let missing = retry_while_busy::<()>(
            || {
                calls += 1;
                Err(io::Error::from(io::ErrorKind::NotFound))
            },
            no_wait,
        );
        assert_eq!(missing.map_err(|e| e.kind()), Err(io::ErrorKind::NotFound));
        assert_eq!(calls, 1);

        let mut calls = 0;
        let always_busy = retry_while_busy::<()>(
            || {
                calls += 1;
                Err(busy())
            },
            no_wait,
        );
        assert_eq!(
            always_busy.map_err(|e| e.kind()),
            Err(io::ErrorKind::ExecutableFileBusy)
        );
        assert_eq!(calls, BUSY_ATTEMPTS);
    }
}
