//! The live 3D view's OpenGL side (plan step 6.6): draws the world-space meshes `svr-render3d`
//! makes, with glow, inside whatever GL context the caller has (an `egui::PaintCallback` in the
//! app, eframe's context in the dev example).
//!
//! This is the only 3D package with `unsafe`: glow's functions are all `unsafe fn`. The unsafe
//! blocks only call glow with objects this module created on the same context; no file data is
//! parsed here (that stays in `svr-render3d`, which forbids unsafe code).
//!
//! Milestone 4: one texture a mesh (its first colour map), lit by one directional light; TEV,
//! multi-texturing and the game's lights come later.

#![deny(unsafe_op_in_unsafe_fn)]

use glam::{Mat4, Vec3};
use glow::HasContext;
use svr_render3d::gx::texture::Rgba;
use svr_render3d::model::{Cull, TexUse, WorldMesh};

/// Floats a vertex: position 3, normal 3, colour 4, texture coordinates 2.
const STRIDE: usize = 12;

const VERTEX: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec3 a_nrm;
layout(location = 2) in vec4 a_clr;
layout(location = 3) in vec2 a_uv;
uniform mat4 u_view_proj;
uniform vec4 u_color;
uniform float u_point_size;
out vec3 v_nrm;
out vec4 v_clr;
out vec2 v_uv;
void main() {
    gl_Position = u_view_proj * vec4(a_pos, 1.0);
    gl_PointSize = u_point_size;
    v_nrm = a_nrm;
    v_clr = a_clr * u_color;
    v_uv = a_uv;
}
"#;

const FRAGMENT: &str = r#"
in vec3 v_nrm;
in vec4 v_clr;
in vec2 v_uv;
uniform vec3 u_light;
uniform sampler2D u_tex;
// x: colour map (0 none, 3 blend, 5 replace, else modulate), y: alpha map (0 none),
// z: the blending factor, w: the alpha below which a fragment is dropped
uniform vec4 u_tex_mode;
// a flat colour over everything: rgb, amount (0 = none)
uniform vec4 u_tint;
out vec4 o_color;
void main() {
    vec3 n = normalize(v_nrm);
    // two-sided: stages draw many planes from both sides
    float d = abs(dot(n, u_light));
    float shade = 0.45 + 0.55 * d;
    vec4 c = vec4(v_clr.rgb * shade, v_clr.a);
    if (u_tex_mode.x > 0.5) {
        vec4 t = texture(u_tex, v_uv);
        if (abs(u_tex_mode.x - 5.0) < 0.5) c.rgb = t.rgb;
        else if (abs(u_tex_mode.x - 3.0) < 0.5) c.rgb = mix(c.rgb, t.rgb, u_tex_mode.z);
        else c.rgb *= t.rgb;
        if (u_tex_mode.y > 0.5) c.a *= t.a;
    }
    if (c.a < u_tex_mode.w) discard;
    c.rgb = mix(c.rgb, u_tint.rgb, u_tint.a);
    o_color = c;
}
"#;

struct GpuMesh {
    /// Its index in the meshes `StageRenderer::new` was given, and its vertex count.
    source: usize,
    vertices: usize,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    count: i32,
    points: bool,
    cull: Cull,
    color: [f32; 4],
    translucent: bool,
    texture: Option<(glow::Texture, TexUse)>,
}

/// What a frame is drawn with.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub view_proj: Mat4,
    /// Towards the light, world space.
    pub light: Vec3,
    /// Clear the viewport to this colour first.
    pub clear: Option<[f32; 4]>,
    /// Clear the depth buffer first (off to draw more renderers into the same picture).
    pub clear_depth: bool,
}

/// Meshes uploaded to one GL context. Call [`StageRenderer::destroy`] on that context when done.
pub struct StageRenderer {
    program: glow::Program,
    u_view_proj: Option<glow::UniformLocation>,
    u_color: Option<glow::UniformLocation>,
    u_light: Option<glow::UniformLocation>,
    u_point_size: Option<glow::UniformLocation>,
    u_tex: Option<glow::UniformLocation>,
    u_tex_mode: Option<glow::UniformLocation>,
    u_tint: Option<glow::UniformLocation>,
    meshes: Vec<GpuMesh>,
    /// One texture per (image, wrap S, wrap T, linear) the meshes use.
    textures: Vec<glow::Texture>,
}

fn shader_header(gl: &glow::Context) -> &'static str {
    if gl.version().is_embedded {
        "#version 300 es\nprecision highp float;\n"
    } else {
        "#version 330 core\n"
    }
}

