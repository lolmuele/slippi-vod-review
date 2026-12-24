//! Particle generators and particles, stepped one game frame at a time: a port of HSDLib's
//! viewer (`HSDRawViewer/Rendering/Renderers/ParticleGenerator.cs`, `Particle.cs`,
//! `ParticleSystem.cs`; MIT), corrected and completed from the game's own code as the Melee
//! decompilation has it (`generator.c`, `particle.c`; owner's decision of 2026-12-17): following
//! joints, the particles' own spaces ([`super::place`]), the order things run in on a frame, when
//! generators and particles end, evenly spread rings. Lighting is left out.
//!
//! Random numbers come from a seeded generator, so the same spawn always gives the same particles
//! (the view must show the same picture each time a frame is shown); they are not the game's.

use super::bank::{GeneratorDesc, ParticleBank};
use super::kind;
use super::place::{Put, Space, scale_of, turn_of};
use glam::{Mat3, Mat4, Vec3};
use std::cmp::Reverse;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Generator shapes (`HSDLib`'s `ParticleType`).
mod shape {
    pub const DISC: u16 = 0;
    pub const LINE: u16 = 1;
    pub const TORNADO: u16 = 2;
    pub const DISC_CT: u16 = 3;
    pub const DISC_CD: u16 = 4;
    pub const RECT: u16 = 5;
    pub const CONE: u16 = 6;
    pub const CYLINDER: u16 = 7;
    pub const SPHERE: u16 = 8;
}

/// A generator's flag: its particles end with it.
const ENDS_PARTICLES: u16 = 0x80;

/// The generator whose particles are drawn after the others (`efLib_CreateGenerator`: a list of
/// its own).
const DRAWN_LATE: u32 = 0x121;

/// Common generators whose particles each keep the space they were born in
/// (`efLib_Cb_PtclAppSRTHook`).
const KEEPS_BIRTH_SPACE: [u32; 4] = [0x96, 0x97, 0x98, 0x21B];

/// More particles than any effect makes; past it no more are made (a damaged file can't run away).
const MAX_PARTICLES: usize = 4096;
const MAX_GENERATORS: usize = 256;
/// Commands one particle may run in one frame without waiting (a list that loops without a wait
/// would otherwise never end).
const MAX_COMMANDS_PER_FRAME: usize = 512;
/// How deep particles may spawn particles that spawn particles in one frame.
const MAX_SPAWN_DEPTH: u32 = 8;

/// A small, fast, seeded random generator (SplitMix64).
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }
    /// A number in `0..1`.
    pub fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// An 8-bit RGBA colour.
pub type Rgba8 = [u8; 4];

/// One live generator.
#[derive(Clone, Debug)]
pub struct Generator {
    /// Index of its description in the bank.
    pub desc: u32,
    pub kind: u32,
    shape: u16,
    pub random: f32,
    to_spawn: f32,
    pub gen_life: i16,
    life: i16,
    tex_group: i16,
    /// Where it is (in its own space if it has one, else the world).
    pub position: Vec3,
    /// Turns its particles' positions and velocities (the effect's placement).
    pub orient: Mat3,
    velocity: Vec3,
    pub gravity: f32,
    friction: f32,
    size: f32,
    pub radius: f32,
    pub angle: f32,
    tornado: f32,
    disc: [f32; 2],
    line: Vec3,
    cone: Vec3,
    sphere1: Vec3,
    sphere2: [f32; 2],
    rect: [Vec3; 4],
    rect_flags: u8,
    /// Its particles end with it.
    ends_particles: bool,
    /// What it takes from the joint it is on, every frame.
    follow: Follow,
    /// The space its particles are in (an index into [`System::spaces`]).
    space: Option<usize>,
    /// The space is its own: it keeps it on the joint.
    owns_space: bool,
    pub dead: bool,
}

/// What a generator takes from the joint it is on (HSD's generator type bits 0x200 to 0x1000).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Follow {
    place: bool,
    turn: bool,
    space: bool,
    scale: bool,
}

impl Generator {
    fn new(d: &GeneratorDesc, index: u32, position: Vec3, orient: Mat3, rng: &mut Rng) -> Generator {
        let [p1, p2, p3] = d.params;
        let mut g = Generator {
            desc: index,
            kind: d.kind,
            shape: d.shape,
            random: d.random,
            to_spawn: 0.0,
            gen_life: d.gen_life,
            life: d.life,
            tex_group: d.tex_group,
            position,
            orient,
            velocity: d.velocity,
            gravity: d.gravity,
            friction: d.friction,
            size: d.size,
            radius: d.radius,
            angle: d.angle,
            tornado: 0.0,
            disc: [0.0; 2],
            line: Vec3::ZERO,
            cone: Vec3::ZERO,
            sphere1: Vec3::ZERO,
            sphere2: [0.0; 2],
            rect: [Vec3::ZERO; 4],
            rect_flags: 0,
            ends_particles: d.flags & ENDS_PARTICLES != 0,
            follow: Follow::default(),
            space: None,
            owns_space: false,
            dead: false,
        };
        // (`hsd_8039F05C`)
        g.to_spawn = if d.kind & kind::IMMRND != 0 {
            if d.random >= 0.0 {
                0.999_999_9
            } else if d.random + 1.0 > f32::EPSILON {
                1.0
            } else {
                0.0
            }
        } else if d.random >= 0.0 {
            rng.unit()
        } else {
            0.0
        };
        match d.shape {
            shape::DISC | shape::DISC_CT | shape::DISC_CD => {
                g.disc = if p1 == 0.0 && p2 == 0.0 {
                    [0.0, TAU]
                } else {
                    [p1, p2]
                };
            }
            shape::LINE => g.line = Vec3::new(p1, p2, p3),
            shape::RECT => {
                g.rect = [
                    Vec3::new(p1, p2, p3),
                    Vec3::new(p1, 0.0, 0.0),
                    Vec3::new(0.0, p2, 0.0),
                    Vec3::new(0.0, 0.0, p3),
                ];
                g.rect_flags = u8::from(p1 < 0.0) | u8::from(p2 < 0.0) << 1 | u8::from(p3 < 0.0) << 2;
            }
            shape::CONE | shape::CYLINDER => {
                let [a, b] = if p1 == 0.0 && p2 == 0.0 {
                    [0.0, TAU]
                } else {
                    [p1, p2]
                };
                g.cone = Vec3::new(a, b, p3);
            }
            shape::SPHERE => {
                let v = g.velocity;
                g.sphere1.x = v.length();
                let xz = (v.x * v.x + v.z * v.z).sqrt();
                g.sphere1.y = if xz >= f32::MIN_POSITIVE {
                    crate::trig::atan2(v.y, xz)
                } else if v.y < 0.0 {
                    -FRAC_PI_2
                } else {
                    FRAC_PI_2
                };
                g.sphere2[0] = if v.x.abs() >= f32::MIN_POSITIVE {
                    crate::trig::atan2(v.z, v.x)
                } else if v.z < 0.0 {
                    -FRAC_PI_2
                } else {
                    FRAC_PI_2
                };
                g.sphere1.z = p1;
                if g.sphere1.z < 0.0 {
                    g.sphere1.z = -g.sphere1.z;
                    g.sphere1.x = -g.sphere1.x;
                }
                g.sphere2[1] = p2;
            }
            _ => {}
        }
        g
    }

    /// The rotation that turns the shape's +z towards the velocity (HSDLib: "velocity rotation
    /// matrix").
    fn velocity_matrix(&self) -> Mat3 {
        let vel_mag = self.velocity.length();
        if self.shape == shape::LINE || vel_mag <= 0.0 {
            return Mat3::IDENTITY;
        }
        let vn = self.velocity / vel_mag;
        let a = crate::trig::atan2(vn.y, vn.z);
        let (s1, c1) = a.sin_cos();
        let f = vn.y * s1 + vn.z * c1;
        let b = crate::trig::atan2(vn.x, f);
        let (s2, c2) = b.sin_cos();
        // HSDLib's rows (it multiplies row vectors) are our columns
        Mat3::from_cols(
            Vec3::new(c2, -s1 * s2, -c1 * s2),
            Vec3::new(0.0, c1, -s1),
            Vec3::new(s2, s1 * c2, c1 * c2),
        )
    }
}

