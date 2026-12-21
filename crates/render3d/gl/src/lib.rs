//! The live 3D view's OpenGL side (plan step 6.6): draws the world-space meshes `svr-render3d`
//! makes, with glow, inside whatever GL context the caller has (an `egui::PaintCallback` in the
//! app, eframe's context in the dev example).
//!
//! This is the only 3D package with `unsafe`: glow's functions are all `unsafe fn`. The unsafe
//! blocks only call glow with objects this module created on the same context; no file data is
//! parsed here (that stays in `svr-render3d`, which forbids unsafe code).
//!
//! Materials are drawn as HSDLib's viewer draws them (see [`shader`]): up to four textures with
//! their passes, operations and TEV stages, per-pixel lights and fog per mesh group (a stage's
//! parts each have their own), the PE's blending, depth and alpha tests, and opaque meshes
//! before see-through ones.

#![deny(unsafe_op_in_unsafe_fn)]

mod particles;
mod shader;

pub use particles::ParticleRenderer;

use glam::{Mat3, Mat4, Vec3, Vec4};
use glow::HasContext;
use std::collections::HashMap;
use svr_render3d::billboard::Billboard;
use svr_render3d::gx::texture::Rgba;
use svr_render3d::material::{Lighting, MAX_LIGHTS};
use svr_render3d::model::{Cull, MAX_TEX, Material, WorldMesh, rmode, tflag};

/// Floats a vertex: position 3, normal 3, colour 4, TEX0 2, TEX1 2.
const STRIDE: usize = 14;

/// PE flag: depth writes (HSDLib's `ZUPDATE`).
const PE_ZUPDATE: u8 = 1 << 5;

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
    material: Material,
    billboard: Option<Billboard>,
    /// Which [`StageRenderer::set_lighting`] group lights it.
    group: usize,
    visible: bool,
}

/// What a frame is drawn with.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub view_proj: Mat4,
    /// Towards the default light (for groups without lighting of their own), world space.
    pub light: Vec3,
    /// Clear the viewport to this colour first.
    pub clear: Option<[f32; 4]>,
    /// Clear the depth buffer first (off to draw more renderers into the same picture).
    pub clear_depth: bool,
}

macro_rules! uniforms {
    ($($name:ident),* $(,)?) => {
        #[derive(Default)]
        struct Uniforms { $($name: Option<glow::UniformLocation>,)* }
        impl Uniforms {
            fn find(gl: &glow::Context, program: glow::Program) -> Uniforms {
                // SAFETY: `program` was linked on `gl`.
                unsafe { Uniforms { $($name: gl.get_uniform_location(program, stringify!($name)),)* } }
            }
        }
    };
}

uniforms!(
    u_view_proj,
    u_model,
    u_point_size,
    u_eye,
    u_view_rot,
    u_amb_color,
    u_dif_color,
    u_spec_color,
    u_alpha,
    u_shininess,
    u_mode,
    u_ambient,
    u_light_pos,
    u_light_color,
    u_light_atten,
    u_fog,
    u_fog_color,
    u_tex,
    u_tex_blend,
    u_tex_mtx,
    u_s0,
    u_s1,
    u_s2,
    u_s3,
    u_tev,
    u_tev_cin,
    u_tev_ain,
    u_tev_k,
    u_tev_0,
    u_tev_1,
    u_alpha_test,
    u_alpha_ref,
    u_alpha_cut,
    u_tint,
    u_glow,
    u_glow_dir,
    u_glow_mode,
);

/// A light only on one model (a fighter's colour animation, `svr_render3d::colanim`): its
/// colour and strength (alpha), the direction it shines from (world space) and whether it is
/// added over the model's colours (else it lights the materials as one more light).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub rgba: [f32; 4],
    pub dir: Vec3,
    pub on_top: bool,
}

