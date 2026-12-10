//! libmpv glue: mpv's render API draws each video frame into an OpenGL framebuffer of ours, and
//! [`MpvGl::paint`] copies it into the view with an `egui::PaintCallback` (a framebuffer blit), so
//! overlays painted after it show on top. Copying instead of registering the texture with egui
//! means a player can be made anywhere the GL context is current, without eframe's `Frame`.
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
    size: [i32; 2],
    frames_rendered: u64,
}

impl MpvGl {
    /// Create mpv with the options proven in R0b and connect it to eframe's GL context (`gl`
    /// must be current: call from `App::ui`). It starts paused.
    pub fn new(gl: Arc<glow::Context>, gpa: GetProcAddress, egui_ctx: egui::Context) -> Result<Self, String> {
        let mpv = Mpv::with_initializer(|init| {
            init.set_property("vo", "libmpv")?;
            init.set_property("hwdec", "auto-safe")?;
            init.set_property("hr-seek", "yes")?;
            init.set_property("keep-open", "yes")?;
            init.set_property("pause", "yes")?;
            // no mpv config files, scripts or terminal output: the app decides everything
            init.set_property("config", "no")?;
            init.set_property("load-scripts", "no")?;
            init.set_property("terminal", "no")?;
            // no on-screen display: its seek bar redraws the old picture while a seek is in
            // flight, which the frame sync would take for the new one
            init.set_property("osd-level", 0)?;
            init.set_property("osd-bar", "no")?;
            init.set_property("osd-on-seek", "no")?;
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
        let made = unsafe {
            (|| -> Result<_, String> {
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
                Ok((fbo, texture))
            })()
        };
        let (fbo, texture) = match made {
            Ok(m) => m,
            Err(e) => {
                // SAFETY: the render context is dropped before the `Mpv` it borrows, each once.
                unsafe {
                    drop(render);
                    drop(Box::from_raw(mpv.as_ptr()));
                }
                return Err(format!("OpenGL framebuffer for mpv: {e}"));
            }
        };

        Ok(Self {
            render: ManuallyDrop::new(render),
            mpv,
            gl,
            fbo,
            texture,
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

    /// Read a number property (`None` if mpv doesn't have it now, e.g. `time-pos` before load).
    pub fn property_f64(&self, name: &str) -> Option<f64> {
        self.mpv().get_property::<f64>(name).ok()
    }

    /// Read a yes/no property (`false` if unavailable).
    pub fn property_bool(&self, name: &str) -> bool {
        self.mpv().get_property::<bool>(name).unwrap_or(false)
    }

    /// Run an mpv command, e.g. `seek 2.05 absolute+exact`.
    pub fn command(&self, name: &str, args: &[&str]) -> Result<(), String> {
        self.mpv()
            .command(name, args)
            .map_err(|e| format!("mpv {name} failed: {e}"))
    }

    /// Render the newest video frame into the framebuffer, if mpv has one. Call once per UI
    /// frame, before painting. Returns true when the picture changed.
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
        // flip = true: upright in GL's bottom-up rows, so `paint` blits it unflipped.
        if self.render.render::<GetProcAddress>(fbo, w, h, true).is_err() {
            return false;
        }
        self.frames_rendered += 1;
        true
    }

    /// Show the last rendered picture stretched over `rect` (keep the video's aspect ratio when
    /// choosing it). Does nothing before the first picture.
    pub fn paint(&self, painter: &egui::Painter, rect: egui::Rect) {
        if self.frames_rendered == 0 {
            return;
        }
        let (fbo, [w, h]) = (self.fbo, self.size);
        let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
            let gl = painter.gl();
            let vp = info.viewport_in_pixels();
            // SAFETY: GL calls on egui's paint thread with its context current. `fbo` is only
            // deleted in `Drop`, which runs on this same thread between frames; a callback queued
            // in the frame a player was dropped would blit from a deleted name, which GL reports
            // as an error instead of misbehaving. The blit obeys egui's scissor (the clip rect).
            // eframe's window has no multisampling (a blit into a multisampled target would fail).
            unsafe {
                gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(fbo));
                gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, painter.intermediate_fbo());
                gl.blit_framebuffer(
                    0,
                    0,
                    w,
                    h,
                    vp.left_px,
                    vp.from_bottom_px,
                    vp.left_px + vp.width_px,
                    vp.from_bottom_px + vp.height_px,
                    glow::COLOR_BUFFER_BIT,
                    glow::LINEAR,
                );
                gl.bind_framebuffer(glow::FRAMEBUFFER, painter.intermediate_fbo());
            }
        });
        painter.add(egui::PaintCallback {
            rect,
            callback: Arc::new(cb),
        });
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
        self.read_row(y, x, 1).and_then(|row| row.first().copied())
    }

    /// Read `len` RGBA pixels of row `y` from `x` on (from the top-left) of the last rendered
    /// frame. For self-tests (the frame-number barcode).
    pub fn read_row(&self, y: i32, x: i32, len: i32) -> Option<Vec<[u8; 4]>> {
        let [w, h] = self.size;
        if self.frames_rendered == 0 || x < 0 || y < 0 || len < 1 || x + len > w || y >= h {
            return None;
        }
        let mut buf = vec![0u8; len as usize * 4];
        // SAFETY: GL calls with the context current; the buffer holds exactly `len` RGBA pixels.
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            self.gl.read_pixels(
                x,
                h - 1 - y, // rows are bottom-up (rendered with flip)
                len,
                1,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut buf)),
            );
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        }
        Some(buf.as_chunks::<4>().0.to_vec())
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
        // the `Mpv` box is freed exactly once, and our GL objects are deleted.
        unsafe {
            ManuallyDrop::drop(&mut self.render);
            drop(Box::from_raw(self.mpv.as_ptr()));
            self.gl.delete_framebuffer(self.fbo);
            self.gl.delete_texture(self.texture);
        }
    }
}