/// One live particle.
#[derive(Clone, Debug)]
pub struct Particle {
    pub kind: u32,
    /// Its generator (an index into [`System::generators`]).
    pub generator: usize,
    pub tex_group: i16,
    pub pose: u8,
    pub life: i16,
    pub position: Vec3,
    pub velocity: Vec3,
    pub gravity: f32,
    pub friction: f32,
    pub size: f32,
    pub rotate: f32,
    pub trail_alpha: f32,
    prim: Rgba8,
    env: Rgba8,
    prim_target: Rgba8,
    env_target: Rgba8,
    prim_count: i16,
    prim_remain: i16,
    env_count: i16,
    env_remain: i16,
    size_count: i16,
    size_target: f32,
    rotate_count: u16,
    rotate_target: f32,
    pub alpha_mode: u8,
    acmp: [u8; 2],
    acmp_target: [u8; 2],
    acmp_count: i16,
    acmp_remain: i16,
    commands: std::sync::Arc<[u8]>,
    ptr: usize,
    wait: i16,
    mark: usize,
    loop_ptr: usize,
    loop_count: u8,
    /// The space it is in (an index into [`System::spaces`]).
    space: Option<usize>,
    /// Frames since it was made (one made by another particle: since that one was). The game
    /// draws newer particles first.
    pub age: u32,
    /// Drawn after the others (the game's third particle list).
    pub late: bool,
    /// Where it comes in the game's list among those of its age: the number of the particle
    /// that made it (its own if a generator did), then its own.
    serial: [u32; 2],
    /// Its place and velocity are along the camera's axes from this point of the world
    /// (particles from [`System::shown`]).
    pub camera_at: Option<Vec3>,
}

/// A colour channel between its value and its target: HSDLib's `BlendByte`.
fn blend(value: u8, target: u8, remain: i16, count: i16) -> u8 {
    if count <= 0 {
        return value;
    }
    let (v, t) = (i32::from(value), i32::from(target));
    let r = (t * 0x10000 + ((i32::from(remain) << 16) / i32::from(count)) * (v - t)) >> 16;
    r.clamp(0, 255) as u8
}

fn blend4(value: Rgba8, target: Rgba8, remain: i16, count: i16) -> Rgba8 {
    std::array::from_fn(|i| blend(value[i], target[i], remain, count))
}

fn clamp_add(v: u8, amt: f32) -> u8 {
    ((f32::from(v) + amt) as i32).clamp(0, 255) as u8
}

impl Particle {
    /// The colour drawn now: the prim colour on its way to its target.
    pub fn prim(&self) -> Rgba8 {
        blend4(self.prim, self.prim_target, self.prim_remain, self.prim_count)
    }
    pub fn env(&self) -> Rgba8 {
        blend4(self.env, self.env_target, self.env_remain, self.env_count)
    }
    /// The alpha compare: mode (HSDLib's `aCmpMode`), and its two reference values.
    pub fn alpha_compare(&self) -> (u8, [u8; 2]) {
        if self.acmp_count == 0 {
            return (self.alpha_mode, self.acmp);
        }
        let r = |i: usize| {
            blend(
                self.acmp[i],
                self.acmp_target[i],
                self.acmp_remain,
                self.acmp_count,
            )
        };
        (self.alpha_mode, [r(0), r(1)])
    }
    pub fn has(&self, bits: u32) -> bool {
        self.kind & bits != 0
    }
}

/// What spawns particles from a particle's commands asks the system to do.
enum Spawn {
    /// A particle from a description of the same bank, at this particle's place; `vel_from_gen`:
    /// with the generator's velocity (`0xB9`) instead of the description's.
    Particle { id: u32, vel_from_gen: bool },
    /// A generator at this particle's place (`0xA5`, `0xEF` with its kind bits).
    Generator { id: u32, group_bits: Option<u32> },
}

/// Particles and the generators that make them, for one bank.
#[derive(Clone, Debug)]
pub struct System<'a> {
    bank: &'a ParticleBank,
    pub generators: Vec<Generator>,
    /// The particles, each in its own space ([`System::shown`] gives them in the world).
    pub particles: Vec<Particle>,
    spaces: Vec<Space>,
    rng: Rng,
    /// How deep particles spawning particles has gone this frame.
    depth: u32,
    late: bool,
    /// Particles made so far.
    made: u32,
    /// The generators in the order they run (indices into [`System::generators`]): the game puts
    /// a new one right after the one running, so what one particle starts runs last to first.
    run: Vec<usize>,
    /// The place in `run` of the one running.
    running: Option<usize>,
}

impl<'a> System<'a> {
    pub fn new(bank: &'a ParticleBank, seed: u64) -> System<'a> {
        System {
            bank,
            generators: Vec::new(),
            particles: Vec::new(),
            spaces: Vec::new(),
            rng: Rng::new(seed),
            depth: 0,
            late: false,
            made: 0,
            run: Vec::new(),
            running: None,
        }
    }

    pub fn bank(&self) -> &'a ParticleBank {
        self.bank
    }

    /// Start generator `id` (a particle id of this bank), put in the world as `put`. Returns its
    /// index, or `None` when the bank has no such generator.
    pub fn spawn(&mut self, id: u32, put: Put) -> Option<usize> {
        let camera = self.bank.generator(id)?.kind & kind::BILLBOARD_A != 0;
        self.late = id == DRAWN_LATE;
        let point = |m: Mat4| m.w_axis.truncate();
        let mut follow = Follow::default();
        let mut space = None;
        let mut at = Vec3::ZERO;
        let mut orient = Mat3::IDENTITY;
        let mut own = |s: Space| {
            space = Some(Space {
                camera: s.camera || camera,
                ..s
            })
        };
        match put {
            Put::At(p) => {
                at = p;
                if camera {
                    own(Space::at(Vec3::ZERO));
                }
            }
            Put::Joint(m) | Put::Once(m) if camera => {
                own(Space::at(point(m)));
                follow.space = matches!(put, Put::Joint(_));
            }
            Put::Joint(m) => {
                at = point(m);
                orient = turn_of(m);
                follow.place = true;
                follow.turn = true;
            }
            Put::Once(m) => at = point(m),
            Put::Space(s) => own(s),
            Put::JointSpace {
                joint,
                space: s,
                scale,
            } => {
                own(Space {
                    translate: point(joint),
                    ..s
                });
                follow.space = true;
                follow.scale = scale;
            }
        }
        let gi = self.start(id, at, orient)?;
        if let Some(s) = space {
            self.spaces.push(s);
        }
        let g = &mut self.generators[gi];
        g.follow = follow;
        if space.is_some() {
            g.space = Some(self.spaces.len() - 1);
            g.owns_space = true;
        }
        if let Put::Once(m) = put {
            // turned once, its line sized too (`hsd_8039D71C`)
            g.velocity = turn_of(m) * g.velocity;
            g.line = Mat3::from_mat4(m) * g.line;
        }
        Some(gi)
    }

    fn start(&mut self, id: u32, position: Vec3, orient: Mat3) -> Option<usize> {
        if self.generators.len() >= MAX_GENERATORS {
            return None;
        }
        let index = id.checked_sub(self.bank.id_start)?;
        let d = self.bank.generator(id)?;
        let g = Generator::new(d, index, position, orient, &mut self.rng);
        self.generators.push(g);
        let gi = self.generators.len() - 1;
        // (after the first one when none is running: `hsd_8039D9C8`)
        let after = self.running.unwrap_or(0) + 1;
        self.run.insert(after.min(self.run.len()), gi);
        Some(gi)
    }

    /// Whether nothing is left alive.
    pub fn is_empty(&self) -> bool {
        self.particles.is_empty() && self.generators.iter().all(|g| g.dead)
    }