/// Meshes uploaded to one GL context. Call [`StageRenderer::destroy`] on that context when done.
pub struct StageRenderer {
    program: glow::Program,
    u: Uniforms,
    meshes: Vec<GpuMesh>,
    /// One texture per image (`None`: it didn't upload).
    textures: Vec<Option<glow::Texture>>,
    /// One sampler per (wrap S, wrap T, linear).
    samplers: HashMap<([u32; 2], bool), glow::Sampler>,
    /// Lighting per group (a group without: the default, towards `Frame::light`).
    lighting: Vec<Option<Lighting>>,
}

fn shader_header(gl: &glow::Context) -> &'static str {
    if gl.version().is_embedded {
        "#version 300 es\nprecision highp float;\nprecision highp int;\n"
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
        let mut r = StageRenderer {
            program,
            u: Uniforms::find(gl, program),
            meshes: Vec::new(),
            textures: Vec::new(),
            samplers: HashMap::new(),
            lighting: Vec::new(),
        };
        let made = (|| -> Result<(), String> {
            for img in images {
                // (an image that doesn't upload is drawn untextured, not an error for the scene)
                r.textures.push(upload_texture(gl, img).ok());
            }
            for wrap_s in 0..3 {
                for wrap_t in 0..3 {
                    for linear in [false, true] {
                        r.samplers.insert(
                            ([wrap_s, wrap_t], linear),
                            make_sampler(gl, [wrap_s, wrap_t], linear)?,
                        );
                    }
                }
            }
            for (source, m) in meshes.into_iter().enumerate() {
                if let Some(g) = upload(gl, m)? {
                    r.meshes.push(GpuMesh { source, ..g });
                }
            }
            Ok(())
        })();
        match made {
            Ok(()) => Ok(r),
            Err(e) => {
                r.destroy(gl);
                Err(e)
            }
        }
    }

    /// Replace the vertices of the meshes with new ones in the same order as given to
    /// [`StageRenderer::new`] (the same model in another pose). A mesh whose vertex count changed
    /// keeps its old vertices. (Materials: [`StageRenderer::update_materials`].)
    pub fn update_vertices(&mut self, gl: &glow::Context, meshes: &[WorldMesh]) {
        for g in &mut self.meshes {
            let Some(m) = meshes.get(g.source) else { continue };
            if m.pos.len() != g.vertices * 3 {
                continue;
            }
            g.billboard = m.billboard;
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

    /// New materials (material animation), by the meshes' order in [`StageRenderer::new`].
    pub fn update_materials(&mut self, materials: &[Material]) {
        for g in &mut self.meshes {
            if let Some(m) = materials.get(g.source) {
                g.material = *m;
            }
        }
    }

    /// Show or hide meshes (joint visibility animation), by their order in
    /// [`StageRenderer::new`]; meshes past the end of `visible` are shown.
    pub fn set_visible(&mut self, visible: &[bool]) {
        for g in &mut self.meshes {
            g.visible = visible.get(g.source).copied().unwrap_or(true);
        }
    }

    /// Which lighting group each mesh is lit by (by their order in [`StageRenderer::new`]).
    pub fn set_groups(&mut self, group_of: &[usize]) {
        for g in &mut self.meshes {
            g.group = group_of.get(g.source).copied().unwrap_or(0);
        }
    }

    /// The lights and fog of a group (see [`StageRenderer::set_groups`]).
    pub fn set_lighting(&mut self, group: usize, lighting: Lighting) {
        if self.lighting.len() <= group {
            self.lighting.resize(group + 1, None);
        }
        if let Some(slot) = self.lighting.get_mut(group) {
            *slot = Some(lighting);
        }
    }

    pub fn texture_count(&self) -> usize {
        self.textures.iter().flatten().count()
    }

    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    /// Draw into the current viewport: opaque meshes first, then see-through ones. Leaves depth
    /// testing and blending off and depth writes on.
    pub fn paint(&self, gl: &glow::Context, frame: &Frame) {
        self.paint_tinted(gl, frame, [0.0; 4]);
    }

    /// [`StageRenderer::paint`] with a flat colour mixed over everything: `[r, g, b, amount]`
    /// (amount 0 draws it as it is).
    pub fn paint_tinted(&self, gl: &glow::Context, frame: &Frame, tint: [f32; 4]) {
        self.paint_lit(gl, frame, tint, None);
    }

    /// [`StageRenderer::paint_tinted`] with a light of the model's own ([`Glow`]).
    pub fn paint_lit(&self, gl: &glow::Context, frame: &Frame, tint: [f32; 4], glow: Option<Glow>) {
        let inv = frame.view_proj.inverse();
        let e = inv * Vec4::new(0.0, 0.0, 1.0, 0.0);
        let eye = if e.w.abs() > 1e-9 {
            e.truncate() / e.w
        } else {
            Vec3::ZERO
        };
        let far = inv * Vec4::new(0.0, 0.0, 1.0, 1.0);
        let far = if far.w.abs() > 1e-9 {
            far.truncate() / far.w
        } else {
            eye - Vec3::Z
        };
        let forward = (far - eye).normalize_or(-Vec3::Z);
        let view = svr_render3d::camera::look_at(eye, eye + forward, Vec3::Y);
        let view_rot = Mat3::from_mat4(view);
        let default_lighting = {
            let mut l = Lighting::default();
            if let Some(first) = l.lights.first_mut() {
                first.position = frame.light.normalize_or(Vec3::Y).to_array();
            }
            l
        };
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
            // GX winds front faces clockwise
            gl.front_face(glow::CW);
            if !gl.version().is_embedded {
                gl.enable(glow::PROGRAM_POINT_SIZE);
            }
            gl.use_program(Some(self.program));
            let u = &self.u;
            gl.uniform_matrix_4_f32_slice(u.u_view_proj.as_ref(), false, &frame.view_proj.to_cols_array());
            gl.uniform_1_f32(u.u_point_size.as_ref(), 3.0);
            gl.uniform_3_f32(u.u_eye.as_ref(), eye.x, eye.y, eye.z);
            gl.uniform_matrix_3_f32_slice(u.u_view_rot.as_ref(), false, &view_rot.to_cols_array());
            let [r, g, b, a] = tint;
            gl.uniform_4_f32(u.u_tint.as_ref(), r, g, b, a.clamp(0.0, 1.0));
            match glow {
                Some(Glow {
                    rgba: [r, g, b, a],
                    dir,
                    on_top,
                }) => {
                    let d = dir.normalize_or(Vec3::Z);
                    gl.uniform_4_f32(u.u_glow.as_ref(), r, g, b, a);
                    gl.uniform_3_f32(u.u_glow_dir.as_ref(), d.x, d.y, d.z);
                    gl.uniform_1_i32(u.u_glow_mode.as_ref(), if on_top { 1 } else { 2 });
                }
                None => gl.uniform_1_i32(u.u_glow_mode.as_ref(), 0),
            }
            for (i, s) in [&u.u_s0, &u.u_s1, &u.u_s2, &u.u_s3].into_iter().enumerate() {
                gl.uniform_1_i32(s.as_ref(), i as i32);
            }
            let mut current = None;
            for translucent in [false, true] {
                for m in self
                    .meshes
                    .iter()
                    .filter(|m| m.visible && m.material.translucent() == translucent)
                {
                    if current != Some(m.group) {
                        current = Some(m.group);
                        let l = self
                            .lighting
                            .get(m.group)
                            .and_then(Option::as_ref)
                            .unwrap_or(&default_lighting);
                        self.set_lights(gl, l);
                    }
                    let model = m.billboard.map_or(Mat4::IDENTITY, |b| b.turned(view));
                    gl.uniform_matrix_4_f32_slice(u.u_model.as_ref(), false, &model.to_cols_array());
                    self.draw(gl, m);
                }
            }
            gl.depth_mask(true);
            gl.depth_func(glow::LESS);
            gl.blend_equation(glow::FUNC_ADD);
            gl.disable(glow::BLEND);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.front_face(glow::CCW);
            gl.bind_vertex_array(None);
            for i in 0..MAX_TEX as u32 {
                gl.active_texture(glow::TEXTURE0 + i);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_sampler(i, None);
            }
            gl.active_texture(glow::TEXTURE0);
            gl.use_program(None);
        }
    }

    /// # Safety
    /// `gl` is the context this renderer was made on, with its program bound.
    unsafe fn set_lights(&self, gl: &glow::Context, l: &Lighting) {
        let (mut pos, mut color, mut atten) = ([0f32; 16], [0f32; 16], [0f32; 12]);
        for (i, lu) in l.lights.iter().take(MAX_LIGHTS).enumerate() {
            pos[i * 4..i * 4 + 3].copy_from_slice(&lu.position);
            pos[i * 4 + 3] = if lu.infinite { 1.0 } else { 2.0 };
            color[i * 4..i * 4 + 3].copy_from_slice(&lu.color);
            color[i * 4 + 3] = f32::from(u8::from(lu.diffuse) + 2 * u8::from(lu.specular));
            atten[i * 3..i * 3 + 3].copy_from_slice(&lu.atten);
        }
        let u = &self.u;
        let (fog, fog_color) = match l.fog {
            Some(f) => ([f.kind as f32, f.start, f.end], f.color),
            None => ([0.0; 3], [0.0; 4]),
        };
        // SAFETY: as the function's contract says; the slices have the arrays' lengths.
        unsafe {
            gl.uniform_3_f32_slice(u.u_ambient.as_ref(), &l.ambient);
            gl.uniform_4_f32_slice(u.u_light_pos.as_ref(), &pos);
            gl.uniform_4_f32_slice(u.u_light_color.as_ref(), &color);
            gl.uniform_3_f32_slice(u.u_light_atten.as_ref(), &atten);
            gl.uniform_3_f32_slice(u.u_fog.as_ref(), &fog);
            gl.uniform_4_f32_slice(u.u_fog_color.as_ref(), &fog_color);
        }
    }

    /// # Safety
    /// `m` belongs to this renderer and `gl` is the context it was made on, with the program bound.
    unsafe fn draw(&self, gl: &glow::Context, m: &GpuMesh) {
        let mat = &m.material;
        let u = &self.u;
        let rm = mat.render_mode;
        let flag = |b: bool| i32::from(b);
        let mode = [
            flag(mat.joint_flags & svr_render3d::model::jlight::LIGHTING != 0 && rm & rmode::DIFFUSE != 0),
            flag(mat.joint_flags & svr_render3d::model::jlight::SPECULAR != 0 && rm & rmode::SPECULAR != 0),
            flag(rm & rmode::CONSTANT != 0),
            flag(rm & rmode::VERTEX != 0),
        ];
        let (mut tex, mut blend, mut mtx) = ([0i32; 16], [0f32; 4], [0f32; 36]);
        let (mut tev, mut cin, mut ain) = ([0i32; 16], [0i32; 16], [0i32; 16]);
        let (mut k, mut t0, mut t1) = ([0f32; 16], [0f32; 16], [0f32; 16]);
        let mut bound = [None; MAX_TEX];
        for (i, t) in mat.textures.iter().enumerate().take(MAX_TEX) {
            mtx[i * 9..i * 9 + 9].copy_from_slice(&Mat3::IDENTITY.to_cols_array());
            let Some(t) = t else { continue };
            let Some(Some(gt)) = self.textures.get(t.image) else {
                continue;
            };
            if !mat.texture_enabled(i) {
                continue;
            }
            bound[i] = Some((
                *gt,
                self.samplers.get(&(t.wrap.map(|w| w.min(2)), t.linear)).copied(),
            ));
            let coord = if t.flags & tflag::COORD_MASK == tflag::COORD_REFLECTION {
                2
            } else {
                i32::from(t.src == 5)
            };
            tex[i * 4..i * 4 + 4].copy_from_slice(&[
                1,
                coord,
                ((t.flags >> 4) & 0xf) as i32,
                (t.color_map() | (t.alpha_map() << 4)) as i32,
            ]);
            blend[i] = t.blending;
            mtx[i * 9..i * 9 + 9].copy_from_slice(&t.matrix().to_cols_array());
            if let Some(d) = &t.tev {
                let on = flag(d.active & (1 << 30) != 0)
                    | (flag(d.active & (1 << 31) != 0) << 1)
                    | (flag(d.color_clamp != 0) << 2)
                    | (flag(d.alpha_clamp != 0) << 3);
                let pair = |c: u8, a: u8| i32::from(c) | (i32::from(a) << 8);
                tev[i * 4..i * 4 + 4].copy_from_slice(&[
                    on,
                    pair(d.color_op, d.alpha_op),
                    pair(d.color_bias, d.alpha_bias),
                    pair(d.color_scale, d.alpha_scale),
                ]);
                cin[i * 4..i * 4 + 4].copy_from_slice(&d.color_in.map(i32::from));
                ain[i * 4..i * 4 + 4].copy_from_slice(&d.alpha_in.map(i32::from));
                k[i * 4..i * 4 + 4].copy_from_slice(&d.konst);
                t0[i * 4..i * 4 + 4].copy_from_slice(&d.tev0);
                t1[i * 4..i * 4 + 4].copy_from_slice(&d.tev1);
            }
        }
        let translucent = mat.translucent();
        // SAFETY: as the function's contract says; the slices have the arrays' lengths.
        unsafe {
            gl.uniform_4_f32_slice(u.u_amb_color.as_ref(), &mat.ambient);
            gl.uniform_4_f32_slice(u.u_dif_color.as_ref(), &mat.diffuse);
            gl.uniform_4_f32_slice(u.u_spec_color.as_ref(), &mat.specular);
            gl.uniform_1_f32(u.u_alpha.as_ref(), mat.alpha);
            gl.uniform_1_f32(u.u_shininess.as_ref(), mat.shininess);
            gl.uniform_4_i32_slice(u.u_mode.as_ref(), &mode);
            gl.uniform_4_i32_slice(u.u_tex.as_ref(), &tex);
            gl.uniform_1_f32_slice(u.u_tex_blend.as_ref(), &blend);
            gl.uniform_matrix_3_f32_slice(u.u_tex_mtx.as_ref(), false, &mtx);
            gl.uniform_4_i32_slice(u.u_tev.as_ref(), &tev);
            gl.uniform_4_i32_slice(u.u_tev_cin.as_ref(), &cin);
            gl.uniform_4_i32_slice(u.u_tev_ain.as_ref(), &ain);
            gl.uniform_4_f32_slice(u.u_tev_k.as_ref(), &k);
            gl.uniform_4_f32_slice(u.u_tev_0.as_ref(), &t0);
            gl.uniform_4_f32_slice(u.u_tev_1.as_ref(), &t1);
            for (i, b) in bound.iter().enumerate() {
                gl.active_texture(glow::TEXTURE0 + i as u32);
                match b {
                    Some((t, s)) => {
                        gl.bind_texture(glow::TEXTURE_2D, Some(*t));
                        gl.bind_sampler(i as u32, *s);
                    }
                    None => gl.bind_texture(glow::TEXTURE_2D, None),
                }
            }
            match mat.pe {
                Some(pe) => {
                    gl.uniform_3_i32(
                        u.u_alpha_test.as_ref(),
                        i32::from(pe.alpha_op),
                        i32::from(pe.alpha_comp0),
                        i32::from(pe.alpha_comp1),
                    );
                    gl.uniform_2_f32(u.u_alpha_ref.as_ref(), mat.alpha_ref[0], mat.alpha_ref[1]);
                    match pe.kind {
                        1 => {
                            gl.enable(glow::BLEND);
                            gl.blend_equation(glow::FUNC_ADD);
                            gl.blend_func(gx_blend(pe.src, true), gx_blend(pe.dst, false));
                        }
                        3 => {
                            gl.enable(glow::BLEND);
                            gl.blend_equation(glow::FUNC_REVERSE_SUBTRACT);
                            gl.blend_func(glow::ONE, glow::ONE);
                        }
                        _ => gl.disable(glow::BLEND),
                    }
                    gl.depth_func(glow::NEVER + u32::from(pe.z_comp.min(7)));
                    gl.depth_mask(rm & rmode::NO_ZUPDATE == 0 && pe.flags & PE_ZUPDATE != 0);
                }
                None => {
                    gl.uniform_3_i32(u.u_alpha_test.as_ref(), -1, 7, 7);
                    gl.uniform_1_f32(
                        u.u_alpha_cut.as_ref(),
                        if translucent { 1.0 / 255.0 } else { 0.5 },
                    );
                    if translucent {
                        gl.enable(glow::BLEND);
                        gl.blend_equation(glow::FUNC_ADD);
                        gl.blend_func_separate(
                            glow::SRC_ALPHA,
                            glow::ONE_MINUS_SRC_ALPHA,
                            glow::ONE,
                            glow::ONE_MINUS_SRC_ALPHA,
                        );
                    } else {
                        gl.disable(glow::BLEND);
                    }
                    gl.depth_func(glow::LEQUAL);
                    gl.depth_mask(rm & rmode::NO_ZUPDATE == 0 && !translucent);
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
            for t in self.textures.drain(..).flatten() {
                gl.delete_texture(t);
            }
            for (_, s) in self.samplers.drain() {
                gl.delete_sampler(s);
            }
            gl.delete_program(self.program);
        }
    }
}

/// A GX blend factor as GL's: GX's colour factors are the other side's colour as a source
/// factor (GX spec) and the source colour as a destination factor.
fn gx_blend(f: u8, src: bool) -> u32 {
    match (f, src) {
        (0, _) => glow::ZERO,
        (1, _) => glow::ONE,
        (2, true) => glow::DST_COLOR,
        (2, false) => glow::SRC_COLOR,
        (3, true) => glow::ONE_MINUS_DST_COLOR,
        (3, false) => glow::ONE_MINUS_SRC_COLOR,
        (4, _) => glow::SRC_ALPHA,
        (5, _) => glow::ONE_MINUS_SRC_ALPHA,
        (6, _) => glow::DST_ALPHA,
        _ => glow::ONE_MINUS_DST_ALPHA,
    }
}

/// Interleave a mesh's vertices (position, normal, colour, TEX0, TEX1).
pub fn interleave(m: &WorldMesh) -> Vec<f32> {
    let n = m.pos.len() / 3;
    let mut v = Vec::with_capacity(n * STRIDE);
    for i in 0..n {
        let get = |a: &[f32], k: usize, d: f32| a.get(i * k..i * k + k).map_or(vec![d; k], <[f32]>::to_vec);
        v.extend(get(&m.pos, 3, 0.0));
        v.extend(get(&m.nrm, 3, 0.0));
        v.extend(get(&m.clr, 4, 1.0));
        v.extend(get(&m.uv, 2, 0.0));
        v.extend(get(&m.uv1, 2, 0.0));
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

fn make_sampler(gl: &glow::Context, wrap: [u32; 2], linear: bool) -> Result<glow::Sampler, String> {
    // SAFETY: a fresh sampler on `gl`, set up with valid enums.
    unsafe {
        let s = gl.create_sampler()?;
        let mag = if linear { glow::LINEAR } else { glow::NEAREST };
        gl.sampler_parameter_i32(s, glow::TEXTURE_MAG_FILTER, mag as i32);
        gl.sampler_parameter_i32(s, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
        gl.sampler_parameter_i32(s, glow::TEXTURE_WRAP_S, gl_wrap(wrap[0]));
        gl.sampler_parameter_i32(s, glow::TEXTURE_WRAP_T, gl_wrap(wrap[1]));
        Ok(s)
    }
}

fn upload_texture(gl: &glow::Context, img: &Rgba) -> Result<glow::Texture, String> {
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
        gl.tex_parameter_i32(
            glow::TEXTURE_2D,
            glow::TEXTURE_MIN_FILTER,
            glow::LINEAR_MIPMAP_LINEAR as i32,
        );
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(tx)
    }
}

fn upload(gl: &glow::Context, m: &WorldMesh) -> Result<Option<GpuMesh>, String> {
    let n = m.pos.len() / 3;
    // indices that point past the vertices would read outside the buffer: drop the mesh
    if m.indices.is_empty() || m.indices.iter().any(|&i| i as usize >= n) {
        return Ok(None);
    }
    let count = i32::try_from(m.indices.len()).map_err(|_| "mesh too large".to_string())?;
    let verts = interleave(m);
    let bytes: Vec<u8> = verts.iter().flat_map(|f| f.to_ne_bytes()).collect();
    let idx: Vec<u8> = m.indices.iter().flat_map(|i| i.to_ne_bytes()).collect();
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
        for (loc, size, at) in [(0, 3, 0), (1, 3, 3), (2, 4, 6), (3, 2, 10), (4, 2, 12)] {
            gl.enable_vertex_attrib_array(loc);
            gl.vertex_attrib_pointer_f32(loc, size, glow::FLOAT, false, stride, at * 4);
        }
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
            material: m.material,
            billboard: m.billboard,
            group: 0,
            visible: true,
        }))
    }
}

