//! Pure types, constants and the UI ⇄ service message contract. No UI, no I/O threads.

#![forbid(unsafe_code)]

pub mod consts;
pub mod melee;
pub mod msg;
pub mod session;
pub mod settings;
pub mod students;
pub mod types;

pub use types::Frame;