    /// Stop every generator, as the game does when the effect they belong to is ended
    /// (`hsd_8039D688`): particles in a space of their own end too, others live on.
    pub fn stop(&mut self) {
        for g in &mut self.generators {
            g.dead = true;
        }
        self.particles.retain(|p| p.space.is_none());
    }

    /// Advance one frame; `joint` is where the joint the generators were put on is now. First
    /// the particles there are, then the generators, whose new particles run once at birth
    /// (`efLib_particles_proc_main`).
    pub fn step(&mut self, joint: Option<Mat4>) {
        for i in (0..self.particles.len()).rev() {
            self.particles[i].age += 1;
            self.process(i);
        }
        // (those started by a new particle run this frame too: the game's list has them next)
        let mut at = 0;
        while let Some(&gi) = self.run.get(at) {
            self.running = Some(at);
            if let Some(m) = joint.filter(|m| m.is_finite()) {
                self.follow_joint(gi, m);
            }
            self.update_generator(gi);
            at += 1;
        }
        self.running = None;
        self.particles.retain(|p| p.life > 0);
    }

    /// Put generator `gi` where joint `m` is (`hsd_8039D214`); its space also after it ended,
    /// for its particles.
    fn follow_joint(&mut self, gi: usize, m: Mat4) {
        let g = &mut self.generators[gi];
        let place = m.w_axis.truncate();
        if g.follow.place {
            g.position = place;
        }
        if g.follow.turn {
            g.orient = turn_of(m);
        }
        if g.owns_space
            && let Some(s) = g.space.and_then(|s| self.spaces.get_mut(s))
        {
            if g.follow.space {
                s.translate = place;
            }
            if g.follow.scale {
                s.scale = scale_of(m);
            }
        }
    }

    fn update_generator(&mut self, gi: usize) {
        let g = &mut self.generators[gi];
        if g.dead || g.kind & kind::EXEC_PAUSE != 0 {
            return;
        }
        if g.random >= 0.0 {
            g.to_spawn += g.random * self.rng.unit();
        } else {
            g.to_spawn -= g.random;
        }
        if g.to_spawn >= 1.0 {
            self.generate(gi);
        }
        let g = &mut self.generators[gi];
        if g.gen_life != 0 {
            g.gen_life -= 1;
            if g.gen_life == 0 {
                g.dead = true;
                if g.ends_particles {
                    self.particles.retain(|p| p.generator != gi);
                }
            }
        }
    }

    /// The live particles in the world: those in a space of their own placed, turned and sized
    /// by it (those facing the camera only know their point: see [`Particle::camera_at`]). In the
    /// order of the game's list: the newest first, each followed by those it made.
    pub fn shown(&self) -> Vec<Particle> {
        let mut list: Vec<&Particle> = self.particles.iter().collect();
        list.sort_by_key(|p| {
            let [maker, own] = p.serial;
            (p.age, Reverse(maker), maker != own, Reverse(own))
        });
        list.into_iter()
            .map(|p| {
                let mut p = p.clone();
                if let Some(s) = p.space.take().and_then(|s| self.spaces.get(s)) {
                    p.size *= s.scale.x;
                    if s.camera {
                        p.camera_at = Some(s.translate);
                    } else {
                        let m = s.matrix();
                        p.position = m.transform_point3(p.position);
                        p.velocity = m.transform_vector3(p.velocity);
                    }
                }
                p
            })
            .collect()
    }

    /// HSDLib's `generateParticle`: spawn whole particles while there are any to spawn.
    fn generate(&mut self, gi: usize) {
        let g = self.generators[gi].clone();
        let bank: &'a ParticleBank = self.bank;
        let Some(desc) = bank.generators.get(g.desc as usize).and_then(Option::as_ref) else {
            return;
        };
        let vel_mag = g.velocity.length();
        let matrix = g.orient * g.velocity_matrix();
        // No more than there can be: a huge number in a damaged file would never count down to 0.
        let mut to_spawn = g.to_spawn.min(MAX_PARTICLES as f32);
        let mut tornado = g.tornado;
        // the space its particles are in: some keep the one they were born in
        let keeps = self.bank.bank == 0 && KEEPS_BIRTH_SPACE.contains(&g.desc);
        // rings with a negative angle spread their particles evenly from a random start
        let [from, to] = match g.shape {
            shape::DISC | shape::DISC_CT | shape::DISC_CD => g.disc,
            shape::CONE | shape::CYLINDER => [g.cone.x, g.cone.y],
            _ => [0.0, TAU],
        };
        let (mut ring, mut ring_step) = (0.0, 0.0);
        if g.angle < 0.0 {
            ring_step = (to - from) / to_spawn.trunc().max(1.0);
            ring = ring_step * self.rng.unit() + from;
        }
        while to_spawn >= 1.0 {
            let r = &mut self.rng;
            if g.angle < 0.0 {
                ring += ring_step;
            }
            let (mut gravity, mut friction) = (g.gravity, g.friction);
            let spawned: Option<(Vec3, Vec3, u32)> = match g.shape {
                shape::DISC | shape::DISC_CT | shape::DISC_CD | shape::CONE | shape::CYLINDER => {
                    let k = g.shape;
                    let (radius, range) = if g.radius >= 0.0 {
                        let mut range = r.unit();
                        if (k == shape::DISC_CT || k == shape::DISC_CD) && range > 0.0 {
                            range = range.sqrt();
                        }
                        (range * g.radius, range)
                    } else {
                        (-g.radius, 1.0)
                    };
                    let (ax, ay) = match k {
                        shape::CYLINDER => {
                            if g.angle >= 0.0 {
                                ((FRAC_PI_2 + g.angle), (g.cone.y - g.cone.x) * r.unit() + g.cone.x)
                            } else {
                                (FRAC_PI_2 - g.angle, ring)
                            }
                        }
                        shape::CONE => {
                            let tilt = if radius.abs() > 0.0 {
                                FRAC_PI_2 - crate::trig::atan2(g.cone.z, radius)
                            } else if g.cone.z < 0.0 {
                                PI
                            } else {
                                0.0
                            };
                            if g.angle >= 0.0 {
                                (tilt + g.angle, (g.cone.y - g.cone.x) * r.unit() + g.cone.x)
                            } else {
                                (tilt - g.angle, ring)
                            }
                        }
                        _ => {
                            if g.angle >= 0.0 {
                                (range * g.angle, (g.disc[1] - g.disc[0]) * r.unit() + g.disc[0])
                            } else {
                                (range * -g.angle, ring)
                            }
                        }
                    };
                    let mut pos = Vec3::new(radius * ay.cos(), radius * ay.sin(), 0.0);
                    if k == shape::CONE || k == shape::CYLINDER {
                        let t = r.unit();
                        if k == shape::CONE {
                            pos.x *= 1.0 - t;
                            pos.y *= 1.0 - t;
                        }
                        pos.z = t * g.cone.z;
                    }
                    let side = vel_mag * ax.sin();
                    let mut vel = Vec3::new(side * ay.cos(), side * ay.sin(), vel_mag * ax.cos());
                    if k == shape::DISC_CT {
                        vel *= range;
                    }
                    Some((matrix * pos + g.position, matrix * vel, g.kind))
                }
                shape::LINE => {
                    let pos = g.line * r.unit();
                    Some((matrix * pos + g.position, matrix * g.velocity, g.kind))
                }
                shape::TORNADO => {
                    let y = if g.radius >= 0.0 { r.unit() } else { 1.0 };
                    let a = if g.angle >= 0.0 { TAU * r.unit() } else { ring };
                    tornado = vel_mag;
                    // its particles' gravity and friction hold the funnel's two tilts
                    let z = matrix.z_axis;
                    gravity = crate::trig::atan2(z.y, z.z);
                    friction = crate::trig::atan2(z.x, z.z * gravity.cos() + z.y * gravity.sin());
                    Some((Vec3::ZERO, Vec3::new(a, y, 0.0), g.kind | kind::TORNADO))
                }
                shape::RECT => {
                    let mut s = Vec3::new(r.unit(), r.unit(), r.unit());
                    let snap = |v: f32| if v > 0.5 { 1.0 } else { 0.0 };
                    let p = g.rect[0];
                    match g.rect_flags {
                        1 => s.x = snap(s.x),
                        2 => s.y = snap(s.y),
                        3 => {
                            if r.unit() <= p.x / (p.x + p.y) {
                                s.x = snap(s.x);
                            } else {
                                s.y = snap(s.y);
                            }
                        }
                        4 => s.z = snap(s.z),
                        5 => {
                            if r.unit() <= p.x / (p.x + p.z) {
                                s.x = snap(s.x);
                            } else {
                                s.z = snap(s.z);
                            }
                        }
                        6 => {
                            if r.unit() <= p.y / (p.y + p.z) {
                                s.y = snap(s.y);
                            } else {
                                s.z = snap(s.z);
                            }
                        }
                        7 => {
                            let u = r.unit();
                            let inv = 1.0 / (p.x * (p.y + p.z) + p.y * p.z);
                            if inv * (p.x * p.y) <= u {
                                if u <= -(inv * (p.x * p.z) - 1.0) {
                                    s.x = snap(s.x);
                                } else {
                                    s.y = snap(s.y);
                                }
                            } else {
                                s.z = snap(s.z);
                            }
                        }
                        _ => {}
                    }
                    s -= Vec3::splat(0.5);
                    let [_, ex, ey, ez] = g.rect;
                    let base = ex * s.x + ey * s.y + ez * s.z;
                    let len = ez.length();
                    let vel = if len > 0.0 {
                        ez * (vel_mag / len)
                    } else {
                        Vec3::ZERO
                    };
                    Some((matrix * base + g.position, matrix * vel, g.kind))
                }
                shape::SPHERE => {
                    let s1 = g.sphere1;
                    let mut radius = if s1.z == 0.0 || (s1.z - PI).abs() < 0.001 {
                        let a = FRAC_PI_2 * r.unit().sqrt();
                        if r.unit() < 0.5 { PI - a } else { a }
                    } else {
                        s1.z * r.unit().sqrt()
                    };
                    if !radius.is_finite() {
                        radius = 0.0;
                    }
                    let dist = if g.radius >= 0.0 {
                        g.radius * r.unit().sqrt()
                    } else {
                        -g.radius
                    };
                    let a = TAU * r.unit();
                    let dir = Vec3::new(radius.sin() * a.cos(), radius.sin() * a.sin(), radius.cos());
                    let dir = matrix * dir;
                    let mut vel = dir * s1.x;
                    if s1.x < 0.0 && g.radius > 0.0 {
                        vel *= dist / g.radius;
                    }
                    Some((dist * dir + g.position, vel, g.kind))
                }
                _ => None,
            };
            if let Some((pos, vel, k)) = spawned
                && let Some(i) = self.add_particle(
                    gi,
                    desc,
                    pos,
                    vel,
                    k,
                    g.tex_group,
                    g.life,
                    g.size,
                    gravity,
                    friction,
                )
            {
                if keeps
                    && self.spaces.len() < MAX_PARTICLES
                    && let Some(s) = g.space.and_then(|s| self.spaces.get(s)).copied()
                {
                    self.spaces.push(s);
                    self.particles[i].space = Some(self.spaces.len() - 1);
                }
                self.process(i);
            }
            to_spawn -= 1.0;
        }
        let gm = &mut self.generators[gi];
        gm.to_spawn = to_spawn;
        gm.tornado = tornado;
    }

