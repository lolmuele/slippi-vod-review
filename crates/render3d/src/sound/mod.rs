//! The game's sounds for the live 3D view (plan step 6.8), read from the user's own disc: the
//! recordings ([`bank`]), the little scripts that play them ([`program`]), and a mixer that does
//! what the game's sound driver does with them ([`mixer`], [`reverb`]). Which sounds a moment of
//! a match starts is worked out in [`cues`] and by the app.
//!
//! How it all works was read from the Melee decompilation (`axdriver.c`, `synth.c`,
//! `lbaudio_ax.c`); the code is our own, and nothing from the disc is kept or shipped.

pub mod bank;
pub mod crowd;
pub mod cues;
pub mod floors;
pub mod library;
pub mod mixer;
pub mod program;
pub mod reverb;

/// Samples a second of everything the mixer makes: the console's own rate.
pub const RATE: u32 = 32_000;

/// Which sound: its group times 10000, and its place in it.
pub type SoundId = u32;

/// The ids the game means no sound with.
pub const NONE: SoundId = 540_000;

/// Whether `id` can be a sound at all.
pub fn is_sound(id: SoundId) -> bool {
    id < NONE
}

/// How long `id` is heard from `library`, in seconds (at most half a minute).
pub fn lasts(library: &std::sync::Arc<library::Library>, id: SoundId) -> f32 {
    let mut mixer = mixer::Mixer::new(library.clone());
    mixer.start(mixer::Start::plain(id));
    let most = 30 * RATE;
    let heard = (0..most).take_while(|_| {
        mixer.next_sample();
        !mixer.is_quiet()
    });
    heard.count() as f32 / RATE as f32
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    let s = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    let s = b.get(at..at.checked_add(2)?)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}