fn compile(gl: &glow::Context) -> Result<glow::Program, String> {
    compile_program(gl, shader::VERTEX, shader::FRAGMENT)
}

/// Compile and link a vertex and a fragment shader (the GLSL header is added here).
fn compile_program(gl: &glow::Context, vertex: &str, fragment: &str) -> Result<glow::Program, String> {
    let header = shader_header(gl);
    // SAFETY: shaders and the program are created, used and (on failure) deleted on `gl` here.
    unsafe {
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        for (kind, src) in [(glow::VERTEX_SHADER, vertex), (glow::FRAGMENT_SHADER, fragment)] {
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

    #[test]
    fn interleaves_and_pads_missing_attributes() {
        let m = WorldMesh {
            dobj: 0,
            joint: 0,
            pos: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            nrm: vec![0.0, 1.0, 0.0],
            clr: vec![],
            uv: vec![0.5, 0.25],
            uv1: vec![],
            indices: vec![0, 1, 0],
            points: false,
            cull: Cull::None,
            material: Material::plain(),
            billboard: None,
        };
        let v = interleave(&m);
        assert_eq!(v.len(), 2 * STRIDE);
        assert_eq!(
            &v[0..14],
            &[
                1.0, 2.0, 3.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.5, 0.25, 0.0, 0.0
            ]
        );
        assert_eq!(&v[14..20], &[4.0, 5.0, 6.0, 0.0, 0.0, 0.0]);
        assert_eq!(&v[24..28], &[0.0; 4]);
    }

    #[test]
    fn gx_colour_factors_swap_sides() {
        assert_eq!(gx_blend(2, true), glow::DST_COLOR);
        assert_eq!(gx_blend(2, false), glow::SRC_COLOR);
        assert_eq!(gx_blend(5, true), glow::ONE_MINUS_SRC_ALPHA);
    }
}
