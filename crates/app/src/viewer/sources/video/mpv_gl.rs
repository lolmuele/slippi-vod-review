//! libmpv glue: mpv's render API draws each video frame into an OpenGL framebuffer whose colour
//! texture is registered with egui, so the video is an ordinary `egui::Image` that overlays can
//! be painted on top of.
//!
//! This is the only module in the workspace that may use `unsafe` (see AGENTS.md). Everything
//! here must run on the UI thread, with eframe's GL context current (i.e. inside `App::ui` or
//! `App::on_exit`).

#![allow(unsafe_code)]

use eframe::egui;
use eframe::glow::{self, HasContext};
use libmpv2::Mpv;
use libmpv2::render::{OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType, mpv_render_update};
use std::ffi::{CStr, CString, c_void};
use std::mem::ManuallyDrop;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Arc;

/// eframe's GL loader (`CreationContext::get_proc_address`), handed to mpv.
pub type GetProcAddress = Arc<dyn Fn(&CStr) -> *const c_void + Send + Sync>;

fn get_proc_address(gpa: &GetProcAddress, name: &str) -> *mut c_void {
    match CString::new(name) {
        Ok(name) => gpa(&name).cast_mut(),
        Err(_) => std::ptr::null_mut(),
    }
}

/// An mpv instance that renders into an egui texture.
pub struct MpvGl {
    /// Borrows `*mpv`; dropped explicitly before it in `Drop`.
    render: ManuallyDrop<RenderContext<'static>>,
    /// Owned `Box<Mpv>`, turned into a raw pointer so the `'static` borrow above never aliases a
    /// live `Box` (which would be undefined behaviour when the `Box` moves).
    mpv: NonNull<Mpv>,
    gl: Arc<glow::Context>,
    fbo: glow::Framebuffer,
    texture: glow::Texture,
    texture_id: egui::TextureId,
    size: [i32; 2],
    frames_rendered: u64,
}

impl MpvGl {
    /// Create mpv with the options proven in R0b and connect it to eframe's GL context.
    pub fn new(
        frame: &mut eframe::Frame,
        gpa: GetProcAddress,
        egui_ctx: egui::Context,
    ) -> Result<Self, String> {
        let gl = frame
            .gl()
            .cloned()
            .ok_or("eframe is not using the glow renderer")?;

        let mpv = Mpv::with_initializer(|init| {
            init.set_property("vo", "libmpv")?;
            init.set_property("hwdec", "auto-safe")?;
            init.set_property("hr-seek", "yes")?;
            init.set_property("keep-open", "yes")?;
            Ok(())
        })
        .map_err(|e| format!("mpv init failed: {e}"))?;
        let mpv = NonNull::from(Box::leak(Box::new(mpv)));
        // SAFETY: `mpv` points to a live heap allocation that is only freed in `Drop`, after the
        // render context that borrows it.
        let mpv_ref: &'static Mpv = unsafe { mpv.as_ref() };

        let render = mpv_ref.create_render_context(vec![
            RenderParam::ApiType(RenderParamApiType::OpenGl),
            RenderParam::InitParams(OpenGLInitParams {
                get_proc_address,
                ctx: gpa,
            }),
        ]);
        let mut render = match render {
            Ok(r) => r,
            Err(e) => {
                // SAFETY: nothing borrows `mpv` any more.
                drop(unsafe { Box::from_raw(mpv.as_ptr()) });
                return Err(format!("mpv render context failed: {e}"));
            }
        };
        render.set_update_callback(move || egui_ctx.request_repaint());

        // SAFETY: plain GL object creation with the context current (we are inside `App::ui`).
        let (fbo, texture) = unsafe {
            let texture = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            alloc_texture(&gl, 1, 1);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            gl.bind_texture(glow::TEXTURE_2D, None);
            let fbo = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(texture),
                0,
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            (fbo, texture)
        };
        // egui takes ownership of the GL texture. We keep its name and only re-allocate its
        // storage when the video size changes, so the egui id stays valid.
        let texture_id = frame.register_native_glow_texture(texture);

        Ok(Self {
            render: ManuallyDrop::new(render),
            mpv,
            gl,
            fbo,
            texture,
            texture_id,
            size: [1, 1],
            frames_rendered: 0,
        })
    }