    #[allow(clippy::too_many_arguments)]
    fn add_particle(
        &mut self,
        gi: usize,
        desc: &GeneratorDesc,
        position: Vec3,
        velocity: Vec3,
        kind: u32,
        tex_group: i16,
        life: i16,
        size: f32,
        gravity: f32,
        friction: f32,
    ) -> Option<usize> {
        if self.particles.len() >= MAX_PARTICLES {
            return None;
        }
        let space = self.generators.get(gi).and_then(|g| g.space);
        self.made += 1;
        self.particles.push(Particle {
            space,
            age: 0,
            late: self.late,
            serial: [self.made; 2],
            camera_at: None,
            kind,
            generator: gi,
            tex_group,
            pose: 0,
            life: life.saturating_add(1),
            position,
            velocity,
            gravity,
            friction,
            size,
            rotate: 0.0,
            trail_alpha: 1.0,
            prim: [255; 4],
            env: [0; 4],
            prim_target: [0; 4],
            env_target: [0; 4],
            prim_count: 0,
            prim_remain: 0,
            env_count: 0,
            env_remain: 0,
            size_count: 0,
            size_target: 0.0,
            rotate_count: 0,
            rotate_target: 0.0,
            alpha_mode: 0x33,
            acmp: [1, 255],
            acmp_target: [0; 2],
            acmp_count: 0,
            acmp_remain: 0,
            commands: desc.commands.clone().into(),
            ptr: 0,
            wait: 1,
            mark: 0,
            loop_ptr: 0,
            loop_count: 0,
        });
        Some(self.particles.len() - 1)
    }

    /// A particle spawned by another's commands, at its place, processed once.
    fn spawn_from(&mut self, parent: usize, what: Spawn) {
        let Some(p) = self.particles.get(parent) else {
            return;
        };
        let (gi, pos, space) = (p.generator, p.position, p.space);
        let (age, maker) = (p.age, p.serial[0]);
        match what {
            Spawn::Particle { id, vel_from_gen } => {
                // ids within the bank (the game's `id % 1000`)
                let bank: &'a ParticleBank = self.bank;
                let Some(desc) = bank.generators.get((id % 1000) as usize).and_then(Option::as_ref) else {
                    return;
                };
                let vel = if vel_from_gen {
                    self.generators
                        .get(gi)
                        .and_then(|g| self.bank.generators.get(g.desc as usize))
                        .and_then(Option::as_ref)
                        .map_or(desc.velocity, |d| d.velocity)
                } else {
                    desc.velocity
                };
                let k = desc.kind;
                if let Some(i) = self.add_particle(
                    gi,
                    desc,
                    pos,
                    vel,
                    k,
                    desc.tex_group,
                    desc.life,
                    desc.size,
                    desc.gravity,
                    desc.friction,
                ) {
                    let new = &mut self.particles[i];
                    new.space = space;
                    new.age = age;
                    new.serial[0] = maker;
                    self.process(i);
                }
            }
            Spawn::Generator { id, group_bits } => {
                let (orient, follow) = self
                    .generators
                    .get(gi)
                    .map_or((Mat3::IDENTITY, Follow::default()), |g| (g.orient, g.follow));
                let id = self.bank.id_start + id % 1000;
                let Some(n) = self.start(id, pos, orient) else {
                    return;
                };
                let g = &mut self.generators[n];
                g.follow = follow;
                if g.kind & kind::BILLBOARD_A != 0 {
                    // a space of its own, where this one is (or where the particle is)
                    let at = space.and_then(|s| self.spaces.get(s)).map(|s| s.translate);
                    self.spaces.push(Space {
                        camera: true,
                        ..Space::at(at.unwrap_or(pos))
                    });
                    g.space = Some(self.spaces.len() - 1);
                    g.owns_space = true;
                    g.position = Vec3::ZERO;
                    g.follow.place = false;
                } else {
                    g.space = space;
                }
                if let Some(bits) = group_bits {
                    g.kind = (g.kind & !kind::BIT_GROUP) | bits;
                }
            }
        }
    }

