//! The game's sounds on the sound device: what the 3D view's tabs play, mixed and handed to the
//! system. A thread of its own opens the device when there is something to hear and lets it go
//! again after a while of quiet; without one everything stays silent. Nothing here blocks the UI
//! thread: it only sends messages.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use svr_render3d::sound::RATE;
use svr_render3d::sound::library::Library;
use svr_render3d::sound::mixer::{Mixer, Start};

/// Something a sound does, so many seconds from now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timed {
    pub after: f32,
    pub what: What,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Start(Start),
    /// Whatever sounds on this track stops.
    Stop(u32),
}

/// Messages of the players to the engine; each has its number.
#[derive(Clone, Debug)]
enum Msg {
    Open(u64, Arc<Library>),
    /// The view goes on: what is to be heard, how loud all is (0 to 1), when it was sent.
    Go(u64, Vec<Timed>, f32, Instant),
    /// Quiet, at once.
    Hush(u64),
    /// Nothing more comes, but what sounds may end by itself.
    RingOut(u64),
    Close(u64),
}

/// One view's sounds. Dropping it silences them.
pub struct Player {
    number: u64,
    to: Sender<Msg>,
}

impl Player {
    /// To play the sounds of `library`.
    pub fn new(library: Arc<Library>) -> Player {
        Player::sending(library, output())
    }

    fn sending(library: Arc<Library>, to: Sender<Msg>) -> Player {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let _ = to.send(Msg::Open(number, library));
        Player { number, to }
    }

    /// The view went on: play these. To be called with every picture while it plays, also without
    /// new sounds: else what sounds is hushed ([`FORGOTTEN`]).
    pub fn go(&self, sounds: Vec<Timed>, gain: f32) {
        let _ = self.to.send(Msg::Go(self.number, sounds, gain, Instant::now()));
    }

    pub fn hush(&self) {
        let _ = self.to.send(Msg::Hush(self.number));
    }

    pub fn ring_out(&self) {
        let _ = self.to.send(Msg::RingOut(self.number));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.to.send(Msg::Close(self.number));
    }
}

/// Seconds after which a view that says nothing any more (its tab was left) is hushed, ...
const FORGOTTEN: f32 = 0.4;
/// ... and one that rings out.
const RINGS: f32 = 6.0;
/// Sounds that couldn't be started this long after they were due are left out.
const TOO_LATE: Duration = Duration::from_millis(250);
/// Sounds waiting for their time at most (nobody takes them without a device).
const WAITING: usize = 512;
/// Seconds of quiet after which the device is let go.
const IDLE: f32 = 8.0;

/// The sounds of one view.
struct Source {
    number: u64,
    mixer: Mixer,
    waiting: VecDeque<(u64, What)>,
    /// How loud it is, and is to be.
    gain: f32,
    to_gain: f32,
    /// Samples until it is hushed unless the view goes on.
    patience: u64,
}

/// Mixes the views' sounds at the device's rate.
struct Engine {
    sources: Vec<Source>,
    /// Samples given out so far (of the sounds' own rate).
    now: u64,
    resampler: Resampler,
    /// Samples of quiet.
    quiet: u64,
}

fn samples(seconds: f32) -> u64 {
    (seconds.max(0.0) * RATE as f32) as u64
}

impl Engine {
    fn new(rate: u32) -> Engine {
        Engine {
            sources: Vec::new(),
            now: 0,
            resampler: Resampler::new(rate),
            quiet: 0,
        }
    }

    fn find(&mut self, k: u64) -> Option<&mut Source> {
        self.sources.iter_mut().find(|s| s.number == k)
    }

    fn take(&mut self, msg: Msg) {
        let now = self.now;
        match msg {
            Msg::Open(number, library) => self.sources.push(Source {
                number,
                mixer: Mixer::new(library),
                waiting: VecDeque::new(),
                gain: 0.0,
                to_gain: 0.0,
                patience: 0,
            }),
            Msg::Go(k, sounds, gain, sent) => {
                let Some(s) = self.find(k) else { return };
                if s.mixer.is_quiet() {
                    s.gain = gain;
                }
                s.to_gain = gain;
                s.patience = samples(FORGOTTEN);
                let late = sent.elapsed();
                for t in sounds {
                    // (what stops something does so however late)
                    let start = matches!(t.what, What::Start(_));
                    if start && (late > TOO_LATE || s.waiting.len() >= WAITING) {
                        continue;
                    }
                    let at = now + samples(t.after - late.as_secs_f32());
                    s.waiting.push_back((at, t.what));
                }
                self.quiet = 0;
            }
            Msg::Hush(k) => {
                if let Some(s) = self.find(k) {
                    s.hush();
                }
            }
            Msg::RingOut(k) => {
                if let Some(s) = self.find(k) {
                    s.patience = samples(RINGS);
                }
            }
            Msg::Close(k) => self.sources.retain(|s| s.number != k),
        }
    }

