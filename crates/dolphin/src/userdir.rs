//! The app's own Dolphin user folder (`-u <dir>`), so nothing we set (frame dumping, the seekbar)
//! ever changes the user's Dolphin config. On first use it is seeded from Slippi Launcher's
//! playback user folder (graphics and audio settings the user picked there); Dolphin fills in the
//! rest itself on start.

use crate::comm::write_atomic;
use crate::ini;
use std::io;
use std::path::{Path, PathBuf};

/// The config files copied from the Launcher's playback user folder on first use.
const SEED_FILES: [&str; 2] = ["Dolphin.ini", "GFX.ini"];

/// What a launch needs Dolphin to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    /// A window the user watches (6.1): no dumping, seekbar on.
    Watch,
    /// Frame and audio dump for HQ renders (6.2), keys from R1. Renders use a user folder of
    /// their own, so these never reach the Watch folder.
    Dump,
}

impl Profile {
    /// `(file, section, key, value)` written before each launch.
    fn keys(self) -> &'static [(&'static str, &'static str, &'static str, &'static str)] {
        match self {
            Profile::Watch => &[
                ("Dolphin.ini", "Movie", "DumpFrames", "False"),
                ("Dolphin.ini", "DSP", "DumpAudio", "False"),
                ("Dolphin.ini", "Interface", "ShowSeekbar", "True"),
                ("Dolphin.ini", "Interface", "ConfirmStop", "False"),
            ],
            Profile::Dump => &[
                ("Dolphin.ini", "Movie", "DumpFrames", "True"),
                ("Dolphin.ini", "Movie", "DumpFramesSilent", "True"),
                ("Dolphin.ini", "DSP", "DumpAudio", "True"),
                ("Dolphin.ini", "DSP", "DumpAudioSilent", "True"),
                // Renders are silent; the audio dump still works (checked in 6.2).
                ("Dolphin.ini", "DSP", "Backend", "No audio output"),
                ("Dolphin.ini", "Interface", "ShowSeekbar", "False"),
                ("Dolphin.ini", "Interface", "ConfirmStop", "False"),
                ("GFX.ini", "Settings", "InternalResolutionFrameDumps", "False"),
                ("GFX.ini", "Settings", "UseFFV1", "False"),
            ],
        }
    }
}

#[derive(Clone, Debug)]
pub struct UserDir {
    pub root: PathBuf,
}

impl UserDir {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    fn config(&self) -> PathBuf {
        self.root.join("Config")
    }

    /// Create the folder (seeded from `launcher_user_dir` the first time, if it exists) and
    /// write the profile's keys.
    pub fn prepare(&self, profile: Profile, launcher_user_dir: Option<&Path>) -> io::Result<()> {
        let config = self.config();
        if !config.exists() {
            std::fs::create_dir_all(&config)?;
            if let Some(from) = launcher_user_dir {
                for name in SEED_FILES {
                    let src = from.join("Config").join(name);
                    if src.is_file() {
                        // A file we can't copy just isn't seeded; Dolphin's defaults apply.
                        let _ = std::fs::copy(&src, config.join(name));
                    }
                }
            }
        }
        for name in SEED_FILES {
            let path = config.join(name);
            let mut text = match std::fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(e),
            };
            let before = text.clone();
            for (file, section, key, value) in profile.keys() {
                if *file == name {
                    text = ini::set(&text, section, key, value);
                }
            }
            if text != before {
                write_atomic(&path, text.as_bytes())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_once_then_only_sets_keys() {
        let dir = tempfile::tempdir().unwrap();
        let launcher = dir.path().join("SlippiPlayback");
        std::fs::create_dir_all(launcher.join("Config")).unwrap();
        std::fs::write(
            launcher.join("Config/GFX.ini"),
            "[Settings]\nInternalResolution = 3\n",
        )
        .unwrap();
        std::fs::write(
            launcher.join("Config/Dolphin.ini"),
            "[Movie]\nDumpFrames = True\n",
        )
        .unwrap();

        let user = UserDir::new(dir.path().join("ours"));
        user.prepare(Profile::Watch, Some(&launcher)).unwrap();
        let dolphin = std::fs::read_to_string(user.root.join("Config/Dolphin.ini")).unwrap();
        assert_eq!(ini::get(&dolphin, "Movie", "DumpFrames"), Some("False"));
        assert_eq!(ini::get(&dolphin, "Interface", "ShowSeekbar"), Some("True"));
        let gfx = std::fs::read_to_string(user.root.join("Config/GFX.ini")).unwrap();
        assert_eq!(ini::get(&gfx, "Settings", "InternalResolution"), Some("3"));

        // Later launches keep what Dolphin (or the user) changed and don't seed again.
        std::fs::write(
            launcher.join("Config/GFX.ini"),
            "[Settings]\nInternalResolution = 5\n",
        )
        .unwrap();
        user.prepare(Profile::Dump, Some(&launcher)).unwrap();
        let gfx = std::fs::read_to_string(user.root.join("Config/GFX.ini")).unwrap();
        assert_eq!(ini::get(&gfx, "Settings", "InternalResolution"), Some("3"));
        assert_eq!(ini::get(&gfx, "Settings", "UseFFV1"), Some("False"));
        let dolphin = std::fs::read_to_string(user.root.join("Config/Dolphin.ini")).unwrap();
        assert_eq!(ini::get(&dolphin, "Movie", "DumpFrames"), Some("True"));
        assert_eq!(ini::get(&dolphin, "Interface", "ShowSeekbar"), Some("False"));

        // Nothing to seed from: Dolphin's defaults plus our keys.
        let fresh = UserDir::new(dir.path().join("fresh"));
        fresh.prepare(Profile::Watch, None).unwrap();
        assert!(fresh.root.join("Config/Dolphin.ini").is_file());
        assert!(
            !fresh.root.join("Config/GFX.ini").exists(),
            "no GFX keys in Watch"
        );
    }
}