    /// HSDLib's `Particle.Process`: counters, commands, life, movement.
    fn process(&mut self, i: usize) {
        if self
            .particles
            .get(i)
            .is_none_or(|p| p.life <= 0 || p.has(kind::EXEC_PAUSE))
        {
            return;
        }
        remains(&mut self.particles[i]);
        let spawns = self.run_commands(i);
        if self.depth < MAX_SPAWN_DEPTH {
            self.depth += 1;
            for s in spawns {
                self.spawn_from(i, s);
            }
            self.depth -= 1;
        }
        let Some(p) = self.particles.get_mut(i) else {
            return;
        };
        p.life -= 1;
        if p.life == 0 {
            return;
        }
        if p.has(kind::TORNADO) {
            let Some(g) = self.generators.get(p.generator) else {
                return;
            };
            let (s_g, c_g) = p.gravity.sin_cos();
            let (s_f, c_f) = p.friction.sin_cos();
            p.velocity.z += g.tornado;
            p.velocity.x += g.gravity;
            let r = (p.velocity.z * g.angle.abs().tan() + g.radius.abs()) * p.velocity.y;
            let rc = r * p.velocity.x.cos();
            let rs = r * p.velocity.x.sin();
            let z = p.velocity.z;
            p.position = g.position
                + Vec3::new(
                    rc * c_f + z * s_f,
                    c_f * (z * s_g) + (s_f * (-rc * s_g) + rs * c_g),
                    c_f * (z * c_g) + (s_f * (-rc * c_g) - rs * s_g),
                );
        } else {
            if p.has(kind::GRAVITY) {
                p.velocity.y -= p.gravity;
            }
            if p.has(kind::FRICTION) {
                p.velocity *= p.friction;
            }
            p.position += p.velocity;
        }
    }