impl StageRenderer {
    /// Compile the shaders and upload `meshes` and the `images` their textures index.
    pub fn new<'a>(
        gl: &glow::Context,
        meshes: impl IntoIterator<Item = &'a WorldMesh>,
        images: &[Rgba],
    ) -> Result<StageRenderer, String> {
        let program = compile(gl)?;
        // SAFETY: `program` was just linked on `gl`.
        let loc = |name: &str| unsafe { gl.get_uniform_location(program, name) };
        let mut r = StageRenderer {
            program,
            u_view_proj: loc("u_view_proj"),
            u_color: loc("u_color"),
            u_light: loc("u_light"),
            u_point_size: loc("u_point_size"),
            u_tex: loc("u_tex"),
            u_tex_mode: loc("u_tex_mode"),
            u_tint: loc("u_tint"),
            meshes: Vec::new(),
            textures: Vec::new(),
        };
        let mut made = std::collections::HashMap::new();
        for (source, m) in meshes.into_iter().enumerate() {
            let tex = match m.texture {
                Some(t) => match images.get(t.image) {
                    Some(img) => {
                        let key = (t.image, t.wrap, t.linear);
                        let tex = match made.get(&key) {
                            Some(&tx) => Ok(tx),
                            None => upload_texture(gl, img, &t).inspect(|&tx| {
                                made.insert(key, tx);
                                r.textures.push(tx);
                            }),
                        };
                        match tex {
                            Ok(tx) => Some((tx, t)),
                            Err(e) => {
                                r.destroy(gl);
                                return Err(e);
                            }
                        }
                    }
                    None => None,
                },
                None => None,
            };
            match upload(gl, m, tex) {
                Ok(Some(g)) => r.meshes.push(GpuMesh { source, ..g }),
                Ok(None) => {}
                Err(e) => {
                    r.destroy(gl);
                    return Err(e);
                }
            }
        }
        Ok(r)
    }

    /// Replace the vertices of the meshes with new ones in the same order as given to
    /// [`StageRenderer::new`] (the same model in another pose). A mesh whose vertex count changed
    /// keeps its old vertices.
    pub fn update_vertices(&self, gl: &glow::Context, meshes: &[WorldMesh]) {
        for g in &self.meshes {
            let Some(m) = meshes.get(g.source) else { continue };
            if m.pos.len() != g.vertices * 3 {
                continue;
            }
            let bytes: Vec<u8> = interleave(m).iter().flat_map(|f| f.to_ne_bytes()).collect();
            // SAFETY: `g.vbo` was made on `gl` by `new` with exactly this many bytes (same vertex
            // count, same layout), so the write stays inside it.
            unsafe {
                gl.bind_buffer(glow::ARRAY_BUFFER, Some(g.vbo));
                gl.buffer_sub_data_u8_slice(glow::ARRAY_BUFFER, 0, &bytes);
            }
        }
        // SAFETY: unbinding is always valid.
        unsafe { gl.bind_buffer(glow::ARRAY_BUFFER, None) };
    }

    pub fn texture_count(&self) -> usize {
        self.textures.len()
    }

    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    /// Draw into the current viewport: opaque meshes first, then see-through ones without
    /// depth writes. Leaves depth testing and blending off and depth writes on.
    pub fn paint(&self, gl: &glow::Context, frame: &Frame) {
        self.paint_tinted(gl, frame, [0.0; 4]);
    }

    /// [`StageRenderer::paint`] with a flat colour mixed over everything: `[r, g, b, amount]`
    /// (amount 0 draws it as it is).
    pub fn paint_tinted(&self, gl: &glow::Context, frame: &Frame, tint: [f32; 4]) {
        let light = frame.light.normalize_or(Vec3::Y);
        // SAFETY: every object used was created on `gl` by `new` and is still alive (`destroy`
        // takes `self`); the uniform data are plain arrays of the right length.
        unsafe {
            if let Some([r, g, b, a]) = frame.clear {
                gl.clear_color(r, g, b, a);
                gl.clear(glow::COLOR_BUFFER_BIT);
            }
            gl.depth_mask(true);
            if frame.clear_depth {
                gl.clear_depth_f32(1.0);
                gl.clear(glow::DEPTH_BUFFER_BIT);
            }
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            // GX winds front faces clockwise
            gl.front_face(glow::CW);
            if !gl.version().is_embedded {
                gl.enable(glow::PROGRAM_POINT_SIZE);
            }
            gl.use_program(Some(self.program));
            gl.uniform_matrix_4_f32_slice(self.u_view_proj.as_ref(), false, &frame.view_proj.to_cols_array());
            gl.uniform_3_f32(self.u_light.as_ref(), light.x, light.y, light.z);
            gl.uniform_1_f32(self.u_point_size.as_ref(), 3.0);
            gl.uniform_1_i32(self.u_tex.as_ref(), 0);
            let [r, g, b, a] = tint;
            gl.uniform_4_f32(self.u_tint.as_ref(), r, g, b, a.clamp(0.0, 1.0));
            gl.active_texture(glow::TEXTURE0);
            gl.disable(glow::BLEND);
            for m in self.meshes.iter().filter(|m| !m.translucent) {
                self.draw(gl, m, 0.5);
            }
            gl.enable(glow::BLEND);
            gl.blend_func_separate(
                glow::SRC_ALPHA,
                glow::ONE_MINUS_SRC_ALPHA,
                glow::ONE,
                glow::ONE_MINUS_SRC_ALPHA,
            );
            gl.depth_mask(false);
            for m in self.meshes.iter().filter(|m| m.translucent) {
                self.draw(gl, m, 1.0 / 255.0);
            }
            gl.depth_mask(true);
            gl.disable(glow::BLEND);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.front_face(glow::CCW);
            gl.bind_vertex_array(None);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.use_program(None);
        }
    }

    /// # Safety
    /// `m` belongs to this renderer and `gl` is the context it was made on, with the program bound.
    unsafe fn draw(&self, gl: &glow::Context, m: &GpuMesh, alpha_cut: f32) {
        let [r, g, b, a] = m.color;
        // SAFETY: as the function's contract says.
        unsafe {
            gl.uniform_4_f32(self.u_color.as_ref(), r, g, b, a);
            match m.texture {
                Some((tx, t)) => {
                    gl.bind_texture(glow::TEXTURE_2D, Some(tx));
                    gl.uniform_4_f32(
                        self.u_tex_mode.as_ref(),
                        t.color_map.max(1) as f32,
                        t.alpha_map as f32,
                        t.blending,
                        alpha_cut,
                    );
                }
                None => {
                    gl.bind_texture(glow::TEXTURE_2D, None);
                    gl.uniform_4_f32(self.u_tex_mode.as_ref(), 0.0, 0.0, 0.0, alpha_cut);
                }
            }
            match m.cull {
                Cull::None => gl.disable(glow::CULL_FACE),
                c => {
                    gl.enable(glow::CULL_FACE);
                    gl.cull_face(match c {
                        Cull::Front => glow::FRONT,
                        Cull::Back => glow::BACK,
                        _ => glow::FRONT_AND_BACK,
                    });
                }
            }
            gl.bind_vertex_array(Some(m.vao));
            let mode = if m.points { glow::POINTS } else { glow::TRIANGLES };
            gl.draw_elements(mode, m.count, glow::UNSIGNED_INT, 0);
        }
    }

    /// Free the GL objects (on the context they were made on).
    pub fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: the objects were created on `gl` and are dropped from `self` here, so they
        // are deleted once.
        unsafe {
            for m in self.meshes.drain(..) {
                gl.delete_vertex_array(m.vao);
                gl.delete_buffer(m.vbo);
                gl.delete_buffer(m.ebo);
            }
            for t in self.textures.drain(..) {
                gl.delete_texture(t);
            }
            gl.delete_program(self.program);
        }
    }
}

