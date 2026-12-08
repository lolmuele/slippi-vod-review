//! The viewer: playback sources, overlay, timeline, markers (plan milestones 2, 3, 6).

// Marker crossing and buffering (3.4, 6.3) have no caller yet.
pub mod markers;
pub mod overlay;
#[allow(dead_code)]
pub mod playback;
pub mod sources;
pub mod tab;
pub mod timeline;
