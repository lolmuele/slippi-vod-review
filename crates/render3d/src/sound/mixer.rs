//! Plays sounds the way the game's sound driver does: every 5 ms each sound's script goes on, and
//! what they play is mixed with its volume, side, pitch and echo at 32 kHz.

use super::bank::Recording;
use super::library::Library;
use super::program::{Act, Command};
use super::reverb::{Delay, Reverb};
use super::{RATE, SoundId};
use std::sync::Arc;

/// Samples between two steps of the scripts.
pub const TICK: usize = 160;
/// The most recordings the console plays at once.
const MOST: usize = 64;
/// How much a recording's loudness (1 being as it was made) can change in a sample.
const RAMP: f32 = 20.0 / 32_767.0;
/// How loud the game has its sounds against its music.
const EFFECTS: f32 = 223.0 / 255.0;
/// The lowest and highest a script's pitch goes, in cents.
const PITCHES: std::ops::RangeInclusive<i32> = -10_800..=2400;
/// How long everything takes to go quiet, in samples.
const HUSH: f32 = 320.0;
/// Commands a script can run without waiting before it is given up.
const RUNAWAY: usize = 10_000;

/// A sound to start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Start {
    pub id: SoundId,
    /// 255: as loud as it gets. (The game starts most at 254.)
    pub volume: u8,
    /// 0 left, 128 middle, 255 right.
    pub pan: u8,
    /// A sound stops the last one on its track (0: none).
    pub track: u32,
    /// How much higher it is played, in cents.
    pub pitch: i16,
}

impl Start {
    pub fn plain(id: SoundId) -> Start {
        Start {
            id,
            volume: 254,
            pan: 128,
            track: 0,
            pitch: 0,
        }
    }
}

/// What a script has set so far.
#[derive(Clone, Copy, Debug)]
struct Settings {
    volume: u8,
    pan: u8,
    pitch: i32,
    echo: u8,
    echo_scale: u8,
    delay: u8,
    delay_scale: u8,
}

/// A sound whose script runs, or whose last recording still plays.
#[derive(Clone, Debug)]
struct Sound {
    start: Start,
    script: Arc<[Command]>,
    /// The next command, `None` once the script has ended.
    at: Option<usize>,
    /// Ticks until it, and whether that command's own wait is over.
    wait: u32,
    waited: bool,
    repeats: u16,
    endless: bool,
    set: Settings,
    /// A recording to play when it next waits.
    play: Option<u32>,
    /// The recording it plays, by its number in [`Mixer::playing`].
    voice: Option<u64>,
}

/// A recording being played.
#[derive(Clone, Debug)]
struct Voice {
    number: u64,
    track: u32,
    recording: Arc<Recording>,
    /// Where it is, in its samples.
    at: f64,
    step: f64,
    /// Its loudness now, and what that goes to.
    gain: f32,
    target: f32,
    /// Stopped: it goes once it is quiet.
    stopped: bool,
    done: bool,
    mix: Mix,
}

/// How much of a recording goes where: straight out, to the room and to the delay, and how much
/// of that to each side.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mix {
    dry: f32,
    echo: f32,
    delay: f32,
    sides: [f32; 2],
}

impl Settings {
    fn mix(&self) -> Mix {
        let share = |a: u8, b: u8| f32::from(a) * f32::from(b) / 65_535.0;
        let a = share(self.echo_scale, self.echo);
        let b = share(self.delay_scale, self.delay);
        let pan = f32::from(self.pan) / 255.0;
        Mix {
            dry: (1.0 - a) * (1.0 - b).sqrt(),
            echo: a.sqrt(),
            delay: b.sqrt() * (1.0 - a).sqrt(),
            sides: [(1.0 - pan).sqrt(), pan.sqrt()],
        }
    }

    fn gain(&self, start: &Start) -> f32 {
        f32::from(self.volume) / 255.0 * (f32::from(start.volume) / 255.0) * EFFECTS
    }

    /// Samples of `recording` for each of ours.
    fn step(&self, start: &Start, recording: &Recording) -> f64 {
        let cents = f64::from(self.pitch + i32::from(start.pitch));
        f64::from(recording.rate) / f64::from(RATE) * (cents / 1200.0).exp2()
    }
}

/// Everything sounding.
#[derive(Clone, Debug)]
pub struct Mixer {
    library: Arc<Library>,
    sounds: Vec<Sound>,
    playing: Vec<Voice>,
    count: u64,
    reverb: Reverb,
    delay: Delay,
    /// What was mixed of the current tick and how much of it was given out.
    block: Vec<[f32; 2]>,
    given: usize,
    /// How loud everything is while it goes quiet (`None`: it isn't).
    hush: Option<f32>,
    /// Sounds started while it does.
    next: Vec<Start>,
}