    /// Run particle `i`'s commands up to its next wait; returns what they spawn.
    fn run_commands(&mut self, i: usize) -> Vec<Spawn> {
        let mut spawns = Vec::new();
        let rng = &mut self.rng;
        let spaces = &self.spaces;
        let p = &mut self.particles[i];
        if p.wait == 0 {
            return spawns;
        }
        p.wait -= 1;
        if p.wait != 0 {
            return spawns;
        }
        let cmds = p.commands.clone();
        let mut c = Cursor { b: &cmds, at: p.ptr };
        let mut ran = 0;
        let mut ended = false;
        let ok = loop {
            ran += 1;
            if ran > MAX_COMMANDS_PER_FRAME {
                break false;
            }
            let Some(cmd) = c.u8() else { break false };
            if cmd < 0x80 {
                let mut wait = i16::from(cmd & 0x1f);
                if cmd & 0x20 != 0 {
                    let Some(lo) = c.u8() else { break false };
                    wait = wait * 0x100 + i16::from(lo);
                }
                if cmd & 0xc0 == 0x40 {
                    let Some(pose) = c.u8() else { break false };
                    p.pose = pose;
                    p.kind |= kind::HAS_TEXTURE;
                }
                p.wait = wait;
                if wait != 0 {
                    break true;
                }
                continue;
            }
            let mut op = cmd & 0xf8;
            if op > 0x98 {
                op = cmd & 0xf0;
                if op != 0xc0 && op != 0xd0 {
                    op = cmd;
                }
            }
            let r = match op {
                0x80 | 0x88 | 0x90 | 0x98 => (|| {
                    let mut v = [None; 3];
                    for (k, slot) in v.iter_mut().enumerate() {
                        if cmd & (1 << k) != 0 {
                            *slot = Some(c.f32()?);
                        }
                    }
                    let target = if op < 0x90 {
                        &mut p.position
                    } else {
                        &mut p.velocity
                    };
                    for (k, val) in v.into_iter().enumerate() {
                        if let Some(val) = val {
                            if op == 0x80 || op == 0x90 {
                                target[k] = val;
                            } else {
                                target[k] += val;
                            }
                        }
                    }
                    Some(())
                })(),
                0xa0 => (|| {
                    p.size_count = c.ext()?;
                    p.size_target = c.f32()?;
                    if p.size_count == 0 {
                        p.size = p.size_target;
                    }
                    Some(())
                })(),
                0xa1 => {
                    p.kind &= !kind::HAS_TEXTURE;
                    Some(())
                }
                0xa2 => c.f32().map(|g| {
                    p.gravity = g;
                    set_bit(&mut p.kind, kind::GRAVITY, g != 0.0);
                }),
                0xa3 => c.f32().map(|f| {
                    p.friction = f;
                    set_bit(&mut p.kind, kind::FRICTION, f != 0.0);
                }),
                0xa4 => c.u16().map(|id| {
                    spawns.push(Spawn::Particle {
                        id: u32::from(id),
                        vel_from_gen: false,
                    })
                }),
                0xa5 => c.u16().map(|id| {
                    spawns.push(Spawn::Generator {
                        id: u32::from(id),
                        group_bits: None,
                    })
                }),
                0xa6 => (|| {
                    let base = c.i16()?;
                    let range = c.i16()?;
                    p.life = base.saturating_add((rng.unit() * f32::from(range)) as i16);
                    Some(())
                })(),
                0xa7 => match c.u8() {
                    Some(chance) => {
                        if f32::from(chance) >= 100.0 * rng.unit() {
                            p.life = 1;
                            p.wait = 0;
                            ended = true;
                        }
                        Some(())
                    }
                    None => None,
                },
                0xa8 => (|| {
                    for k in 0..3 {
                        let v = c.f32()?;
                        p.position[k] += 2.0 * v * rng.unit() - v;
                    }
                    Some(())
                })(),
                0xa9 => c.f32().map(|a| rotate_velocity(p, a, rng)),
                0xaa => (|| {
                    let base = c.i16()?;
                    let range = c.i16()?;
                    let id = i32::from(base) + (rng.unit() * f32::from(range)) as i32;
                    spawns.push(Spawn::Particle {
                        id: id.max(0) as u32,
                        vel_from_gen: false,
                    });
                    Some(())
                })(),
                0xab => c.f32().map(|f| p.velocity *= f),
                0xac => (|| {
                    p.size_count = c.ext()?;
                    p.size_target = c.f32()?;
                    p.size_target += c.f32()? * rng.unit();
                    if p.size_count == 0 {
                        p.size = p.size_target;
                    }
                    Some(())
                })(),
                0xad => {
                    p.kind |= kind::PRIM_ENV;
                    Some(())
                }
                0xae => {
                    p.kind &= !(kind::MIRROR_S | kind::MIRROR_T);
                    Some(())
                }
                0xaf => {
                    p.kind = (p.kind & !kind::MIRROR_T) | kind::MIRROR_S;
                    Some(())
                }
                0xb0 => {
                    p.kind = (p.kind & !kind::MIRROR_S) | kind::MIRROR_T;
                    Some(())
                }
                0xb1 => {
                    p.kind |= kind::MIRROR_S | kind::MIRROR_T;
                    Some(())
                }
                // out of its space into the world, where it is
                0xb2 => {
                    if let Some(s) = p.space.and_then(|s| spaces.get(s)).filter(|s| !s.camera) {
                        p.position = s.matrix().transform_point3(p.position);
                        p.space = None;
                    }
                    Some(())
                }
                0xb3 => (|| {
                    if p.acmp_count != 0 {
                        for k in 0..2 {
                            p.acmp[k] = blend(p.acmp[k], p.acmp_target[k], p.acmp_remain, p.acmp_count);
                        }
                    }
                    p.acmp_count = c.ext()?;
                    p.alpha_mode = c.u8()?;
                    p.acmp_target = [c.u8()?, c.u8()?];
                    if p.acmp_count == 0 {
                        p.acmp = p.acmp_target;
                        p.acmp_remain = 0;
                    } else {
                        p.acmp_remain = p.acmp_count;
                    }
                    Some(())
                })(),
                0xb4 => {
                    p.kind |= kind::NEAREST_TEX;
                    Some(())
                }
                0xb5 => {
                    p.kind &= !kind::NEAREST_TEX;
                    Some(())
                }
                0xb6 => (|| {
                    p.rotate_count = c.ext()? as u16;
                    p.rotate_target += c.f32()?;
                    if p.rotate_count == 0 {
                        p.rotate = p.rotate_target;
                    }
                    Some(())
                })(),
                // move towards a joint: no joints here (HSDLib uses the origin; so do we)
                0xb7 => {
                    let to = -p.position;
                    let l = to.length();
                    if l > 0.0 {
                        p.velocity = to * (p.velocity.length() / l);
                    }
                    Some(())
                }
                0xb8 => (|| {
                    c.u8()?;
                    c.f32()?;
                    c.f32()?;
                    Some(())
                })(),
                0xb9 => c.u16().map(|id| {
                    spawns.push(Spawn::Particle {
                        id: u32::from(id),
                        vel_from_gen: true,
                    })
                }),
                0xba | 0xbb => (|| {
                    let prim = op == 0xba;
                    let (val, tgt, rem, cnt) = if prim {
                        (&mut p.prim, &mut p.prim_target, &mut p.prim_remain, p.prim_count)
                    } else {
                        (&mut p.env, &mut p.env_target, &mut p.env_remain, p.env_count)
                    };
                    if cnt != 0 {
                        *val = blend4(*val, *tgt, *rem, cnt);
                    }
                    for t in tgt.iter_mut() {
                        let add = (f32::from(c.u8()?) * rng.unit()) as i32;
                        *t = (i32::from(*t) + add).clamp(0, 255) as u8;
                    }
                    // (HSDLib tests the prim count for both)
                    if p.prim_count == 0 {
                        *val = *tgt;
                        *rem = 0;
                    } else {
                        *rem = cnt;
                    }
                    Some(())
                })(),
                0xbc => (|| {
                    let base = c.u8()?;
                    let range = c.u8()?;
                    p.pose = (f32::from(base) + f32::from(range) * rng.unit()) as u8;
                    p.kind |= kind::HAS_TEXTURE;
                    Some(())
                })(),
                0xbd => (|| {
                    let base = c.f32()?;
                    let range = c.f32()?;
                    let t = rng.unit();
                    let m = p.velocity.length();
                    if m > 1.0e-10 {
                        p.velocity *= (range * t + base) / m;
                    }
                    Some(())
                })(),
                0xbe => (|| {
                    for k in 0..3 {
                        p.velocity[k] *= c.f32()?;
                    }
                    Some(())
                })(),
                0xbf => c
                    .u8()
                    .map(|j| p.kind |= kind::PNT_JOBJ | ((u32::from(j) * 0x1000) & 0x7000)),
                0xc0 | 0xd0 => (|| {
                    let prim = op == 0xc0;
                    let (val, tgt, rem, cnt) = if prim {
                        (
                            &mut p.prim,
                            &mut p.prim_target,
                            &mut p.prim_remain,
                            &mut p.prim_count,
                        )
                    } else {
                        (&mut p.env, &mut p.env_target, &mut p.env_remain, &mut p.env_count)
                    };
                    if *cnt != 0 {
                        *val = blend4(*val, *tgt, *rem, *cnt);
                    }
                    *cnt = c.ext()?;
                    for (k, t) in tgt.iter_mut().enumerate() {
                        if cmd & (1 << k) != 0 {
                            *t = c.u8()?;
                        }
                    }
                    if *cnt == 0 {
                        *val = *tgt;
                        *rem = 0;
                    } else {
                        *rem = *cnt;
                    }
                    Some(())
                })(),
                0xe0 => (|| {
                    if p.prim_count != 0 {
                        p.prim = blend4(p.prim, p.prim_target, p.prim_remain, p.prim_count);
                    }
                    if p.env_count != 0 {
                        p.env = blend4(p.env, p.env_target, p.env_remain, p.env_count);
                    }
                    for k in 0..4 {
                        let amt = (f32::from(c.u8()?) * rng.unit()) as u8;
                        p.prim_target[k] = clamp_add(p.prim_target[k], f32::from(amt));
                        p.env_target[k] = clamp_add(p.env_target[k], f32::from(amt));
                    }
                    finish_colors(p);
                    Some(())
                })(),
                0xe1 => c.u8().map(|_| ()),
                0xe2 => {
                    p.kind |= kind::TEX_EDGE;
                    Some(())
                }
                0xe3 => c.u8().map(|_| ()),
                0xe4 | 0xe5 => c.u8().map(|f| {
                    let bit = if op == 0xe4 { kind::FLIP_S } else { kind::FLIP_T };
                    match f {
                        0 => p.kind &= !bit,
                        1 => p.kind |= bit,
                        2 => p.kind ^= bit,
                        3 => set_bit(&mut p.kind, bit, rng.unit() <= 0.5),
                        _ => {}
                    }
                }),
                0xe6 => {
                    p.kind |= kind::DIR_VEC;
                    Some(())
                }
                0xe7 => {
                    p.kind &= !kind::DIR_VEC;
                    Some(())
                }
                0xe8 => c.f32().map(|a| {
                    set_bit(&mut p.kind, kind::TRAIL, a > 0.0);
                    if a > 0.0 {
                        p.trail_alpha = a;
                    }
                }),
                0xe9 => (|| {
                    if p.prim_count != 0 {
                        p.prim = blend4(p.prim, p.prim_target, p.prim_remain, p.prim_count);
                    }
                    if p.env_count != 0 {
                        p.env = blend4(p.env, p.env_target, p.env_remain, p.env_count);
                    }
                    let flag = c.u8()?;
                    let step = c.u8()?;
                    let t = rng.unit();
                    let v = if step == 0 {
                        t
                    } else {
                        (f32::from(step) + 1.0) * t / f32::from(step)
                    };
                    for k in 0..4 {
                        if flag & (1 << k) != 0 {
                            let amt = v * f32::from(c.u8()?);
                            if flag & 0x10 != 0 {
                                p.prim_target[k] = clamp_add(p.prim_target[k], amt);
                            }
                            if flag & 0x20 != 0 {
                                p.env_target[k] = clamp_add(p.env_target[k], amt);
                            }
                        }
                    }
                    if p.prim_count == 0 {
                        p.prim = p.prim_target;
                    }
                    p.prim_remain = p.prim_count;
                    if p.env_count == 0 {
                        p.env = p.env_target;
                    }
                    p.env_remain = p.env_count;
                    Some(())
                })(),
                // material and ambient colours (lighting, not drawn here): read past them
                0xea | 0xeb => (|| {
                    c.ext()?;
                    let flag = c.u8()?;
                    if flag & 1 != 0 {
                        c.u8()?;
                    }
                    if flag & 8 != 0 {
                        c.u8()?;
                    }
                    Some(())
                })(),
                0xec => (|| {
                    c.u8()?;
                    c.f32()?;
                    Some(())
                })(),
                0xed => (|| {
                    let mut base = c.f32()?;
                    let range = c.f32()?;
                    let step = c.u8()?;
                    let t = rng.unit();
                    base += if step == 0 {
                        range * t
                    } else {
                        range * ((f32::from(step) + 1.0) * t) / f32::from(step)
                    };
                    p.rotate_target += base;
                    p.rotate += base;
                    Some(())
                })(),
                0xef => (|| {
                    let id = c.u16()?;
                    let flag = c.u8()?;
                    spawns.push(Spawn::Generator {
                        id: u32::from(id),
                        group_bits: Some(u32::from(flag & 7) << 0x19),
                    });
                    Some(())
                })(),
                0xf0..=0xf2 => c.i16().map(|_| ()),
                0xf3 => c.ext().map(|_| ()),
                0xf4 => c.f32().map(|_| ()),
                0xf5..=0xf7 => Some(()),
                0xfa => c.u8().map(|n| {
                    p.loop_count = n;
                    p.loop_ptr = c.at;
                }),
                0xfb => {
                    p.loop_count = p.loop_count.wrapping_sub(1);
                    if p.loop_count != 0 {
                        c.at = p.loop_ptr;
                    }
                    Some(())
                }
                0xfc => {
                    p.mark = c.at;
                    Some(())
                }
                0xfd => {
                    c.at = p.mark;
                    Some(())
                }
                0xfe | 0xff => {
                    p.life = 1;
                    p.wait = 0;
                    break true;
                }
                _ => None,
            };
            if r.is_none() {
                break false;
            }
            // a command that ended the particle (0xA7)
            if ended {
                break true;
            }
        };
        p.ptr = c.at;
        if !ok {
            // a damaged or unknown command list: the particle ends
            p.life = 1;
            p.wait = 0;
        }
        spawns
    }
}

fn set_bit(k: &mut u32, bit: u32, on: bool) {
    if on {
        *k |= bit;
    } else {
        *k &= !bit;
    }
}

