//! Freeing a closed tab's GL objects. GL calls need the GL context, which only a paint callback
//! has, so a dropped [`super::ThreeDSource`] hands its renderers over here and the next 3D paint
//! callback (any tab's) deletes them. Renderers left here when the app quits go with its context.

use std::sync::Mutex;
use svr_render3d_gl::StageRenderer;

/// Renderers waiting for a GL context to be deleted on.
static BURIED: Mutex<Vec<StageRenderer>> = Mutex::new(Vec::new());

/// Queue `renderers` for deletion at the next paint callback.
pub fn bury(renderers: impl IntoIterator<Item = StageRenderer>) {
    if let Ok(mut b) = BURIED.lock() {
        b.extend(renderers);
    }
}

/// Delete everything queued (call on the GL thread, inside a paint callback).
pub fn free(gl: &eframe::glow::Context) {
    let buried = BURIED
        .lock()
        .map(|mut b| std::mem::take(&mut *b))
        .unwrap_or_default();
    for mut r in buried {
        r.destroy(gl);
    }
}
