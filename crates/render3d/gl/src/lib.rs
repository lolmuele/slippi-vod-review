//! The live 3D view's OpenGL side (plan step 6.6): draws the world-space meshes `svr-render3d`
//! makes, with glow, inside whatever GL context the caller has (an `egui::PaintCallback` in the
//! app, eframe's context in the dev example).
//!
//! This is the only 3D package with `unsafe`: glow's functions are all `unsafe fn`. The unsafe
//! blocks only call glow with objects this module created on the same context; no file data is
//! parsed here (that stays in `svr-render3d`, which forbids unsafe code).
//!
//! Materials are drawn as the game's own library sets the GameCube up for them (see [`shader`]):
//! lit vertices, up to four textures with their passes, operations and TEV stages, fog, and the
//! PE's blending, depth and alpha tests. The game draws everything in three passes
//! ([`Pass`]); in which order the renderers' passes follow each other is the caller's.

#![deny(unsafe_op_in_unsafe_fn)]

mod canvas;
mod particles;
mod shader;

pub use canvas::{Canvas, Outer, Picture, Projector, Screen};
pub use particles::ParticleRenderer;

use glam::{Mat3, Mat4, Vec3};
use glow::HasContext;
use std::collections::HashMap;
use svr_render3d::billboard::Billboard;
use svr_render3d::effects::default_pe;
use svr_render3d::gx::texture::Rgba;
use svr_render3d::hsd::light::Fog;
use svr_render3d::material::{Lighting, MAX_LIGHTS};
use svr_render3d::model::{Cull, Layer, MAX_TEX, Material, Pass, WorldMesh, rmode, tflag};

/// Floats a vertex: position 3, normal 3, colour 4, TEX0 2, TEX1 2.
const STRIDE: usize = 14;

/// PE flags: colour writes, the depth test and depth writes.
const PE_COLOR: u8 = 1 << 0;
const PE_ZTEST: u8 = 1 << 4;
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
    origin: [f32; 3],
    /// See [`StageRenderer::set_groups`].
    group: u8,
    visible: bool,
}

/// The camera a frame is drawn with.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub view_proj: Mat4,
    /// World to camera space.
    pub view: Mat4,
    /// How high the picture is in pixels (points are 3 pixels wide in a picture 480 high).
    pub height: f32,
}

/// How a renderer's meshes are drawn.
#[derive(Clone, Copy)]
pub struct Style<'a> {
    pub lighting: &'a Lighting,
    pub fog: Option<Fog>,
    /// A flat colour mixed over everything: `[r, g, b, amount]` (amount 0: the materials' own).
    pub tint: [f32; 4],
    pub glow: Option<Glow>,
    /// Only the meshes of this group ([`StageRenderer::set_groups`]).
    pub group: Option<u8>,
    pub flat: Flat,
    /// The shadows on what takes shadows (at most [`MAX_SHADOWS`]).
    pub shadows: &'a [Projector<'a>],
    /// The scene's mirror image, for what mirrors it.
    pub mirror: Option<Projector<'a>>,
    /// What Pokémon Stadium's big screen shows (`None`: black).
    pub screen: Option<Screen<'a>>,
}

/// Shadows a surface can take.
pub const MAX_SHADOWS: usize = 5;

impl<'a> Style<'a> {
    /// Everything as its materials are, without fog.
    pub fn lit(lighting: &'a Lighting) -> Style<'a> {
        Style {
            lighting,
            fog: None,
            tint: [0.0; 4],
            glow: None,
            group: None,
            flat: Flat::No,
            shadows: &[],
            mirror: None,
            screen: None,
        }
    }
}

/// Drawing the shape of the meshes rather than their materials (Mr. Game & Watch's outline).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Flat {
    No,
    /// In this one colour, leaving the depth buffer as it is.
    Color([f32; 3]),
    /// Into the depth buffer only.
    Depth,
    /// Their whole shape in this one colour, whatever is before or behind (a shadow's picture).
    Shape([f32; 3]),
}

