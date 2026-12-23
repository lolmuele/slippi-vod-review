//! Mixes sounds into a WAV file, for comparing the mixer with the game's own output:
//! `mix <iso> <list> <out.wav>`. Each line of the list is `frame id volume pan track`, frames
//! counted at 60 a second from the first line's.

use std::path::Path;
use std::sync::Arc;
use svr_render3d::iso::GameFiles;
use svr_render3d::sound::RATE;
use svr_render3d::sound::library::Library;
use svr_render3d::sound::mixer::{Mixer, Start};

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [iso, list, out] = &args[..] else {
        eprintln!("usage: mix <iso> <list> <out.wav>");
        return Ok(());
    };
    let text = std::fs::read_to_string(list)?;
    let mut starts: Vec<(i64, Start)> = Vec::new();
    for line in text.lines() {
        let v: Vec<i64> = line.split_whitespace().map_while(|w| w.parse().ok()).collect();
        if let [frame, id, volume, pan, track, ..] = v[..] {
            let start = Start {
                id: id as u32,
                volume: volume as u8,
                pan: pan as u8,
                track: track as u32,
                pitch: 0,
            };
            starts.push((frame, start));
        }
    }
    let mut files = GameFiles::open_iso(Path::new(iso))?;
    let library = Library::load(&mut files, starts.iter().map(|s| s.1.id))?;
    let mut mixer = Mixer::new(Arc::new(library));
    let first = starts.first().map_or(0, |s| s.0);
    let last = starts.last().map_or(0, |s| s.0) + 180;
    let mut next = starts.into_iter().peekable();
    let mut pcm: Vec<u8> = Vec::new();
    let rate = i64::from(RATE);
    for n in 0..(last - first) * rate / 60 {
        while let Some((_, s)) = next.next_if(|s| (s.0 - first) * rate / 60 <= n) {
            mixer.start(s);
        }
        for v in mixer.next_sample() {
            pcm.extend(((v * 32_767.0) as i16).to_le_bytes());
        }
    }
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + pcm.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 2, 0]);
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 4).to_le_bytes());
    wav.extend([4, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend((pcm.len() as u32).to_le_bytes());
    wav.extend(pcm);
    std::fs::write(out, wav)?;
    Ok(())
}
