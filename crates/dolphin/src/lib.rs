//! Slippi playback Dolphin: locate, launch, frame dump, ffmpeg (plan steps 6.1, 6.2).
//!
//! 6.1: [`locate`] finds the playback Dolphin of a Slippi Launcher install, [`iso`] checks the
//! Melee ISO, [`userdir`] keeps our own Dolphin user folder, [`comm`] writes the file that tells
//! Dolphin which replay and frame to show, and [`launch`] starts it. [`service::run`] ties these
//! together behind `svr_core::msg::DolphinCommand`. See `docs/research/R1-dolphin-playback.md`.

#![forbid(unsafe_code)]

pub mod comm;
pub mod ini;
pub mod iso;
pub mod launch;
pub mod locate;
pub mod render;
pub mod service;
pub mod userdir;

pub use service::{DolphinConfig, run};