/// Clear the viewport to `color`, and its depth buffer.
pub fn clear(gl: &glow::Context, color: [f32; 3]) {
    let [r, g, b] = color;
    // SAFETY: clearing the bound framebuffer is always valid.
    unsafe {
        gl.color_mask(true, true, true, true);
        gl.depth_mask(true);
        gl.clear_color(r, g, b, 1.0);
        gl.clear_depth_f32(1.0);
        gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
    }
}

/// Clear the viewport's depth buffer: what is drawn next is before everything there.
pub fn clear_depth(gl: &glow::Context) {
    // SAFETY: clearing the bound framebuffer is always valid.
    unsafe {
        gl.depth_mask(true);
        gl.clear_depth_f32(1.0);
        gl.clear(glow::DEPTH_BUFFER_BIT);
    }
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
    u_view,
    u_model,
    u_point_size,
    u_eye,
    u_origin,
    u_raster,
    u_vertex_color,
    u_lit,
    u_specular,
    u_mat_ambient,
    u_dif_color,
    u_spec_color,
    u_shininess,
    u_ambient,
    u_lights,
    u_light_pos,
    u_light_color,
    u_light_dir,
    u_light_angle,
    u_light_dist,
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
    u_tint,
    u_glow,
    u_glow_dir,
    u_flat,
    u_projs,
    u_mirror,
    u_proj,
    u_p0,
    u_p1,
    u_p2,
    u_p3,
    u_p4,
    u_p5,
);

/// A light only on one model, added over its colours (a fighter's colour animation,
/// `svr_render3d::colanim`): its colour and strength (alpha), and the direction it shines from
/// (world space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    pub rgba: [f32; 4],
    pub dir: Vec3,
}

/// What a sampler depends on: the wrap modes, linear magnification, GX's minification filter.
type SamplerKey = ([u32; 2], bool, u8);