fn finish_colors(p: &mut Particle) {
    if p.prim_count == 0 {
        p.prim = p.prim_target;
        p.prim_remain = 0;
    } else {
        p.prim_remain = p.prim_count;
    }
    if p.env_count == 0 {
        p.env = p.env_target;
        p.env_remain = 0;
    } else {
        p.env_remain = p.env_count;
    }
}

/// HSDLib's `ProcessRemains`: counters on their way to their targets.
fn remains(p: &mut Particle) {
    if p.size_count != 0 {
        p.size += (p.size_target - p.size) / f32::from(p.size_count);
        p.size_count -= 1;
    }
    for (count, remain, val, tgt) in [
        (&mut p.prim_count, &mut p.prim_remain, &mut p.prim, p.prim_target),
        (&mut p.env_count, &mut p.env_remain, &mut p.env, p.env_target),
    ] {
        if *count != 0 {
            *remain -= 1;
            if *remain <= 0 {
                *count = 0;
                *val = tgt;
            }
        }
    }
    if p.acmp_count != 0 {
        p.acmp_remain -= 1;
        if p.acmp_remain <= 0 {
            p.acmp_count = 0;
            p.acmp = p.acmp_target;
        }
    }
    if p.rotate_count != 0 {
        p.rotate += (p.rotate_target - p.rotate) / f32::from(p.rotate_count);
        p.rotate_count -= 1;
    }
}

/// HSDLib's `RotateVelocity`: turn the velocity by `value` radians about a random axis around it.
fn rotate_velocity(p: &mut Particle, value: f32, rng: &mut Rng) {
    let v = p.velocity;
    let yz = if v.z.abs() > 0.0 {
        v.y.atan2(v.z)
    } else if v.y < 0.0 {
        -FRAC_PI_2
    } else {
        FRAC_PI_2
    };
    let (s2, c4) = yz.sin_cos();
    let f = v.y * s2 + v.z * c4;
    let yza = if f.abs() > 0.0 {
        v.x.atan2(f)
    } else if v.x < 0.0 {
        -FRAC_PI_2
    } else {
        FRAC_PI_2
    };
    let (s3, c5) = yza.sin_cos();
    let mut vz = v.length();
    let x = TAU * rng.unit();
    let mut vy = vz * value.sin();
    let d6 = vy * x.cos();
    vy *= x.sin();
    vz *= value.cos();
    p.velocity = Vec3::new(
        d6 * c5 + vz * s3,
        c5 * (vz * s2) + (s3 * (-d6 * s2) + vy * c4),
        c5 * (vz * c4) + (s3 * (-d6 * c4) - vy * s2),
    );
}

/// Bounds-checked reads from a command list.
struct Cursor<'b> {
    b: &'b [u8],
    at: usize,
}

