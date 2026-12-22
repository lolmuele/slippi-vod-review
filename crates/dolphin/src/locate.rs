//! Finding Slippi Launcher's playback Dolphin, the way the Launcher itself does
//! (`src/dolphin/util.ts`, `findDolphinExecutable`): the playback folder lives in the Launcher's
//! data folder (`~/.config/Slippi Launcher/playback` on Linux, `%APPDATA%\Slippi Launcher\playback`
//! on Windows), and the executable is the file there whose name matches the platform.

use std::path::{Path, PathBuf};

/// The playback Dolphin folder of a Slippi Launcher install. `config_dir` is the platform's
/// config folder (`~/.config`, `%APPDATA%`, `~/Library/Application Support`).
pub fn launcher_playback_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("Slippi Launcher").join("playback")
}

/// The Launcher's own user folder for playback Dolphin, the defaults we start ours from.
pub fn launcher_playback_user_dir(config_dir: &Path) -> PathBuf {
    if cfg!(target_os = "linux") {
        config_dir.join("SlippiPlayback")
    } else if cfg!(target_os = "macos") {
        config_dir
            .join("com.project-slippi.dolphin")
            .join("playback")
            .join("User")
    } else {
        launcher_playback_dir(config_dir).join("User")
    }
}

/// The Launcher's user folder for netplay Dolphin, where the user set up their controllers.
pub fn launcher_netplay_user_dir(config_dir: &Path) -> PathBuf {
    if cfg!(target_os = "linux") {
        config_dir.join("SlippiOnline")
    } else if cfg!(target_os = "macos") {
        config_dir
            .join("com.project-slippi.dolphin")
            .join("netplay")
            .join("User")
    } else {
        config_dir.join("Slippi Launcher").join("netplay").join("User")
    }
}

/// Whether a file name in the playback folder is the playback Dolphin on this platform.
fn is_playback_executable(name: &str) -> bool {
    if cfg!(windows) {
        name.ends_with("Dolphin.exe")
    } else if cfg!(target_os = "macos") {
        name.ends_with("Dolphin.app")
    } else {
        (name.starts_with("Slippi_Playback") && name.ends_with("AppImage")) || name.ends_with("dolphin-emu")
    }
}

/// The playback Dolphin in `dir`, if there is one. Names are tried in sorted order, so the
/// result doesn't depend on the order the OS lists them in.
pub fn find_in(dir: &Path) -> Option<PathBuf> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| is_playback_executable(n))
        .collect();
    names.sort();
    let name = names.into_iter().next()?;
    let path = dir.join(name);
    if cfg!(target_os = "macos") {
        let binary = path.join("Contents").join("MacOS").join("Slippi Dolphin");
        return binary.is_file().then_some(binary);
    }
    Some(path)
}

/// Why `path` can't be run as Dolphin, if it can't.
pub fn check_executable(path: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "the file doesn't exist".to_string(),
        _ => e.to_string(),
    })?;
    if !meta.is_file() {
        return Err("it is a folder, not a program".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return Err("the file isn't executable (chmod +x)".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_playback_build_and_not_others() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for name in [
            "Sys",
            "Slippi_Playback-x86_64.AppImage.zsync",
            "Slippi_Online-x86_64.AppImage",
            "notes.txt",
        ] {
            std::fs::write(p.join(name), "").unwrap();
        }
        assert_eq!(find_in(p), None);
        let name = if cfg!(windows) {
            "Slippi Dolphin.exe"
        } else {
            "Slippi_Playback-x86_64.AppImage"
        };
        std::fs::write(p.join(name), "").unwrap();
        if !cfg!(target_os = "macos") {
            assert_eq!(find_in(p), Some(p.join(name)));
        }
        assert_eq!(find_in(&p.join("missing")), None);
    }

    #[test]
    fn launcher_folders() {
        let c = Path::new("cfg");
        assert_eq!(
            launcher_playback_dir(c),
            Path::new("cfg").join("Slippi Launcher").join("playback")
        );
        let user = launcher_playback_user_dir(c);
        assert!(user.starts_with("cfg"));
        if cfg!(target_os = "linux") {
            assert_eq!(user, Path::new("cfg/SlippiPlayback"));
        }
    }

    #[test]
    fn executable_checks() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_executable(&dir.path().join("nope")).is_err());
        assert!(check_executable(dir.path()).is_err());
        let f = dir.path().join("dolphin");
        std::fs::write(&f, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert!(check_executable(&f).unwrap_err().contains("executable"));
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(check_executable(&f), Ok(()));
    }
}