/// Meshes uploaded to one GL context. Call [`StageRenderer::destroy`] on that context when done.
pub struct StageRenderer {
    program: glow::Program,
    u: Uniforms,
    meshes: Vec<GpuMesh>,
    /// One texture per image, and whether it has smaller levels (`None`: it didn't upload).
    textures: Vec<Option<(glow::Texture, bool)>>,
    samplers: HashMap<SamplerKey, glow::Sampler>,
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
        };
        let made = (|| -> Result<(), String> {
            for img in images {
                // (an image that doesn't upload is drawn untextured, not an error for the scene)
                r.textures
                    .push(upload_texture(gl, img).ok().map(|t| (t, !img.mips.is_empty())));
            }
            for wrap_s in 0..3 {
                for wrap_t in 0..3 {
                    for linear in [false, true] {
                        for min in 0..6 {
                            let key = ([wrap_s, wrap_t], linear, min);
                            r.samplers.insert(key, make_sampler(gl, key)?);
                        }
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
            g.origin = m.origin;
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

    /// Put the meshes in groups (by their order in [`StageRenderer::new`]; all start in 0), to
    /// draw one group at a time ([`Style::group`]).
    pub fn set_groups(&mut self, group_of: &[u8]) {
        for g in &mut self.meshes {
            g.group = group_of.get(g.source).copied().unwrap_or(0);
        }
    }

    pub fn texture_count(&self) -> usize {
        self.textures.iter().flatten().count()
    }

    pub fn mesh_count(&self) -> usize {
        self.meshes.len()
    }

    /// Draw one pass of the meshes into the current viewport, in order. Leaves depth testing and
    /// blending off and depth writes on.
    pub fn paint(&self, gl: &glow::Context, frame: &Frame, pass: Pass, style: &Style) {
        let mine = |m: &&GpuMesh| {
            m.visible
                    && m.material.pass == pass
                    && style.group.is_none_or(|g| g == m.group)
                    // (shadows are of the body alone)
                    && (m.material.layer == Layer::Body || !matches!(style.flat, Flat::Shape(_)))
        };
        if !self.meshes.iter().any(|m| mine(&m)) {
            return;
        }
        let eye = frame.view.inverse().w_axis.truncate();
        // SAFETY: every object used was created on `gl` by `new` and is still alive (`destroy`
        // takes `self`); the uniform data are plain arrays of the right length.
        unsafe {
            gl.enable(glow::DEPTH_TEST);
            // GX winds front faces clockwise
            gl.front_face(glow::CW);
            if !gl.version().is_embedded {
                gl.enable(glow::PROGRAM_POINT_SIZE);
            }
            gl.use_program(Some(self.program));
            let u = &self.u;
            gl.uniform_matrix_4_f32_slice(u.u_view_proj.as_ref(), false, &frame.view_proj.to_cols_array());
            gl.uniform_matrix_4_f32_slice(u.u_view.as_ref(), false, &frame.view.to_cols_array());
            gl.uniform_1_f32(u.u_point_size.as_ref(), (frame.height / 160.0).max(1.0));
            gl.uniform_3_f32(u.u_eye.as_ref(), eye.x, eye.y, eye.z);
            let glow = style.glow.unwrap_or(Glow {
                rgba: [0.0; 4],
                dir: Vec3::Z,
            });
            let d = glow.dir.normalize_or(Vec3::Z);
            gl.uniform_3_f32(u.u_glow_dir.as_ref(), d.x, d.y, d.z);
            match style.flat {
                Flat::Color([r, g, b]) | Flat::Shape([r, g, b]) => {
                    gl.uniform_4_f32(u.u_flat.as_ref(), r, g, b, 1.0)
                }
                _ => gl.uniform_4_f32(u.u_flat.as_ref(), 0.0, 0.0, 0.0, 0.0),
            }
            for (i, s) in [&u.u_s0, &u.u_s1, &u.u_s2, &u.u_s3].into_iter().enumerate() {
                gl.uniform_1_i32(s.as_ref(), i as i32);
            }
            let units = [&u.u_p0, &u.u_p1, &u.u_p2, &u.u_p3, &u.u_p4, &u.u_p5];
            for (i, s) in units.into_iter().enumerate() {
                gl.uniform_1_i32(s.as_ref(), (MAX_TEX + i) as i32);
            }
            self.set_lights(gl, style.lighting);
            for m in self.meshes.iter().filter(mine) {
                let model = m.billboard.map_or(Mat4::IDENTITY, |b| b.turned(frame.view));
                gl.uniform_matrix_4_f32_slice(u.u_model.as_ref(), false, &model.to_cols_array());
                gl.uniform_3_f32_slice(u.u_origin.as_ref(), &m.origin);
                self.draw(gl, m, style, glow.rgba);
            }
            gl.color_mask(true, true, true, true);
            gl.depth_mask(true);
            gl.depth_func(glow::LESS);
            gl.blend_equation(glow::FUNC_ADD);
            gl.disable(glow::BLEND);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.front_face(glow::CCW);
            gl.bind_vertex_array(None);
            for i in 0..(MAX_TEX + MAX_SHADOWS + 1) as u32 {
                gl.active_texture(glow::TEXTURE0 + i);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.bind_sampler(i, None);
            }
            gl.active_texture(glow::TEXTURE0);
            gl.use_program(None);
        }
    }

    /// Every pass of the meshes of one group ([`StageRenderer::set_groups`]).
    pub fn paint_group(&self, gl: &glow::Context, frame: &Frame, style: &Style, group: u8) {
        let style = Style {
            group: Some(group),
            ..*style
        };
        self.paint_all(gl, frame, &style);
    }

    /// Every pass in order: all there is to draw of a scene of one renderer.
    pub fn paint_all(&self, gl: &glow::Context, frame: &Frame, style: &Style) {
        for pass in Pass::ALL {
            self.paint(gl, frame, pass, style);
        }
    }

    /// # Safety
    /// `gl` is the context this renderer was made on, with its program bound.
    unsafe fn set_lights(&self, gl: &glow::Context, l: &Lighting) {
        let (mut pos, mut color) = ([0f32; MAX_LIGHTS * 4], [0f32; MAX_LIGHTS * 4]);
        let mut three = [[0f32; MAX_LIGHTS * 3]; 3];
        let n = l.lights.len().min(MAX_LIGHTS);
        for (i, lu) in l.lights.iter().take(n).enumerate() {
            pos[i * 4..i * 4 + 3].copy_from_slice(&lu.position);
            pos[i * 4 + 3] = f32::from(u8::from(lu.infinite));
            color[i * 4..i * 4 + 3].copy_from_slice(&lu.color);
            color[i * 4 + 3] = f32::from(u8::from(lu.diffuse) + 2 * u8::from(lu.specular));
            for (to, v) in three.iter_mut().zip([lu.direction, lu.angle, lu.dist]) {
                to[i * 3..i * 3 + 3].copy_from_slice(&v);
            }
        }
        let u = &self.u;
        // SAFETY: as the function's contract says; the slices have the arrays' lengths.
        unsafe {
            gl.uniform_1_i32(u.u_lights.as_ref(), n as i32);
            gl.uniform_3_f32_slice(u.u_ambient.as_ref(), &l.ambient);
            gl.uniform_4_f32_slice(u.u_light_pos.as_ref(), &pos);
            gl.uniform_4_f32_slice(u.u_light_color.as_ref(), &color);
            gl.uniform_3_f32_slice(u.u_light_dir.as_ref(), &three[0]);
            gl.uniform_3_f32_slice(u.u_light_angle.as_ref(), &three[1]);
            gl.uniform_3_f32_slice(u.u_light_dist.as_ref(), &three[2]);
        }
    }

    /// # Safety
    /// `m` belongs to this renderer and `gl` is the context it was made on, with the program bound.
    unsafe fn draw(&self, gl: &glow::Context, m: &GpuMesh, style: &Style, glow_rgba: [f32; 4]) {
        let mat = &m.material;
        let u = &self.u;
        let rm = mat.render_mode;
        let flag = |b: bool| i32::from(b);
        // where the first colour channel comes from (`HSD_SetupChannelMode`)
        let raster = match rm & (rmode::CONSTANT | rmode::VERTEX | rmode::DIFFUSE) {
            rmode::VERTEX => 1,
            rmode::DIFFUSE => 2,
            _ => 0,
        };
        let (mut tex, mut blend, mut mtx) = ([0i32; 16], [0f32; 4], [0f32; 36]);
        let (mut tev, mut cin, mut ain) = ([0i32; 16], [0i32; 16], [0i32; 16]);
        let (mut k, mut t0, mut t1) = ([0f32; 16], [0f32; 16], [0f32; 16]);
        let mut bound = [None; MAX_TEX];
        // what is laid over it: the mirror image, then the shadows it takes
        let shadows = style.shadows.iter().take(MAX_SHADOWS).filter(|p| {
            rm & rmode::SHADOW != 0
                && mat
                    .shadow_above
                    .is_none_or(|margin| p.height + margin > m.origin[1])
        });
        let mirror = style.mirror.iter().filter(|_| mat.mirror.is_some());
        let mirrored = mirror.clone().next().and(mat.mirror).unwrap_or(0.0);
        let mut over = [0f32; 16 * (MAX_SHADOWS + 1)];
        let mut pictures = Vec::new();
        for (k, p) in mirror.chain(shadows).enumerate() {
            over[k * 16..k * 16 + 16].copy_from_slice(&p.matrix.to_cols_array());
            pictures.push(p.canvas.color);
        }
        for (i, t) in mat.textures.iter().enumerate().take(MAX_TEX) {
            mtx[i * 9..i * 9 + 9].copy_from_slice(&Mat3::IDENTITY.to_cols_array());
            let Some(t) = t else { continue };
            let Some(Some((gt, mips))) = self.textures.get(t.image) else {
                continue;
            };
            let coords = t.flags & tflag::COORD_MASK;
            if coords == tflag::COORD_TOON || t.flags & tflag::BUMP != 0 {
                continue;
            }
            let min = if *mips { t.min_filter } else { t.min_filter & 1 };
            let key = (t.wrap.map(|w| w.min(2)), t.linear, min);
            bound[i] = Some((*gt, self.samplers.get(&key).copied()));
            let (coord, m) = match coords {
                tflag::COORD_REFLECTION => (2, t.matrix()),
                tflag::COORD_HIGHLIGHT => {
                    let [[su, tu], [sv, tv]] = t.highlight();
                    let m = Mat3::from_cols_array(&[su, 0.0, 0.0, 0.0, sv, 0.0, tu, tv, 1.0]);
                    (3, m)
                }
                _ => (i32::from(t.src == 5), t.matrix()),
            };
            // (measured on the water's first texture: it shows one place of it all over. The
            // game changes the second texture's coordinates after its TEV was set up)
            let m = match mat.mirror {
                Some(_) => Mat3::from_cols(Vec3::ZERO, Vec3::ZERO, m.z_axis),
                None => m,
            };
            tex[i * 4..i * 4 + 4].copy_from_slice(&[
                1,
                coord,
                ((t.flags >> 4) & 0xf) as i32,
                (t.color_map() | (t.alpha_map() << 4)) as i32,
            ]);
            blend[i] = t.blending;
            mtx[i * 9..i * 9 + 9].copy_from_slice(&m.to_cols_array());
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
        let mut color = mat.diffuse;
        if let Some(s) = style.screen.filter(|_| mat.screen) {
            // the constant colour times the picture (a diffuse map, multiplied)
            const MODULATE: i32 = 4;
            bound[0] = Some((s.picture.texture, None));
            tex[..4].copy_from_slice(&[1, 0, 1, MODULATE]);
            mtx[..9].copy_from_slice(&s.map.to_cols_array());
            color[..3].copy_from_slice(&s.color);
        }
        let mut pe = mat.pe.unwrap_or_else(|| default_pe(rm));
        if matches!(style.flat, Flat::Shape(_)) {
            pe = default_pe(0);
            (pe.flags, pe.z_comp) = (PE_COLOR, 7);
        }
        let refs = if mat.pe.is_some() { mat.alpha_ref } else { [0.0; 2] };
        // (a colour animation's light over the colours leaves see-through meshes out)
        let shell = mat.layer != Layer::Body;
        let glow_rgba = if rm & rmode::XLU != 0 || shell {
            [0.0; 4]
        } else {
            glow_rgba
        };
        let tint = if style.tint[3] > 0.0 && !shell {
            style.tint
        } else {
            mat.tint
        };
        match mat.layer {
            Layer::Body => {}
            Layer::Outline => pe.flags &= !PE_ZUPDATE,
            Layer::OutlineDepth => {
                pe = default_pe(0);
                pe.flags = PE_ZTEST | PE_ZUPDATE;
            }
        }
        let (fog, fog_color) = match style.fog.filter(|_| !mat.no_fog) {
            Some(f) => ([f.kind as f32, f.start, f.end], f.color),
            None => ([0.0; 3], [0.0; 4]),
        };
        // SAFETY: as the function's contract says; the slices have the arrays' lengths.
        unsafe {
            gl.uniform_1_i32(u.u_raster.as_ref(), raster);
            gl.uniform_1_i32(u.u_vertex_color.as_ref(), flag(rm & rmode::VERTEX != 0));
            gl.uniform_1_i32(u.u_lit.as_ref(), flag(rm & rmode::DIFFUSE != 0));
            gl.uniform_1_i32(u.u_specular.as_ref(), flag(rm & rmode::SPECULAR != 0));
            gl.uniform_3_f32_slice(u.u_mat_ambient.as_ref(), &mat.ambient[..3]);
            let [r, g, b, _] = color;
            gl.uniform_4_f32(u.u_dif_color.as_ref(), r, g, b, mat.alpha.clamp(0.0, 1.0));
            gl.uniform_4_f32_slice(u.u_spec_color.as_ref(), &mat.specular);
            gl.uniform_1_f32(u.u_shininess.as_ref(), mat.shininess);
            gl.uniform_4_f32_slice(u.u_glow.as_ref(), &glow_rgba);
            let [r, g, b, a] = tint;
            gl.uniform_4_f32(u.u_tint.as_ref(), r, g, b, a.clamp(0.0, 1.0));
            gl.uniform_3_f32_slice(u.u_fog.as_ref(), &fog);
            gl.uniform_4_f32_slice(u.u_fog_color.as_ref(), &fog_color);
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
            gl.uniform_1_i32(u.u_projs.as_ref(), pictures.len() as i32);
            gl.uniform_1_f32(u.u_mirror.as_ref(), mirrored);
            gl.uniform_matrix_4_f32_slice(u.u_proj.as_ref(), false, &over);
            for (k, t) in pictures.into_iter().enumerate() {
                let unit = (MAX_TEX + k) as u32;
                gl.active_texture(glow::TEXTURE0 + unit);
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                gl.bind_sampler(unit, None);
            }
            gl.uniform_3_i32(
                u.u_alpha_test.as_ref(),
                i32::from(pe.alpha_op),
                i32::from(pe.alpha_comp0),
                i32::from(pe.alpha_comp1),
            );
            gl.uniform_2_f32(u.u_alpha_ref.as_ref(), refs[0], refs[1]);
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
            let color = pe.flags & PE_COLOR != 0 && style.flat != Flat::Depth;
            // (the game's picture has no alpha: it is never written, and reads as 1)
            gl.color_mask(color, color, color, false);
            if pe.flags & PE_ZTEST != 0 {
                gl.enable(glow::DEPTH_TEST);
            } else {
                gl.disable(glow::DEPTH_TEST);
            }
            gl.depth_func(glow::NEVER + u32::from(pe.z_comp.min(7)));
            let flat = matches!(style.flat, Flat::Color(_));
            gl.depth_mask(pe.flags & PE_ZUPDATE != 0 && !flat);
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
            for (t, _) in self.textures.drain(..).flatten() {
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

/// A GX minification filter as GL's.
fn gl_min(f: u8) -> u32 {
    match f {
        0 => glow::NEAREST,
        1 => glow::LINEAR,
        2 => glow::NEAREST_MIPMAP_NEAREST,
        3 => glow::LINEAR_MIPMAP_NEAREST,
        4 => glow::NEAREST_MIPMAP_LINEAR,
        _ => glow::LINEAR_MIPMAP_LINEAR,
    }
}

fn make_sampler(gl: &glow::Context, (wrap, linear, min): SamplerKey) -> Result<glow::Sampler, String> {
    // SAFETY: a fresh sampler on `gl`, set up with valid enums.
    unsafe {
        let s = gl.create_sampler()?;
        let mag = if linear { glow::LINEAR } else { glow::NEAREST };
        gl.sampler_parameter_i32(s, glow::TEXTURE_MAG_FILTER, mag as i32);
        gl.sampler_parameter_i32(s, glow::TEXTURE_MIN_FILTER, gl_min(min) as i32);
        gl.sampler_parameter_i32(s, glow::TEXTURE_WRAP_S, gl_wrap(wrap[0]));
        gl.sampler_parameter_i32(s, glow::TEXTURE_WRAP_T, gl_wrap(wrap[1]));
        Ok(s)
    }
}

/// Upload an image with its smaller levels, if it has any.
fn upload_texture(gl: &glow::Context, img: &Rgba) -> Result<glow::Texture, String> {
    let mut levels = Vec::new();
    for (k, pixels) in std::iter::once(&img.pixels).chain(&img.mips).enumerate() {
        let side = |v: u32| (v >> k.min(31)).max(1);
        let (w, h) = (side(img.width), side(img.height));
        if pixels.len() as u64 != u64::from(w) * u64::from(h) * 4 {
            return Err("texture data of the wrong size".into());
        }
        let int = |v: u32| i32::try_from(v).map_err(|_| "texture too large");
        levels.push((k as i32, int(w)?, int(h)?, pixels));
    }
    // SAFETY: a fresh texture on `gl`; each level's data is exactly w * h RGBA8 (checked above).
    unsafe {
        let tx = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tx));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        let last = levels.len() as i32 - 1;
        for (k, w, h, pixels) in levels {
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                k,
                glow::RGBA8 as i32,
                w,
                h,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(pixels)),
            );
        }
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, last);
        let min = if last > 0 {
            glow::LINEAR_MIPMAP_LINEAR
        } else {
            glow::LINEAR
        };
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, min as i32);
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
            origin: m.origin,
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
            origin: [0.0; 3],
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
