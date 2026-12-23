//! Which Melee disc image the app reads (11.1): one answer for the 3D view, its sounds and the
//! frame data, the same one the Dolphin service comes to: the settings' choice, else the one
//! Slippi Launcher's settings name.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// The disc Slippi Launcher uses, as last read from its settings (by the settings service, off
/// the UI thread).
static LAUNCHERS: RwLock<Option<PathBuf>> = RwLock::new(None);

/// Keep the disc Slippi Launcher uses, for [`path`].
pub fn remember_launchers(path: Option<PathBuf>) {
    // (a poisoned lock holds a whole value: it is only ever replaced)
    *LAUNCHERS.write().unwrap_or_else(|e| e.into_inner()) = path;
}

/// The disc image to read: the one in the settings, else `SVR_MELEE_ISO`, else Slippi Launcher's.
pub fn path(setting: Option<&Path>) -> Option<PathBuf> {
    let launchers = LAUNCHERS.read().unwrap_or_else(|e| e.into_inner()).clone();
    choose(setting, svr_render3d::iso::env_iso(), launchers)
}

fn choose(setting: Option<&Path>, env: Option<PathBuf>, launchers: Option<PathBuf>) -> Option<PathBuf> {
    setting
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .or(env)
        .or(launchers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_disc_comes_first_and_slippi_launchers_last() {
        let (s, e, l) = (
            Path::new("/s.iso"),
            PathBuf::from("/e.iso"),
            PathBuf::from("/l.iso"),
        );
        let all = choose(Some(s), Some(e.clone()), Some(l.clone()));
        assert_eq!(all.as_deref(), Some(s));
        let env = choose(Some(Path::new("")), Some(e.clone()), Some(l.clone()));
        assert_eq!(env, Some(e));
        assert_eq!(choose(None, None, Some(l.clone())), Some(l));
        assert_eq!(choose(None, None, None), None);
    }
}