/// Interleave a mesh's vertices (position, normal, colour, texture coordinates).
pub fn interleave(m: &WorldMesh) -> Vec<f32> {
    let n = m.pos.len() / 3;
    let mut v = Vec::with_capacity(n * STRIDE);
    for i in 0..n {
        let get = |a: &[f32], k: usize, d: f32| a.get(i * k..i * k + k).map_or(vec![d; k], <[f32]>::to_vec);
        v.extend(get(&m.pos, 3, 0.0));
        v.extend(get(&m.nrm, 3, 0.0));
        v.extend(get(&m.clr, 4, 1.0));
        v.extend(get(&m.uv, 2, 0.0));
    }
    v
}

fn gl_wrap(w: u32) -> i32 {
    (match w {
        1 => glow::REPEAT,
        2 => glow::MIRRORED_REPEAT,
        _ => glow::CLAMP_TO_EDGE,
    }) as i32
}

fn upload_texture(gl: &glow::Context, img: &Rgba, t: &TexUse) -> Result<glow::Texture, String> {
    let (w, h) = (
        i32::try_from(img.width).map_err(|_| "texture too large")?,
        i32::try_from(img.height).map_err(|_| "texture too large")?,
    );
    if img.pixels.len() != (img.width * img.height * 4) as usize {
        return Err("texture data of the wrong size".into());
    }
    // SAFETY: a fresh texture on `gl`; the pixel data is exactly w * h RGBA8 (checked above).
    unsafe {
        let tx = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tx));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            w,
            h,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(&img.pixels)),
        );
        gl.generate_mipmap(glow::TEXTURE_2D);
        let mag = if t.linear { glow::LINEAR } else { glow::NEAREST };
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, mag as i32);
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR_MIPMAP_LINEAR as i32,
        );
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, gl_wrap(t.wrap[0]));
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, gl_wrap(t.wrap[1]));
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(tx)
    }
}