    /// The next sample of the sounds' own rate.
    fn next(&mut self) -> [f32; 2] {
        let mut out = [0.0; 2];
        let mut quiet = true;
        for s in &mut self.sources {
            // (each is due later than the one before)
            while let Some((_, what)) = s.waiting.front().filter(|(at, _)| *at <= self.now).copied() {
                s.waiting.pop_front();
                match what {
                    What::Start(start) => s.mixer.start(start),
                    What::Stop(track) => s.mixer.stop_track(track),
                }
            }
            match s.patience {
                0 => {}
                1 => {
                    s.patience = 0;
                    s.hush();
                }
                _ => s.patience -= 1,
            }
            quiet &= s.mixer.is_quiet() && s.patience == 0;
            s.gain += (s.to_gain - s.gain) * GAIN_MOVES;
            let v = s.mixer.next_sample();
            out[0] += v[0] * s.gain;
            out[1] += v[1] * s.gain;
        }
        self.now += 1;
        self.quiet = if quiet { self.quiet + 1 } else { 0 };
        out
    }

    /// Fill what the device plays next, of so many channels: the first two are heard, or both in
    /// one.
    fn fill<T: SizedSample + FromSample<f32>>(&mut self, out: &mut [T], channels: usize) {
        for frame in out.chunks_mut(channels.max(1)) {
            while self.resampler.wants() {
                let next = self.next();
                self.resampler.put(next);
            }
            let [l, r] = self.resampler.get().map(|v| v.clamp(-1.0, 1.0));
            match frame {
                [one] => *one = T::from_sample((l + r) / 2.0),
                [a, b, rest @ ..] => {
                    (*a, *b) = (T::from_sample(l), T::from_sample(r));
                    rest.fill(T::from_sample(0.0));
                }
                [] => {}
            }
        }
    }

    fn is_idle(&self) -> bool {
        self.quiet > samples(IDLE)
    }
}

/// How far a changed volume moves with every sample (no clicks).
const GAIN_MOVES: f32 = 0.005;

impl Source {
    fn hush(&mut self) {
        self.waiting.clear();
        self.mixer.hush();
        self.patience = 0;
    }
}

/// Samples to each side a resampled one is made of, and the places between two it is tabled for.
const REACH: usize = 12;
const PHASES: usize = 256;

/// From the sounds' rate to the device's: a windowed sinc.
struct Resampler {
    table: Vec<[f32; 2 * REACH]>,
    last: VecDeque<[f32; 2]>,
    /// Where between its middle samples the next one is, and how far one is from the next.
    at: f64,
    step: f64,
}

impl Resampler {
    fn new(rate: u32) -> Resampler {
        use std::f64::consts::PI;
        let step = f64::from(RATE) / f64::from(rate.max(1));
        // (a slower device can't have the highest notes)
        let cut = (1.0 / step).min(1.0);
        let weight = |x: f64| {
            let sinc = if x == 0.0 {
                1.0
            } else {
                (PI * x * cut).sin() / (PI * x * cut)
            };
            let window = 0.5 + 0.5 * (PI * x / (REACH as f64 + 1.0)).cos();
            sinc * window * cut
        };
        let row = |p: usize| {
            let between = p as f64 / PHASES as f64;
            let all: [f64; 2 * REACH] =
                std::array::from_fn(|k| weight(k as f64 - (REACH as f64 - 1.0) - between));
            let sum: f64 = all.iter().sum();
            all.map(|w| (w / sum) as f32)
        };
        Resampler {
            table: (0..=PHASES).map(row).collect(),
            last: std::iter::repeat_n([0.0; 2], 2 * REACH).collect(),
            at: 0.0,
            step,
        }
    }

