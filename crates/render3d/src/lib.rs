//! The live 3D view's data side (plan step 6.6): reading the user's Melee disc, its HSD archives
//! (`.dat` files) and GX display lists and textures, and posing models from their animations.
//! A Rust port of melee-3d-viewer's `src/render3d/` (MIT; see `THIRD_PARTY_NOTICES`). Drawing with
//! OpenGL lives in the sibling package `svr-render3d-gl` (`crates/render3d/gl/`).
//!
//! No game data is part of this crate: every model, texture and animation is read from the user's
//! own disc image at run time.

#![forbid(unsafe_code)]

pub mod accessory;
pub mod actions;
pub mod anim;
pub mod big_screen;
pub mod billboard;
pub mod camera;
pub mod chain;
pub mod charged;
pub mod colanim;
pub mod copies;
pub mod costume;
pub mod iso;
pub mod material;
pub mod motion;

pub mod facing;
pub mod fighter;
pub mod gamecam;
pub mod gx;
pub mod hsd;
pub mod hud;
pub mod model;
pub mod pose;
pub mod shake;
pub mod shapes;
pub mod shield;
pub mod sis;
pub mod stadium;
pub mod stage;
pub mod stage_play;
pub mod stage_scene;
pub mod stand;
pub mod status;

pub mod animjoint;
pub mod effects;
pub mod ground;
pub mod gusts;
pub mod held;
pub mod item;
pub mod look;
pub mod particles;
pub mod props;
pub mod puppet;
pub mod rollout;
pub mod script;
pub mod sound;
pub mod still;
pub mod sway;
pub mod thrown;
pub mod trail;
pub mod trig;
pub mod wardrobe;

use std::fmt;

/// A game file the 3D view needs that is missing, unreadable or not what it should be.
///
/// Disc images can be modified copies of the game (with files removed or replaced), so every file
/// is checked as it is read and a missing one is reported by name, never assumed to be there.
#[derive(Debug)]
pub enum LoadError {
    /// The file isn't on the disc (or in the folder).
    Missing(String),
    /// The file is there but couldn't be read.
    Read { file: String, source: iso::IsoError },
    /// The file was read but isn't the kind of file expected, or is damaged.
    Damaged { file: String, source: hsd::HsdError },
}

impl LoadError {
    pub(crate) fn read(file: &str, e: iso::IsoError) -> LoadError {
        match e {
            iso::IsoError::NotFound(_) => LoadError::Missing(file.to_owned()),
            source => LoadError::Read {
                file: file.to_owned(),
                source,
            },
        }
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Missing(n) => write!(
                f,
                "{n} is missing from the game files (a modified disc image may not have it)"
            ),
            LoadError::Read { file, source } => write!(f, "can't read {file}: {source}"),
            LoadError::Damaged { file, source } => {
                write!(f, "{file} is not the file the 3D view expects: {source}")
            }
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LoadError::Missing(_) => None,
            LoadError::Read { source, .. } => Some(source),
            LoadError::Damaged { source, .. } => Some(source),
        }
    }
}