fn upload(
    gl: &glow::Context,
    m: &WorldMesh,
    texture: Option<(glow::Texture, TexUse)>,
) -> Result<Option<GpuMesh>, String> {
    let n = m.pos.len() / 3;
    // indices that point past the vertices would read outside the buffer: drop the mesh
    if m.indices.is_empty() || m.indices.iter().any(|&i| i as usize >= n) {
        return Ok(None);
    }
    let count = i32::try_from(m.indices.len()).map_err(|_| "mesh too large".to_string())?;
    let verts = interleave(m);
    let bytes: Vec<u8> = verts.iter().flat_map(|f| f.to_ne_bytes()).collect();
    let idx: Vec<u8> = m.indices.iter().flat_map(|i| i.to_ne_bytes()).collect();
    let mat = m.material;
    let color = [
        mat.diffuse[0],
        mat.diffuse[1],
        mat.diffuse[2],
        mat.alpha.clamp(0.0, 1.0),
    ];
    // SAFETY: fresh objects on `gl`; the attribute layout matches `interleave` (STRIDE floats)
    // and the index buffer holds `count` u32s, all below the vertex count (checked above).
    unsafe {
        let vao = gl.create_vertex_array()?;
        let vbo = gl.create_buffer()?;
        let ebo = gl.create_buffer()?;
        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::DYNAMIC_DRAW);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
        gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &idx, glow::STATIC_DRAW);
        let stride = (STRIDE * 4) as i32;
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 3, glow::FLOAT, false, stride, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_f32(1, 3, glow::FLOAT, false, stride, 12);
        gl.enable_vertex_attrib_array(2);
        gl.vertex_attrib_pointer_f32(2, 4, glow::FLOAT, false, stride, 24);
        gl.enable_vertex_attrib_array(3);
        gl.vertex_attrib_pointer_f32(3, 2, glow::FLOAT, false, stride, 40);
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        Ok(Some(GpuMesh {
            source: 0,
            vertices: n,
            vao,
            vbo,
            ebo,
            count,
            points: m.points,
            cull: m.cull,
            color,
            translucent: mat.translucent,
            texture,
        }))
    }
}

fn compile(gl: &glow::Context) -> Result<glow::Program, String> {
    let header = shader_header(gl);
    // SAFETY: shaders and the program are created, used and (on failure) deleted on `gl` here.
    unsafe {
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, src) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, &format!("{header}{src}"));
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                let log = gl.get_shader_info_log(s);
                gl.delete_shader(s);
                for s in shaders {
                    gl.delete_shader(s);
                }
                gl.delete_program(program);
                return Err(format!("3D shader didn't compile: {log}"));
            }
            gl.attach_shader(program, s);
            shaders.push(s);
        }
        gl.link_program(program);
        let ok = gl.get_program_link_status(program);
        let log = gl.get_program_info_log(program);
        for s in shaders {
            gl.detach_shader(program, s);
            gl.delete_shader(s);
        }
        if !ok {
            gl.delete_program(program);
            return Err(format!("3D shaders didn't link: {log}"));
        }
        Ok(program)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use svr_render3d::model::Material;

    #[test]
    fn interleaves_and_pads_missing_attributes() {
        let m = WorldMesh {
            dobj: 0,
            joint: 0,
            pos: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            nrm: vec![0.0, 1.0, 0.0],
            clr: vec![],
            uv: vec![0.5, 0.25],
            texture: None,
            indices: vec![0, 1, 0],
            points: false,
            cull: Cull::None,
            material: Material {
                diffuse: [1.0; 4],
                ambient: [0.5; 4],
                alpha: 1.0,
                render_mode: 0,
                translucent: false,
            },
        };
        let v = interleave(&m);
        assert_eq!(v.len(), 2 * STRIDE);
        assert_eq!(
            &v[0..12],
            &[1.0, 2.0, 3.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.5, 0.25]
        );
        assert_eq!(&v[12..18], &[4.0, 5.0, 6.0, 0.0, 0.0, 0.0]);
        assert_eq!(&v[22..24], &[0.0, 0.0]);
    }
}
