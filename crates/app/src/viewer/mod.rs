//! The viewer: playback sources, overlay, timeline, markers (plan milestones 2, 3, 6).

pub mod analysis;
pub mod events;
pub mod markers;
pub mod overlay;
// Buffering (6.3) has no caller yet.
#[allow(dead_code)]
pub mod playback;
pub mod sources;
pub mod tab;
pub mod timeline;
