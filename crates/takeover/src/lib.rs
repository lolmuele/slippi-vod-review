//! Player take-over (plan steps 7.1, 7.3): the replay plays in Slippi's playback Dolphin up to a
//! frame, then a controller plays one of the players on from there, in the real game.
//!
//! No other game or Dolphin build is needed: two Gecko codes in a user folder of our own
//! ([`code`]) let the controller through, the user's netplay controller settings are copied into
//! it ([`setup`]), and a save state at the start makes going back instant ([`remote`]).

#![forbid(unsafe_code)]

mod code;
mod ppc;
mod react;
mod remote;
mod service;
mod setup;
#[cfg(target_os = "linux")]
mod window;

pub use service::{TakeOverConfig, run};