impl Cursor<'_> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.at)?;
        self.at += 1;
        Some(v)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from(self.u8()?) << 8 | u16::from(self.u8()?))
    }
    fn i16(&mut self) -> Option<i16> {
        self.u16().map(|v| v as i16)
    }
    /// One byte, or two when the first has its top bit set (HSDLib's `ReadExtendedByte`).
    fn ext(&mut self) -> Option<i16> {
        let b = self.u8()?;
        if b & 0x80 != 0 {
            Some(i16::from(b & 0x7f) * 0x100 + i16::from(self.u8()?))
        } else {
            Some(i16::from(b))
        }
    }
    fn f32(&mut self) -> Option<f32> {
        let b = self.b.get(self.at..self.at + 4)?;
        self.at += 4;
        Some(f32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desc(shape: u16, random: f32, commands: &[u8]) -> GeneratorDesc {
        GeneratorDesc {
            shape,
            flags: 0,
            tex_group: -1,
            gen_life: 3,
            life: 10,
            kind: 0,
            gravity: 0.0,
            friction: 0.0,
            velocity: Vec3::new(0.0, 1.0, 0.0),
            radius: 0.0,
            angle: 0.0,
            random,
            size: 1.0,
            params: [0.0; 3],
            commands: commands.to_vec(),
        }
    }

    fn bank(d: GeneratorDesc) -> ParticleBank {
        ParticleBank {
            bank: 0,
            id_start: 0,
            generators: vec![Some(d)],
            ..Default::default()
        }
    }

    #[test]
    fn newer_particles_are_drawn_first() {
        let b = bank(desc(shape::DISC, -2.0, &[0x14, 0xff]));
        let mut s = System::new(&b, 1);
        s.spawn(0, Put::At(Vec3::ZERO)).expect("spawns");
        s.step(None);
        s.step(None);
        let shown = s.shown();
        let ages: Vec<u32> = shown.iter().map(|p| p.age).collect();
        assert_eq!(ages, [0, 0, 1, 1]);
        // of one frame's, the last one made
        let made: Vec<u32> = shown.iter().map(|p| p.serial[1]).collect();
        assert_eq!(made, [4, 3, 2, 1]);
    }

    #[test]
    fn what_a_particle_starts_runs_last_to_first() {
        // a particle that starts generators 1 then 2: 2's particle is made first, so it is
        // drawn over 1's
        let mut b = bank(GeneratorDesc {
            gen_life: 1,
            ..desc(shape::DISC, -1.0, &[0xa5, 0, 1, 0xa5, 0, 2, 0xff])
        });
        for tex_group in [1, 2] {
            b.generators.push(Some(GeneratorDesc {
                tex_group,
                ..desc(shape::DISC, -1.0, &[0x14, 0xff])
            }));
        }
        let mut s = System::new(&b, 1);
        s.spawn(0, Put::At(Vec3::ZERO)).expect("spawns");
        s.step(None);
        let drawn: Vec<i16> = s.shown().iter().map(|p| p.tex_group).filter(|g| *g > 0).collect();
        assert_eq!(drawn, [1, 2]);
    }

    #[test]
    fn a_generator_spawns_and_its_particles_move_and_die() {
        // two a frame for the generator's 3 frames; each lives 10 frames; a list that waits 20
        let b = bank(desc(shape::DISC, -2.0, &[0x14, 0xff]));
        let mut s = System::new(&b, 1);
        s.spawn(0, Put::At(Vec3::X * 5.0)).expect("spawns");
        s.step(None);
        assert_eq!(s.particles.len(), 2);
        let y0 = s.particles[0].position.y;
        s.step(None);
        assert!(s.particles[0].position.y > y0, "moves along its velocity");
        assert!((s.particles[0].position.x - 5.0).abs() < 1e-4);
        for _ in 0..30 {
            s.step(None);
        }
        assert!(s.is_empty(), "{} left", s.particles.len());
    }

    #[test]
    fn the_same_seed_gives_the_same_particles() {
        let b = bank(desc(shape::SPHERE, 3.0, &[0x05, 0xff]));
        let run = |seed| {
            let mut s = System::new(&b, seed);
            s.spawn(0, Put::At(Vec3::ZERO));
            for _ in 0..3 {
                s.step(None);
            }
            s.particles.iter().map(|p| p.position).collect::<Vec<_>>()
        };
        assert_eq!(run(7), run(7));
    }

    #[test]
    fn colour_and_size_commands() {
        // size to 4 at once, prim colour (rgba) to 10,20,30,40 over 2 frames, then wait
        let mut cmds = vec![0xa0, 0x00];
        cmds.extend_from_slice(&4.0f32.to_be_bytes());
        cmds.extend_from_slice(&[0xcf, 0x02, 10, 20, 30, 40, 0x1f, 0xff]);
        let b = bank(desc(shape::DISC, -1.0, &cmds));
        let mut s = System::new(&b, 1);
        s.spawn(0, Put::At(Vec3::ZERO));
        s.step(None);
        let p = &s.particles[0];
        assert_eq!(p.size, 4.0);
        assert_eq!(
            p.prim(),
            [255; 4],
            "its first frame shows the colour it starts from"
        );
        s.step(None);
        let c = s.particles[0].prim();
        assert!(c[0] > 10 && c[0] < 255, "on its way: {c:?}");
        s.step(None);
        assert_eq!(s.particles[0].prim(), [10, 20, 30, 40]);
    }

    #[test]
    fn damaged_lists_end_the_particle_instead_of_panicking() {
        for cmds in [&[][..], &[0x80 | 7, 1, 2], &[0xfc, 0xfd], &[0xa0], &[0x37]] {
            let b = bank(desc(shape::LINE, -1.0, cmds));
            let mut s = System::new(&b, 3);
            s.spawn(0, Put::At(Vec3::ZERO));
            for _ in 0..40 {
                s.step(None);
            }
            assert!(s.is_empty());
        }
    }

    #[test]
    fn spawned_generators_and_particles_stay_bounded() {
        // every particle starts a new generator of itself: capped, never unbounded
        let b = bank(GeneratorDesc {
            gen_life: 0,
            ..desc(shape::DISC, -50.0, &[0xa5, 0, 0, 0xa4, 0, 0, 0x01, 0xfd])
        });
        let mut s = System::new(&b, 3);
        s.spawn(0, Put::At(Vec3::ZERO));
        for _ in 0..20 {
            s.step(None);
        }
        assert!(s.particles.len() <= MAX_PARTICLES);
        assert!(s.generators.len() <= MAX_GENERATORS);
    }

    #[test]
    fn a_particle_runs_once_on_its_first_frame_and_lives_its_life() {
        let b = bank(GeneratorDesc {
            gen_life: 1,
            life: 3,
            ..desc(shape::DISC, -1.0, &[0x1f, 0xff])
        });
        let mut s = System::new(&b, 1);
        s.spawn(0, Put::At(Vec3::ZERO));
        let mut ys = Vec::new();
        for _ in 0..5 {
            s.step(None);
            ys.push(s.shown().first().map(|p| p.position.y));
        }
        assert_eq!(ys, [Some(1.0), Some(2.0), Some(3.0), None, None]);
        assert!(s.is_empty());
    }

    #[test]
    fn generators_started_by_a_new_particle_run_on_the_same_frame() {
        // as the hit sparks do: a particle that only starts the generators that show
        let first = GeneratorDesc {
            gen_life: 1,
            life: 1,
            ..desc(shape::DISC, -1.0, &[0xa5, 0, 1, 0xff])
        };
        let mut b = bank(first);
        b.generators.push(Some(desc(shape::DISC, -2.0, &[0x1f, 0xff])));
        let mut s = System::new(&b, 1);
        s.spawn(0, Put::Space(Space::at(Vec3::X).scaled(Vec3::splat(0.5))));
        s.step(None);
        let shown = s.shown();
        assert_eq!(shown.len(), 2);
        // in the space of the one that started them
        assert!(shown.iter().all(|p| p.size == 0.5 && p.position.x == 1.0));
    }

    #[test]
    fn a_generator_makes_particles_for_each_frame_of_its_life() {
        let b = bank(desc(shape::DISC, -1.0, &[0x1f, 0xff]));
        let mut s = System::new(&b, 1);
        s.spawn(0, Put::At(Vec3::ZERO));
        for n in [1, 2, 3, 3] {
            s.step(None);
            assert_eq!(s.particles.len(), n);
        }
    }

    #[test]
    fn particles_stay_in_the_world_or_go_with_their_space() {
        let b = bank(GeneratorDesc {
            gen_life: 1,
            velocity: Vec3::ZERO,
            size: 2.0,
            radius: -4.0,
            ..desc(shape::DISC, -1.0, &[0x1f, 0xff])
        });
        let joint = |x: f32| Mat4::from_translation(Vec3::X * x) * Mat4::from_scale(Vec3::splat(3.0));
        let run = |put| {
            let mut s = System::new(&b, 1);
            s.spawn(0, put);
            s.step(Some(joint(10.0)));
            s.step(Some(joint(20.0)));
            s.shown()[0].clone()
        };
        // on the joint: made where it was then, not scaled
        let p = run(Put::Joint(joint(10.0)));
        assert!((p.position.distance(Vec3::X * 10.0) - 4.0).abs() < 1e-4);
        assert_eq!(p.size, 2.0);
        // in a space of its own on the joint: moves with it, sized by the space
        let own = Space::at(Vec3::ZERO).scaled(Vec3::splat(0.5));
        let on = |scale| Put::JointSpace {
            joint: joint(10.0),
            space: own,
            scale,
        };
        let p = run(on(false));
        assert!((p.position.distance(Vec3::X * 20.0) - 2.0).abs() < 1e-4);
        assert_eq!(p.size, 1.0);
        // taking the joint's scale too
        let p = run(on(true));
        assert!((p.position.distance(Vec3::X * 20.0) - 12.0).abs() < 1e-4);
        assert_eq!(p.size, 6.0);
        // put there once: stays
        let p = run(Put::Once(joint(5.0)));
        assert!((p.position.distance(Vec3::X * 5.0) - 4.0).abs() < 1e-4);
    }

    #[test]
    fn camera_generators_know_only_their_point_and_size() {
        let b = bank(GeneratorDesc {
            kind: kind::BILLBOARD_A,
            ..desc(shape::DISC, -1.0, &[0x1f, 0xff])
        });
        let mut s = System::new(&b, 1);
        s.spawn(0, Put::Joint(Mat4::from_translation(Vec3::Y * 7.0)));
        s.step(Some(Mat4::from_translation(Vec3::Y * 8.0)));
        let p = &s.shown()[0];
        assert_eq!(p.camera_at, Some(Vec3::Y * 8.0));
        assert!((p.position - Vec3::Y).length() < 1e-5, "along the camera's axes");
    }

    #[test]
    fn stopping_ends_the_particles_in_a_space_only() {
        let b = bank(desc(shape::DISC, -1.0, &[0x1f, 0xff]));
        for (put, left) in [(Put::At(Vec3::ZERO), 1), (Put::Space(Space::at(Vec3::ZERO)), 0)] {
            let mut s = System::new(&b, 1);
            s.spawn(0, put);
            s.step(None);
            s.stop();
            s.step(None);
            assert_eq!(s.particles.len(), left);
        }
    }

    #[test]
    fn a_ring_with_a_negative_angle_is_evenly_spread() {
        let b = bank(GeneratorDesc {
            radius: -1.0,
            angle: -0.1,
            ..desc(shape::DISC, -4.0, &[0x1f, 0xff])
        });
        let mut s = System::new(&b, 9);
        s.spawn(0, Put::At(Vec3::ZERO));
        s.step(None);
        let p: Vec<Vec3> = s.particles.iter().map(|p| p.position - p.velocity).collect();
        assert_eq!(p.len(), 4);
        for k in 0..4 {
            let d = p[k].distance(p[(k + 1) % 4]);
            assert!((d - 2f32.sqrt()).abs() < 1e-3, "a quarter apart: {d}");
        }
    }

    #[test]
    fn velocity_matrix_points_z_along_the_velocity() {
        let b = bank(desc(shape::DISC, -1.0, &[0xff]));
        let mut rng = Rng::new(1);
        for v in [Vec3::X, Vec3::Y, Vec3::new(1.0, 2.0, -3.0)] {
            let d = GeneratorDesc {
                velocity: v,
                ..b.generators[0].clone().expect("desc")
            };
            let g = Generator::new(&d, 0, Vec3::ZERO, Mat3::IDENTITY, &mut rng);
            let z = g.velocity_matrix() * Vec3::Z;
            assert!((z - v.normalize()).length() < 1e-4, "{v} -> {z}");
        }
    }

    #[test]
    fn a_huge_spawn_rate_ends() {
        for random in [-3e7, -1e20, f32::NEG_INFINITY, 1e20, f32::INFINITY] {
            let b = bank(desc(shape::DISC, random, &[0x14, 0xff]));
            let mut s = System::new(&b, 1);
            s.spawn(0, Put::At(Vec3::ZERO));
            for _ in 0..3 {
                s.step(None);
            }
            assert!(s.particles.len() <= MAX_PARTICLES);
        }
    }
}