impl Mixer {
    pub fn new(library: Arc<Library>) -> Mixer {
        Mixer {
            library,
            sounds: Vec::new(),
            playing: Vec::new(),
            count: 0,
            reverb: Reverb::default(),
            delay: Delay::default(),
            block: vec![[0.0; 2]; TICK],
            given: TICK,
            hush: None,
            next: Vec::new(),
        }
    }

    /// Start a sound with the next tick.
    pub fn start(&mut self, start: Start) {
        if self.hush.is_some() {
            self.next.push(start);
            return;
        }
        let Some(script) = self.library.script(start.id) else {
            return;
        };
        self.sounds.push(Sound {
            start,
            script: script.into(),
            at: Some(0),
            wait: 0,
            waited: false,
            repeats: 0,
            endless: false,
            set: Settings {
                volume: 255,
                pan: start.pan,
                pitch: 0,
                echo: 0,
                echo_scale: 255,
                delay: 1,
                delay_scale: 255,
            },
            play: None,
            voice: None,
        });
    }

    /// Stop the sounds on a track.
    pub fn stop_track(&mut self, track: u32) {
        self.next.retain(|s| s.track != track);
        for s in &self.sounds {
            if s.start.track == track {
                stop(&mut self.playing, s.voice);
            }
        }
        self.sounds.retain(|s| s.start.track != track);
    }

    /// Everything goes quiet, quickly and without a click.
    pub fn hush(&mut self) {
        self.next.clear();
        if self.hush.is_none() && !self.is_quiet() {
            self.hush = Some(1.0);
        }
    }

    /// Whether nothing plays (the last echoes may still be heard).
    pub fn is_quiet(&self) -> bool {
        self.sounds.is_empty() && self.playing.is_empty() && self.next.is_empty()
    }

    /// The next samples, left and right, 1 being the loudest there is.
    pub fn next_sample(&mut self) -> [f32; 2] {
        if self.given >= self.block.len() {
            self.tick();
            self.given = 0;
        }
        let v = self.block[self.given];
        self.given += 1;
        v
    }

    fn tick(&mut self) {
        let mut sounds = std::mem::take(&mut self.sounds);
        sounds.retain_mut(|s| self.run(s));
        self.sounds = sounds;
        for out in &mut self.block {
            let (mut dry, mut echo, mut delay) = ([0.0; 2], [0.0; 2], [0.0; 2]);
            for v in &mut self.playing {
                let sample = v.next();
                for side in 0..2 {
                    let s = sample[side] * v.mix.sides[side];
                    dry[side] += s * v.mix.dry;
                    echo[side] += s * v.mix.echo;
                    delay[side] += s * v.mix.delay;
                }
            }
            let echo = self.reverb.step(echo);
            let delay = self.delay.step(delay);
            let loud = match &mut self.hush {
                Some(h) => {
                    *h = (*h - 1.0 / HUSH).max(0.0);
                    *h
                }
                None => 1.0,
            };
            for side in 0..2 {
                out[side] = ((dry[side] + echo[side] + delay[side]) * loud).clamp(-1.0, 1.0);
            }
        }
        self.playing.retain(|v| !v.done);
        if self.hush == Some(0.0) {
            self.hush = None;
            self.sounds.clear();
            self.playing.clear();
            self.reverb.clear();
            self.delay.clear();
            for s in std::mem::take(&mut self.next) {
                self.start(s);
            }
        }
    }