    /// Whether it needs another sample before the next one comes out.
    fn wants(&self) -> bool {
        self.at >= 1.0
    }

    fn put(&mut self, sample: [f32; 2]) {
        self.last.pop_front();
        self.last.push_back(sample);
        self.at -= 1.0;
    }

    fn get(&mut self) -> [f32; 2] {
        let row = &self.table[((self.at * PHASES as f64).round() as usize).min(PHASES)];
        let mut out = [0.0; 2];
        for (w, s) in row.iter().zip(&self.last) {
            out[0] += w * s[0];
            out[1] += w * s[1];
        }
        self.at += self.step;
        out
    }
}

/// Where the players send to: the output's thread, started with the first of them.
fn output() -> Sender<Msg> {
    static OUTPUT: OnceLock<Sender<Msg>> = OnceLock::new();
    let to = OUTPUT.get_or_init(|| {
        let (to, from) = unbounded();
        // (tests don't make noise)
        if !cfg!(test) {
            let run = std::thread::Builder::new().name("sound".into());
            if let Err(e) = run.spawn(move || output_thread(&from)) {
                eprintln!("sound: {e}");
            }
        }
        to
    });
    to.clone()
}

/// Seconds until the device is tried again after it failed.
const TRY_AGAIN: Duration = Duration::from_secs(5);

/// What the device's thread tells the output's.
enum Over {
    Idle,
    Broken(String),
}

fn output_thread(from: &Receiver<Msg>) {
    let engine = Arc::new(Mutex::new(Engine::new(RATE)));
    let mut told = false;
    let take = |msg: Msg| {
        if let Ok(mut e) = engine.lock() {
            e.take(msg);
        }
    };
    loop {
        // the device is opened once somebody plays something
        loop {
            let Ok(msg) = from.recv() else { return };
            let plays = matches!(msg, Msg::Go(..));
            take(msg);
            if plays {
                break;
            }
        }
        let (over_to, over) = unbounded();
        let problem = match open(&engine, from, &over_to) {
            Ok(_stream) => match over.recv() {
                Ok(Over::Idle) | Err(_) => continue,
                Ok(Over::Broken(e)) => e,
            },
            Err(e) => e.to_string(),
        };
        if !told {
            eprintln!("sound: {problem}");
            told = true;
        }
        let until = Instant::now() + TRY_AGAIN;
        while let Ok(msg) = from.recv_deadline(until) {
            take(msg);
        }
    }
}

/// Start playing on the system's own choice of device.
fn open(
    engine: &Arc<Mutex<Engine>>,
    from: &Receiver<Msg>,
    over: &Sender<Over>,
) -> Result<cpal::Stream, cpal::Error> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or(ErrorKind::DeviceNotAvailable)?;
    let supported = device.default_output_config()?;
    let format = supported.sample_format();
    let own: StreamConfig = supported.into();
    // soon enough to fit the picture, if the device can
    let quick = StreamConfig {
        buffer_size: BufferSize::Fixed(own.sample_rate / BUFFERS),
        ..own
    };
    if let Ok(mut e) = engine.lock() {
        e.resampler = Resampler::new(own.sample_rate);
        e.quiet = 0;
    }
    let try_with = |config: StreamConfig| -> Result<cpal::Stream, cpal::Error> {
        let args = (&device, config, engine, from, over);
        let stream = match format {
            SampleFormat::F32 => stream::<f32>(args),
            SampleFormat::F64 => stream::<f64>(args),
            SampleFormat::I8 => stream::<i8>(args),
            SampleFormat::I16 => stream::<i16>(args),
            SampleFormat::I24 => stream::<cpal::I24>(args),
            SampleFormat::I32 => stream::<i32>(args),
            SampleFormat::U8 => stream::<u8>(args),
            SampleFormat::U16 => stream::<u16>(args),
            SampleFormat::U32 => stream::<u32>(args),
            _ => Err(ErrorKind::UnsupportedConfig.into()),
        }?;
        stream.play()?;
        Ok(stream)
    };
    try_with(quick).or_else(|_| try_with(own))
}

/// Parts of a second the device asks for at a time.
const BUFFERS: u32 = 100;

type Args<'a> = (
    &'a cpal::Device,
    StreamConfig,
    &'a Arc<Mutex<Engine>>,
    &'a Receiver<Msg>,
    &'a Sender<Over>,
);