    fn mpv(&self) -> &Mpv {
        // SAFETY: see the `mpv` field.
        unsafe { self.mpv.as_ref() }
    }

    /// Load a file (replaces the current one).
    pub fn load(&self, path: &Path) -> Result<(), String> {
        let path = path.to_str().ok_or("video path is not valid UTF-8")?;
        self.mpv()
            .command("loadfile", &[path])
            .map_err(|e| format!("mpv loadfile failed: {e}"))
    }

    /// Set an mpv property (e.g. `pause`, `speed`, `loop-file`).
    pub fn set_property(&self, name: &str, value: &str) -> Result<(), String> {
        self.mpv()
            .set_property(name, value)
            .map_err(|e| format!("mpv set {name} failed: {e}"))
    }

    /// Read an mpv property as a string ("" if unavailable).
    pub fn property_string(&self, name: &str) -> String {
        self.mpv().get_property::<String>(name).unwrap_or_default()
    }

    /// Render the newest video frame into the texture, if mpv has one. Call once per UI frame,
    /// before painting. Returns true when the texture changed.
    pub fn update(&mut self) -> bool {
        let flags = self.render.update().unwrap_or(0);
        if flags & mpv_render_update::Frame == 0 {
            return false;
        }
        let w = self.mpv().get_property::<i64>("dwidth").unwrap_or(0);
        let h = self.mpv().get_property::<i64>("dheight").unwrap_or(0);
        let (Ok(w), Ok(h)) = (i32::try_from(w), i32::try_from(h)) else {
            return false;
        };
        if w <= 0 || h <= 0 {
            return false;
        }
        if self.size != [w, h] {
            // SAFETY: GL calls with the context current; the texture is still ours to resize.
            unsafe {
                self.gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
                alloc_texture(&self.gl, w, h);
                self.gl.bind_texture(glow::TEXTURE_2D, None);
            }
            self.size = [w, h];
        }
        let fbo = self.fbo.0.get() as i32;
        // flip = false: row 0 of the texture is the top of the image, which is what egui samples at v = 0.
        if self.render.render::<GetProcAddress>(fbo, w, h, false).is_err() {
            return false;
        }
        self.frames_rendered += 1;
        true
    }

    pub fn texture_id(&self) -> egui::TextureId {
        self.texture_id
    }

    /// Video size in pixels once the first frame has been rendered.
    pub fn video_size(&self) -> Option<egui::Vec2> {
        (self.frames_rendered > 0).then(|| egui::vec2(self.size[0] as f32, self.size[1] as f32))
    }

    pub fn frames_rendered(&self) -> u64 {
        self.frames_rendered
    }

    /// Read one RGBA pixel of the last rendered frame (x, y from the top-left). For self-tests.
    pub fn read_pixel(&self, x: i32, y: i32) -> Option<[u8; 4]> {
        if self.frames_rendered == 0 || x < 0 || y < 0 || x >= self.size[0] || y >= self.size[1] {
            return None;
        }
        let mut px = [0u8; 4];
        // SAFETY: GL calls with the context current; the buffer holds exactly one RGBA pixel.
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl.read_pixels(
                x,
                y,
                1,
                1,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut px)),
            );
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Some(px)
    }
}

/// (Re)allocate storage for the texture bound to `TEXTURE_2D`.
///
/// # Safety
/// The GL context must be current and a texture bound to `TEXTURE_2D`.
unsafe fn alloc_texture(gl: &glow::Context, w: i32, h: i32) {
    // SAFETY: forwarded from the caller.
    unsafe {
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            w,
            h,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(None),
        );
    }
}

impl Drop for MpvGl {
    /// Must run with the GL context current: drop the player from `App::on_exit` at the latest.
    fn drop(&mut self) {
        // SAFETY: the render context is dropped exactly once, before the `Mpv` it borrows; then
        // the `Mpv` box is freed exactly once. The texture belongs to egui, so only the
        // framebuffer is deleted here.
        unsafe {
            ManuallyDrop::drop(&mut self.render);
            drop(Box::from_raw(self.mpv.as_ptr()));
            self.gl.delete_framebuffer(self.fbo);
        }
    }
}
