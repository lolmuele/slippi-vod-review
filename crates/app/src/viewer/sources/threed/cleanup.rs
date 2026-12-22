//! Freeing a closed tab's GL objects. GL calls need the GL context, which only a paint callback
//! has, so a dropped [`super::ThreeDSource`] hands its renderers over here and the next 3D paint
//! callback (any tab's) deletes them. Renderers left here when the app quits go with its context.

use std::sync::Mutex;
use svr_render3d_gl::{Canvas, ParticleRenderer, Picture, StageRenderer};

/// Renderers waiting for a GL context to be deleted on.
static BURIED: Mutex<Vec<StageRenderer>> = Mutex::new(Vec::new());
static BURIED_PARTICLES: Mutex<Vec<ParticleRenderer>> = Mutex::new(Vec::new());
static BURIED_CANVASES: Mutex<Vec<Canvas>> = Mutex::new(Vec::new());

static BURIED_PICTURES: Mutex<Vec<Picture>> = Mutex::new(Vec::new());

/// Queue the big screen's pictures for deletion at the next paint callback.
pub fn bury_pictures(pictures: Vec<Picture>) {
    if let Ok(mut b) = BURIED_PICTURES.lock() {
        b.extend(pictures);
    }
}

/// Queue off-screen pictures for deletion at the next paint callback.
pub fn bury_canvases(canvases: Vec<Canvas>) {
    if let Ok(mut b) = BURIED_CANVASES.lock() {
        b.extend(canvases);
    }
}

/// Queue a particle renderer for deletion at the next paint callback.
pub fn bury_particles(renderer: Option<ParticleRenderer>) {
    if let (Some(r), Ok(mut b)) = (renderer, BURIED_PARTICLES.lock()) {
        b.push(r);
    }
}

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
    let buried = BURIED_CANVASES
        .lock()
        .map(|mut b| std::mem::take(&mut *b))
        .unwrap_or_default();
    for mut c in buried {
        c.destroy(gl);
    }
    let buried = BURIED_PICTURES
        .lock()
        .map(|mut b| std::mem::take(&mut *b))
        .unwrap_or_default();
    for mut p in buried {
        p.destroy(gl);
    }
    let buried = BURIED_PARTICLES
        .lock()
        .map(|mut b| std::mem::take(&mut *b))
        .unwrap_or_default();
    for mut r in buried {
        r.destroy(gl);
    }
}