    /// Run a sound's script for a tick; whether the sound goes on.
    fn run(&mut self, s: &mut Sound) -> bool {
        // its recording came to its end: the script goes with it
        if s.voice
            .is_some_and(|n| self.playing.iter().all(|v| v.number != n))
        {
            return false;
        }
        for _ in 0..RUNAWAY {
            let Some(at) = s.at else { return true };
            if s.wait > 0 {
                s.wait -= 1;
                return true;
            }
            let Some(&c) = s.script.get(at) else {
                return self.apply(s);
            };
            if c.wait > 0 && !s.waited {
                // what was set so far is done before it waits
                if !self.apply(s) {
                    return false;
                }
                s.waited = true;
                s.wait = c.wait;
                continue;
            }
            s.waited = false;
            s.at = Some(at + 1);
            let by = |v: u8, by: i8| (i32::from(v) + i32::from(by)).clamp(0, 255) as u8;
            let set = &mut s.set;
            match c.act {
                Act::Nothing => {}
                Act::Play(n) => s.play = Some(n),
                Act::Repeat(n) => {
                    s.repeats = n;
                    s.endless |= n == 0;
                }
                Act::Back(n) => {
                    if s.endless || s.repeats != 0 {
                        s.repeats = s.repeats.wrapping_sub(1);
                        s.at = Some((at + 1).saturating_sub(n as usize));
                    }
                }
                Act::Volume(v) => set.volume = v,
                Act::VolumeBy(v) => set.volume = by(set.volume, v),
                Act::Pan(v) => set.pan = v,
                Act::PanBy(v) => set.pan = by(set.pan, v),
                Act::Pitch(v) => set.pitch = i32::from(v),
                Act::PitchBy(v) => {
                    set.pitch = (set.pitch + i32::from(v)).clamp(*PITCHES.start(), *PITCHES.end());
                }
                Act::Echo(v) => set.echo = v,
                Act::EchoBy(v) => set.echo = by(set.echo, v),
                Act::EchoScale(v) => set.echo_scale = v,
                Act::Delay(v) => set.delay = v,
                Act::DelayBy(v) => set.delay = by(set.delay, v),
                Act::DelayScale(v) => set.delay_scale = v,
                Act::End => {
                    s.at = None;
                    return self.apply(s) && s.voice.is_some();
                }
                Act::Stop => {
                    self.apply(s);
                    stop(&mut self.playing, s.voice);
                    return false;
                }
            }
        }
        false
    }

    /// Do what the script has set: play its next recording, or change the one that plays. `false`
    /// when there is nothing to play.
    fn apply(&mut self, s: &mut Sound) -> bool {
        let gain = s.set.gain(&s.start);
        if let Some(n) = s.play.take() {
            let Some(recording) = self.library.recording(n).filter(|_| self.playing.len() < MOST) else {
                return false;
            };
            if s.start.track != 0 {
                for v in self.playing.iter_mut().filter(|v| v.track == s.start.track) {
                    v.stop();
                }
            }
            self.count += 1;
            self.playing.push(Voice {
                number: self.count,
                track: s.start.track,
                recording: recording.clone(),
                at: 0.0,
                step: s.set.step(&s.start, recording),
                gain,
                target: gain,
                stopped: false,
                done: false,
                mix: s.set.mix(),
            });
            s.voice = Some(self.count);
        } else if let Some(v) = s
            .voice
            .and_then(|n| self.playing.iter_mut().find(|v| v.number == n))
            && !v.stopped
        {
            v.target = gain;
            v.step = s.set.step(&s.start, &v.recording);
            v.mix = s.set.mix();
        }
        true
    }
}

fn stop(playing: &mut [Voice], number: Option<u64>) {
    if let Some(v) = playing.iter_mut().find(|v| Some(v.number) == number) {
        v.stop();
    }
}

impl Voice {
    fn stop(&mut self) {
        self.stopped = true;
        self.target = 0.0;
    }

