//! HQ video source: libmpv rendered into an egui texture (plan step 6.3 builds the frame-synced
//! playback source on top of this).

mod mpv_gl;

pub use mpv_gl::{GetProcAddress, MpvGl as VideoPlayer};
