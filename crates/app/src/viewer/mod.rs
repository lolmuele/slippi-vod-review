//! The viewer: playback sources, overlay, timeline, markers (plan milestones 2, 3, 6).

// Only the 2D preview window uses the controller until the viewer tab (2.3); parts of its API
// (markers, buffering) have no caller yet.
#[allow(dead_code)]
pub mod playback;
pub mod sources;
