//! Particles (see `svr_render3d::particles`): quads facing the camera, textured from their bank's
//! images and coloured as HSDLib's particle shader does (`ps.frag`, MIT): the texture times the
//! prim colour, or a lerp from the env to the prim colour by the texture, then the GX alpha test.

use super::{Frame, upload_texture};
use glow::HasContext;
use svr_render3d::gx::texture::Rgba;
use svr_render3d::particles::Sprite;
use svr_render3d::particles::draw::Blend;

/// Floats a vertex: position 3, texture coordinate 2, alpha 1, prim 4, env 4, flags 2.
const STRIDE: usize = 16;

const VERTEX: &str = r#"
layout(location = 0) in vec3 a_pos;
layout(location = 1) in vec2 a_uv;
layout(location = 2) in float a_alpha;
layout(location = 3) in vec4 a_prim;
layout(location = 4) in vec4 a_env;
layout(location = 5) in vec2 a_flags;
uniform mat4 u_view_proj;
out vec2 v_uv;
out float v_alpha;
out vec4 v_prim;
out vec4 v_env;
out vec2 v_flags;
void main() {
    gl_Position = u_view_proj * vec4(a_pos, 1.0);
    v_uv = a_uv;
    v_alpha = a_alpha;
    v_prim = a_prim;
    v_env = a_env;
    v_flags = a_flags;
}
"#;

const FRAGMENT: &str = r#"
in vec2 v_uv;
in float v_alpha;
in vec4 v_prim;
in vec4 v_env;
in vec2 v_flags;
out vec4 o_color;
uniform sampler2D u_tex;
// x: op, y, z: comparisons
uniform ivec3 u_alpha_test;
uniform vec2 u_alpha_ref;

bool cmp(int comp, float r, float a) {
    return comp == 7 || (comp == 1 && a < r) || (comp == 2 && a == r) || (comp == 3 && a <= r)
        || (comp == 4 && a > r) || (comp == 5 && a != r) || (comp == 6 && a >= r);
}

void main() {
    vec4 t = v_flags.x > 0.5 ? texture(u_tex, v_uv) : vec4(1.0);
    vec4 c = v_flags.y > 0.5 ? mix(v_env, v_prim, t) : t * v_prim;
    c.a *= v_alpha;
    bool r0 = cmp(u_alpha_test.y, u_alpha_ref.x, c.a);
    bool r1 = cmp(u_alpha_test.z, u_alpha_ref.y, c.a);
    int op = u_alpha_test.x;
    bool pass = op == 0 ? (r0 && r1) : op == 1 ? (r0 || r1) : op == 2 ? (r0 != r1) : (r0 == r1);
    if (!pass || c.a <= 0.0) discard;
    o_color = c;
}
"#;

/// Particle textures uploaded to one GL context, and a buffer to draw sprites from. Call
/// [`ParticleRenderer::destroy`] on that context when done.
pub struct ParticleRenderer {
    program: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    textures: Vec<Option<glow::Texture>>,
    u_view_proj: Option<glow::UniformLocation>,
    u_tex: Option<glow::UniformLocation>,
    u_alpha_test: Option<glow::UniformLocation>,
    u_alpha_ref: Option<glow::UniformLocation>,
}

/// What a run of sprites drawn in one call shares.
#[derive(Clone, Copy, PartialEq)]
struct State {
    image: Option<usize>,
    blend: Blend,
    depth: bool,
    nearest: bool,
    mirror: [bool; 2],
    alpha_test: (u8, [u8; 2], [u8; 2]),
}