    /// Its next sample, left and right.
    fn next(&mut self) -> [f32; 2] {
        if self.done {
            return [0.0; 2];
        }
        self.gain += (self.target - self.gain).clamp(-RAMP, RAMP);
        if self.stopped && self.gain <= 0.0 {
            self.done = true;
            return [0.0; 2];
        }
        let i = self.at as usize;
        let part = self.at.fract() as f32;
        let mut out = [0.0; 2];
        let mut over = true;
        for (c, channel) in self.recording.channels.iter().take(2).enumerate() {
            let get = |i: usize| {
                let n = channel.pcm.len();
                let i = match channel.repeats {
                    Some(from) if i >= n && from < n => from + (i - n) % (n - from),
                    _ => i,
                };
                channel.pcm.get(i).map(|v| f32::from(*v) / 32_768.0)
            };
            if let Some(a) = get(i) {
                over = false;
                let b = get(i + 1).unwrap_or(0.0);
                out[c] = (a + (b - a) * part) * self.gain;
            }
        }
        if self.recording.channels.len() == 1 {
            out[1] = out[0];
        }
        self.done |= over;
        self.at += self.step;
        // (a loop goes on for as long as it likes, but the place shouldn't lose its fraction)
        if let Some(c) = self.recording.channels.first()
            && let Some(from) = c.repeats.filter(|f| *f < c.pcm.len())
        {
            let n = c.pcm.len();
            if self.at >= n as f64 {
                self.at = from as f64 + (self.at - n as f64) % (n - from) as f64;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::bank::Bank;
    use super::super::program::Programs;
    use super::super::program::tests::{synthetic, word};
    use super::*;
    use std::collections::HashMap;

    /// A mixer whose recording 0 is 10 ms of one value, 1 the same going round for ever.
    fn mixer(scripts: &[&[u32]]) -> Mixer {
        let bank = super::super::bank::tests::synthetic(0, &[(&[4; 320], None), (&[4; 320], Some(0))]);
        let bank = Bank::parse(bank).unwrap();
        let recordings: HashMap<_, _> = (0..2)
            .map(|n| (n, Arc::new(bank.recording(n).unwrap())))
            .collect();
        let programs = Programs::parse(&synthetic(&[scripts])).unwrap();
        Mixer::new(Arc::new(Library::new(programs, recordings)))
    }

    fn take(m: &mut Mixer, n: usize) -> Vec<f32> {
        (0..n).map(|_| m.next_sample()[0]).collect()
    }

    /// What one is as loud as, played at full volume in the middle.
    fn full() -> f32 {
        1024.0 / 32_768.0 * EFFECTS * (127.0f32 / 255.0).sqrt() * (1.0 - 1.0 / 257.0f32).sqrt()
    }

    #[test]
    fn plays_a_recording_to_its_end() {
        let mut m = mixer(&[&[word(1, 0), word(16, 0), word(6, 255), word(14, 0)]]);
        assert_eq!(take(&mut m, 100), [0.0; 100]);
        m.start(Start {
            volume: 255,
            ..Start::plain(0)
        });
        let out = take(&mut m, 700);
        // it starts with the next tick
        assert_eq!(out[59], 0.0);
        assert!((out[60] - full()).abs() < 1e-4, "{} {}", out[60], full());
        assert!((out[60 + 300] - full()).abs() < 1e-4);
        assert_eq!(out[60 + 321], 0.0);
        assert!(m.is_quiet());
    }

    #[test]
    fn a_script_changes_what_it_plays() {
        // an octave up, half as loud after two ticks, stopped after eight more
        let script = [
            word(1, 1),
            word(16, 0),
            word(6, 200),
            word(12, 1200),
            word(6, 2 << 8 | 100),
            word(0, 8),
            word(15, 0),
        ];
        let mut m = mixer(&[&script]);
        m.start(Start::plain(0));
        let out = take(&mut m, 2400);
        assert!((out[1500] / out[100] - 0.5).abs() < 0.01);
        assert!(out[319] == out[100] && out[330] < out[319] && out[1650] > 0.0);
        assert_eq!(out[2300], 0.0);
        assert!(m.is_quiet());
    }

    #[test]
    fn repeats_run_as_often_as_they_say() {
        // three times: played, waited a tick for
        let script = [
            word(2, 2),
            word(1, 0),
            word(16, 0),
            word(0, 1),
            word(3, 4),
            word(15, 0),
        ];
        let mut m = mixer(&[&script]);
        m.start(Start::plain(0));
        take(&mut m, TICK * 2);
        assert_eq!(m.count, 2);
        take(&mut m, TICK * 4);
        assert_eq!(m.count, 3);
    }

    #[test]
    fn a_track_holds_one_sound() {
        let mut m = mixer(&[&[word(1, 1), word(16, 0), word(6, 255), word(14, 0)]]);
        let on = |track| Start {
            track,
            ..Start::plain(0)
        };
        m.start(on(30));
        take(&mut m, TICK);
        m.start(on(30));
        m.start(on(0));
        take(&mut m, 3 * TICK);
        assert_eq!(m.playing.iter().filter(|v| !v.stopped).count(), 2);
        m.stop_track(30);
        take(&mut m, 13 * TICK);
        assert_eq!((m.playing.len(), m.sounds.len()), (1, 1));
        // everything stops without a click, and what is started meanwhile comes after
        m.hush();
        m.start(on(0));
        let out = take(&mut m, 2 * TICK);
        assert!(out.windows(2).all(|w| (w[1] - w[0]).abs() < 0.001));
        assert!(out[2 * TICK - 1].abs() < 0.001);
        assert!(take(&mut m, TICK)[80] > 0.0);
    }

    #[test]
    fn sides_and_missing_sounds() {
        let mut m = mixer(&[
            &[word(1, 0), word(16, 0), word(14, 0)],
            &[word(1, 9), word(14, 0)],
        ]);
        m.start(Start {
            pan: 255,
            ..Start::plain(0)
        });
        // no such recording, no such script
        m.start(Start::plain(1));
        m.start(Start::plain(77));
        let [l, r] = m.next_sample();
        assert!(l == 0.0 && r > 0.0);
        take(&mut m, 600);
        assert!(m.is_quiet());
    }
}
