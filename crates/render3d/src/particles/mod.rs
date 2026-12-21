//! The game's particle effects (plan step 6.7): particle banks read from the user's effect files,
//! stepped frame by frame, and turned into camera-facing quads to draw.
//!
//! The bank format, the generators' spawn shapes, the particles' command lists and how a particle
//! is drawn are ported from HSDLib's viewer (`HSD_ParticleGroup.cs`, `HSD_TEXGraphicBank`,
//! `ParticleGenerator.cs`, `Particle.cs`, `ParticleSystem.cs`, `ps.frag`; MIT). Its comments cite
//! the game's code addresses: it was worked out from the game itself, and plan.md names it as the
//! source for this step. No game data is in this crate: every bank is read from the disc.

pub mod bank;
pub mod draw;
pub mod place;
pub mod sim;

pub use bank::{GeneratorDesc, ParticleBank, TexGroup};
pub use draw::{Order, Sprite, sprites};
pub use place::{Put, Space};
pub use sim::{Rng, System};

/// A particle's kind bits (HSDLib's `ParticleKind`).
pub mod kind {
    pub const GRAVITY: u32 = 0x0000_0001;
    pub const FRICTION: u32 = 0x0000_0002;
    pub const TORNADO: u32 = 0x0000_0004;
    /// Cut out by the alpha test: drawn before the others, and writes depth.
    pub const TEX_EDGE: u32 = 0x0000_0008;
    pub const COM_TLUT: u32 = 0x0000_0010;
    pub const MIRROR_S: u32 = 0x0000_0020;
    pub const MIRROR_T: u32 = 0x0000_0040;
    pub const PRIM_ENV: u32 = 0x0000_0080;
    pub const IMMRND: u32 = 0x0000_0100;
    pub const NEAREST_TEX: u32 = 0x0000_0200;
    pub const HAS_TEXTURE: u32 = 0x0000_0400;
    pub const EXEC_PAUSE: u32 = 0x0000_0800;
    pub const PNT_JOBJ: u32 = 0x0000_8000;
    pub const BILLBOARD_G: u32 = 0x0001_0000;
    pub const BILLBOARD_A: u32 = 0x0002_0000;
    pub const FLIP_S: u32 = 0x0004_0000;
    pub const FLIP_T: u32 = 0x0008_0000;
    pub const TRAIL: u32 = 0x0010_0000;
    pub const DIR_VEC: u32 = 0x0020_0000;
    /// Two bits from here: the blend mode (0 alpha, 1 additive, else none).
    pub const BLEND_SHIFT: u32 = 22;
    pub const FOG: u32 = 0x0100_0000;
    pub const BIT_GROUP: u32 = 0x0e00_0000;
    pub const POINT: u32 = 0x4000_0000;
    pub const LIGHTING: u32 = 0x8000_0000;
}