impl ParticleRenderer {
    /// Compile the shaders and upload `images` (a bank's, indexed by its sprites).
    pub fn new(gl: &glow::Context, images: &[Rgba]) -> Result<ParticleRenderer, String> {
        let program = super::compile_program(gl, VERTEX, FRAGMENT)?;
        // SAFETY: fresh objects on `gl`; the attribute layout matches `STRIDE` floats a vertex.
        let (vao, vbo) = unsafe {
            let vao = gl.create_vertex_array()?;
            let vbo = gl.create_buffer()?;
            gl.bind_vertex_array(Some(vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let stride = (STRIDE * 4) as i32;
            for (loc, size, at) in [(0, 3, 0), (1, 2, 3), (2, 1, 5), (3, 4, 6), (4, 4, 10), (5, 2, 14)] {
                gl.enable_vertex_attrib_array(loc);
                gl.vertex_attrib_pointer_f32(loc, size, glow::FLOAT, false, stride, at * 4);
            }
            gl.bind_vertex_array(None);
            (vao, vbo)
        };
        // SAFETY: `program` was linked on `gl`.
        let loc = |n: &str| unsafe { gl.get_uniform_location(program, n) };
        Ok(ParticleRenderer {
            program,
            vao,
            vbo,
            textures: images.iter().map(|i| upload_texture(gl, i).ok()).collect(),
            u_view_proj: loc("u_view_proj"),
            u_tex: loc("u_tex"),
            u_alpha_test: loc("u_alpha_test"),
            u_alpha_ref: loc("u_alpha_ref"),
        })
    }

    /// Draw `sprites` in order over what `frame` has drawn so far (no depth writes).
    pub fn paint(&self, gl: &glow::Context, frame: &Frame, sprites: &[Sprite]) {
        if sprites.is_empty() {
            return;
        }
        let mut verts: Vec<f32> = Vec::with_capacity(sprites.len() * 6 * STRIDE);
        let mut runs: Vec<(State, i32, i32)> = Vec::new();
        for s in sprites {
            let state = State {
                image: s
                    .image
                    .filter(|&i| self.textures.get(i).is_some_and(Option::is_some)),
                blend: s.blend,
                depth: s.depth_test,
                nearest: s.nearest,
                mirror: s.mirror,
                alpha_test: s.alpha_test,
            };
            let first = (verts.len() / STRIDE) as i32;
            let prim = s.prim.map(|c| f32::from(c) / 255.0);
            let env = s.env.map(|c| f32::from(c) / 255.0);
            let flags = [
                if state.image.is_some() { 1.0 } else { 0.0 },
                if s.prim_env { 1.0 } else { 0.0 },
            ];
            for k in [0usize, 1, 2, 0, 2, 3] {
                verts.extend_from_slice(&s.corners[k].to_array());
                verts.extend_from_slice(&s.uv[k]);
                verts.push(s.alpha[k]);
                match s.corner_prim {
                    Some(c) => verts.extend(c[k].map(|v| f32::from(v) / 255.0)),
                    None => verts.extend_from_slice(&prim),
                }
                verts.extend_from_slice(&env);
                verts.extend_from_slice(&flags);
            }
            match runs.last_mut() {
                Some((st, _, n)) if *st == state => *n += 6,
                _ => runs.push((state, first, 6)),
            }
        }
        // SAFETY: the program, buffers and textures were made on `gl` by `new`; the draws stay
        // inside the vertices uploaded just before.
        unsafe {
            gl.use_program(Some(self.program));
            gl.uniform_matrix_4_f32_slice(self.u_view_proj.as_ref(), false, &frame.view_proj.to_cols_array());
            gl.uniform_1_i32(self.u_tex.as_ref(), 0);
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.vbo));
            let bytes: Vec<u8> = verts.iter().flat_map(|f| f.to_ne_bytes()).collect();
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &bytes, glow::STREAM_DRAW);
            gl.disable(glow::CULL_FACE);
            gl.depth_mask(false);
            gl.enable(glow::BLEND);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_sampler(0, None);
            for (st, first, count) in runs {
                if st.depth {
                    gl.enable(glow::DEPTH_TEST);
                    gl.depth_func(glow::LEQUAL);
                } else {
                    gl.disable(glow::DEPTH_TEST);
                }
                match st.blend {
                    Blend::Alpha => {
                        gl.enable(glow::BLEND);
                        gl.blend_func_separate(
                            glow::SRC_ALPHA,
                            glow::ONE_MINUS_SRC_ALPHA,
                            glow::ZERO,
                            glow::ONE,
                        );
                    }
                    Blend::Add => {
                        gl.enable(glow::BLEND);
                        gl.blend_func_separate(glow::SRC_ALPHA, glow::ONE, glow::ZERO, glow::ONE);
                    }
                    Blend::Opaque => gl.disable(glow::BLEND),
                }
                let (op, comps, refs) = st.alpha_test;
                gl.uniform_3_i32(
                    self.u_alpha_test.as_ref(),
                    i32::from(op),
                    i32::from(comps[0]),
                    i32::from(comps[1]),
                );
                gl.uniform_2_f32(
                    self.u_alpha_ref.as_ref(),
                    f32::from(refs[0]) / 255.0,
                    f32::from(refs[1]) / 255.0,
                );
                let tex = st.image.and_then(|i| self.textures.get(i).copied().flatten());
                gl.bind_texture(glow::TEXTURE_2D, tex);
                if tex.is_some() {
                    let wrap = |m: bool| {
                        (if m {
                            glow::MIRRORED_REPEAT
                        } else {
                            glow::CLAMP_TO_EDGE
                        }) as i32
                    };
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, wrap(st.mirror[0]));
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, wrap(st.mirror[1]));
                    let mag = if st.nearest { glow::NEAREST } else { glow::LINEAR };
                    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, mag as i32);
                }
                gl.draw_arrays(glow::TRIANGLES, first, count);
            }
            gl.bind_vertex_array(None);
            gl.depth_mask(true);
            gl.enable(glow::DEPTH_TEST);
            gl.disable(glow::BLEND);
        }
    }

    /// Free the GL objects (on the context they were made on).
    pub fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: the objects were created on `gl` and are dropped from `self` here, so they are
        // deleted once.
        unsafe {
            for t in self.textures.drain(..).flatten() {
                gl.delete_texture(t);
            }
            gl.delete_vertex_array(self.vao);
            gl.delete_buffer(self.vbo);
            gl.delete_program(self.program);
        }
    }
}