fn stream<T: SizedSample + FromSample<f32>>(
    (device, config, engine, from, over): Args,
) -> Result<cpal::Stream, cpal::Error> {
    let channels = usize::from(config.channels);
    let (engine, from, idle, broken) = (engine.clone(), from.clone(), over.clone(), over.clone());
    device.build_output_stream(
        config,
        move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
            // (nobody else has it for long)
            let Ok(mut e) = engine.lock() else { return };
            while let Ok(msg) = from.try_recv() {
                e.take(msg);
            }
            e.fill(out, channels);
            if e.is_idle() {
                e.quiet = 0;
                let _ = idle.send(Over::Idle);
            }
        },
        move |e: cpal::Error| {
            let goes_on = matches!(
                e.kind(),
                ErrorKind::DeviceChanged | ErrorKind::Xrun | ErrorKind::RealtimeDenied
            );
            if !goes_on {
                let _ = broken.send(Over::Broken(e.to_string()));
            }
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> (Engine, Player, Receiver<Msg>) {
        let (to, from) = unbounded();
        let player = Player::sending(Arc::default(), to);
        let mut e = Engine::new(RATE);
        e.take(from.recv().unwrap());
        (e, player, from)
    }

    fn start(track: u32) -> What {
        What::Start(Start {
            track,
            ..Start::plain(1)
        })
    }

    #[test]
    fn sounds_wait_for_their_time_and_old_ones_are_left_out() {
        let (mut e, player, from) = engine();
        let at = |after, what| Timed { after, what };
        player.go(vec![at(0.0, start(1)), at(0.1, start(2))], 1.0);
        e.take(from.recv().unwrap());
        assert_eq!(e.sources[0].waiting.len(), 2);
        e.next();
        assert_eq!(e.sources[0].waiting.len(), 1);
        for _ in 0..samples(0.11) {
            e.next();
        }
        assert!(e.sources[0].waiting.is_empty());
        // nobody took this one for a second: only what stops is done
        let Some(long_ago) = Instant::now().checked_sub(Duration::from_secs(1)) else {
            return;
        };
        let old = vec![at(0.0, start(1)), at(0.0, What::Stop(2))];
        e.take(Msg::Go(player.number, old, 1.0, long_ago));
        assert_eq!(e.sources[0].waiting.len(), 1);
    }

    #[test]
    fn a_view_that_is_left_goes_quiet_and_the_device_is_let_go() {
        let (mut e, player, from) = engine();
        player.go(vec![], 0.5);
        e.take(from.recv().unwrap());
        for _ in 0..samples(FORGOTTEN) {
            e.next();
        }
        assert_eq!(e.sources[0].patience, 0);
        assert!(!e.is_idle());
        for _ in 0..samples(IDLE) + 2 {
            e.next();
        }
        assert!(e.is_idle());
        drop(player);
        e.take(from.recv().unwrap());
        assert!(e.sources.is_empty());
    }

    #[test]
    fn resampling_keeps_a_note() {
        let rate = 48_000;
        let mut r = Resampler::new(rate);
        let note = |n: usize, rate: u32| (n as f32 * 1000.0 * std::f32::consts::TAU / rate as f32).sin();
        let (mut n, mut out) = (0, Vec::new());
        while out.len() < 2000 {
            while r.wants() {
                r.put([note(n, RATE); 2]);
                n += 1;
            }
            out.push(r.get()[0]);
        }
        // the same note, later by what it reaches ahead (and the one just put)
        let late = (REACH + 1) as f32 * rate as f32 / RATE as f32;
        for (k, v) in out.iter().enumerate().skip(200) {
            let t = (k as f32 - late) / rate as f32;
            let want = (t * 1000.0 * std::f32::consts::TAU).sin();
            assert!((v - want).abs() < 0.01, "{k}: {v} {want}");
        }
        // as many samples as there are between them
        assert!((n as f32 - 2000.0 / 1.5).abs() < 2.0, "{n}");
    }

    #[test]
    fn one_channel_hears_both_sides_and_more_only_two() {
        let mut e = Engine::new(48_000);
        let mut out = vec![1.0f32; 7];
        e.fill(&mut out, 7);
        assert_eq!(out, [0.0; 7]);
        let mut out = vec![1i16; 3];
        e.fill(&mut out, 1);
        assert_eq!(out, [0; 3]);
    }
}
