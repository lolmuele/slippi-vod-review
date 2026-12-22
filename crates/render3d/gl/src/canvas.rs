//! Pictures drawn off screen and laid over the scene from where they were seen: the mirror
//! image in Fountain of Dreams' water and the fighters' shadows. HSD's "shadow" texture
//! coordinates: a surface's colour is multiplied by the picture at the place its point had in it
//! (`TObjSetupTevModulateShadow`).

use glam::{Mat3, Mat4, Vec3};
use glow::HasContext;
use svr_render3d::gx::texture::Rgba;

/// A picture to draw into.
pub struct Canvas {
    fbo: glow::Framebuffer,
    pub(crate) color: glow::Texture,
    depth: glow::Renderbuffer,
    size: (i32, i32),
}

/// What was drawn into before a [`Canvas`] took over.
pub struct Outer {
    fbo: Option<glow::Framebuffer>,
    viewport: [i32; 4],
    scissor: bool,
}

impl Canvas {
    pub fn new(gl: &glow::Context, width: i32, height: i32) -> Result<Canvas, String> {
        // SAFETY: fresh objects on `gl`, set up with valid enums; the framebuffer bound before
        // is bound again.
        unsafe {
            let color = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(color));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                width,
                height,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(None),
            );
            for (name, v) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_MAX_LEVEL, 0),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, v as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            let depth = gl.create_renderbuffer()?;
            gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
            gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, width, height);
            gl.bind_renderbuffer(glow::RENDERBUFFER, None);
            let before = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
            let fbo = gl.create_framebuffer()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(color),
                0,
            );
            gl.framebuffer_renderbuffer(
                glow::FRAMEBUFFER,
                glow::DEPTH_ATTACHMENT,
                glow::RENDERBUFFER,
                Some(depth),
            );
            let ok = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
            gl.bind_framebuffer(glow::FRAMEBUFFER, before);
            let mut canvas = Canvas {
                fbo,
                color,
                depth,
                size: (width, height),
            };
            if !ok {
                canvas.destroy(gl);
                return Err("can't draw off screen".into());
            }
            Ok(canvas)
        }
    }

    /// Draw into it from now on, cleared to `color`, until [`Canvas::end`].
    pub fn begin(&self, gl: &glow::Context, color: [f32; 3]) -> Outer {
        // SAFETY: `fbo` was made on `gl`; the rest reads and sets plain state.
        let outer = unsafe {
            let mut viewport = [0; 4];
            gl.get_parameter_i32_slice(glow::VIEWPORT, &mut viewport);
            let outer = Outer {
                fbo: gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING),
                viewport,
                scissor: gl.is_enabled(glow::SCISSOR_TEST),
            };
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(self.fbo));
            gl.viewport(0, 0, self.size.0, self.size.1);
            gl.disable(glow::SCISSOR_TEST);
            outer
        };
        super::clear(gl, color);
        outer
    }

    /// Go back to drawing where [`Canvas::begin`] took over.
    pub fn end(&self, gl: &glow::Context, outer: Outer) {
        // SAFETY: gives `gl` back the state it had.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, outer.fbo);
            let [x, y, w, h] = outer.viewport;
            gl.viewport(x, y, w, h);
            if outer.scissor {
                gl.enable(glow::SCISSOR_TEST);
            }
        }
    }

    /// Free the GL objects (on the context they were made on).
    pub fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: the objects were created on `gl`; the owner calls this once, when done.
        unsafe {
            gl.delete_framebuffer(self.fbo);
            gl.delete_renderbuffer(self.depth);
            gl.delete_texture(self.color);
        }
    }
}

/// A picture that is shown on a surface: a copy of what was drawn, or one made in memory.
pub struct Picture {
    pub(crate) texture: glow::Texture,
    size: (i32, i32),
}

impl Picture {
    pub fn new(gl: &glow::Context) -> Result<Picture, String> {
        // SAFETY: a fresh object on `gl`, set up with valid enums.
        let texture = unsafe {
            let t = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            for (name, v) in [
                (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR),
                (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            ] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, name, v as i32);
            }
            gl.bind_texture(glow::TEXTURE_2D, None);
            t
        };
        Ok(Picture {
            texture,
            size: (0, 0),
        })
    }

    /// Put `image` in it (its first row at v = 0).
    pub fn set(&mut self, gl: &glow::Context, image: &Rgba) {
        let (w, h) = (image.width as i32, image.height as i32);
        if image.pixels.len() < (image.width * image.height * 4) as usize {
            return;
        }
        // SAFETY: the texture was made on `gl`; the pixels are as many as the size says.
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::RGBA8 as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&image.pixels)),
            );
            gl.generate_mipmap(glow::TEXTURE_2D);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        self.size = (w, h);
    }

    /// Copy a part of what has been drawn (left, bottom, width, height in pixels) into it; its
    /// lowest row is at v = 0.
    pub fn copy(&mut self, gl: &glow::Context, [x, y, w, h]: [i32; 4]) {
        if w <= 0 || h <= 0 {
            return;
        }
        // SAFETY: the texture was made on `gl` and is given storage before it is written.
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
            if self.size != (w, h) {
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
                self.size = (w, h);
            }
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, x, y, w, h);
            gl.generate_mipmap(glow::TEXTURE_2D);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
    }

    /// Free the GL object (on the context it was made on).
    pub fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: the texture was created on `gl`; the owner calls this once, when done.
        unsafe { gl.delete_texture(self.texture) }
    }
}

/// What a surface marked `Material::screen` shows.
#[derive(Clone, Copy)]
pub struct Screen<'a> {
    pub picture: &'a Picture,
    /// The surface's texture coordinates to the picture's.
    pub map: Mat3,
    /// The picture is multiplied by it.
    pub color: [f32; 3],
}

/// A picture laid over the scene.
#[derive(Clone, Copy)]
pub struct Projector<'a> {
    pub canvas: &'a Canvas,
    /// World space to the picture's texture coordinates (divided by w).
    pub matrix: Mat4,
    /// How high what casts it is (see `Material::shadow_above`).
    pub height: f32,
}

impl<'a> Projector<'a> {
    /// `canvas` as seen through `view_proj`, `reach` of it wide: the game shrinks its pictures
    /// a little around the middle (0.45 to 0.49 of them to each side of it).
    pub fn new(canvas: &'a Canvas, view_proj: Mat4, reach: f32, height: f32) -> Projector<'a> {
        let to_uv =
            Mat4::from_translation(Vec3::new(0.5, 0.5, 0.0)) * Mat4::from_scale(Vec3::new(reach, reach, 1.0));
        Projector {
            canvas,
            matrix: to_uv * view_proj,
            height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_lands_where_it_was_seen() {
        // (only the matrix matters here)
        let to_uv = |m: Mat4, p: Vec3| {
            let to = Mat4::from_translation(Vec3::new(0.5, 0.5, 0.0))
                * Mat4::from_scale(Vec3::new(0.5, 0.5, 1.0))
                * m;
            let q = to * p.extend(1.0);
            [q.x / q.w, q.y / q.w]
        };
        let ortho = Mat4::from_scale(Vec3::new(0.1, 0.1, 0.1));
        assert_eq!(to_uv(ortho, Vec3::ZERO), [0.5, 0.5]);
        assert_eq!(to_uv(ortho, Vec3::new(10.0, -10.0, 0.0)), [1.0, 0.0]);
    }
}
