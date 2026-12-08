//! The live 3D view's data side (plan step 6.6): reading the user's Melee disc, its HSD archives
//! (`.dat` files) and GX display lists and textures, and posing models from their animations.
//! A Rust port of melee-3d-viewer's `src/render3d/` (MIT; see `THIRD_PARTY_NOTICES`). Drawing with
//! OpenGL lives in the sibling package `svr-render3d-gl` (`crates/render3d/gl/`).
//!
//! No game data is part of this crate: every model, texture and animation is read from the user's
//! own disc image at run time.

#![forbid(unsafe_code)]

pub mod iso;

pub mod gx;
pub mod hsd;
pub mod stage;
