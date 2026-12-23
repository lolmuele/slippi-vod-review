//! Pure game analysis: stats (plan step 5.0), event detection (plan step 5.1), execution checks
//! (plan step 9.1), frame data (plan step 9.3), habits (plan step 9.4), neutral and stage control
//! (plan step 9.5), punish quality and DI (plan step 9.6), what each punish was the fault of (plan
//! step 9.2) and a player's report across games (plan step 9.8).

#![forbid(unsafe_code)]

pub mod attribution;
pub mod events;
pub mod execution;
pub mod framedata;
pub mod habits;
pub mod neutral;
pub mod punish_quality;
pub mod report;
pub mod stats;
