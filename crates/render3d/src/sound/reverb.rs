//! The room the game's sounds echo in: the console library's "standard" reverb (two combs, two
//! all-pass filters and a low-pass on each side) and its delay, with the settings Melee uses.

/// Delays in samples at 32 kHz.
const COMBS: [usize; 2] = [1789, 1999];
const ALL_PASSES: [usize; 2] = [433, 149];
/// Seconds until an echo is 60 dB down.
const TIME: f32 = 1.88;
const BEFORE: usize = 64;
const DAMPING: f32 = 0.64;
const COLORATION: f32 = 0.5;

/// A line of samples that come out as many steps later as it is long.
#[derive(Clone, Debug)]
struct Line {
    buffer: Vec<f32>,
    at: usize,
    last: f32,
}

impl Line {
    fn new(length: usize) -> Line {
        Line {
            buffer: vec![0.0; length.max(1)],
            at: 0,
            last: 0.0,
        }
    }

    /// Put `v` in; what comes out is kept for the next step.
    fn push(&mut self, v: f32) {
        self.last = std::mem::replace(&mut self.buffer[self.at], v);
        self.at = (self.at + 1) % self.buffer.len();
    }

    fn all_pass(&mut self, v: f32) -> f32 {
        let last = self.last;
        let v = v + COLORATION * last;
        self.push(v);
        last - COLORATION * v
    }

    fn clear(&mut self) {
        self.buffer.fill(0.0);
        self.last = 0.0;
    }
}

/// One side of the room.
#[derive(Clone, Debug)]
struct Side {
    before: Line,
    combs: [(Line, f32); 2],
    all_passes: [Line; 2],
    low: f32,
}

impl Side {
    fn new() -> Side {
        let comb = |n: usize| (Line::new(n), 10f32.powf(-3.0 * n as f32 / (32_000.0 * TIME)));
        Side {
            before: Line::new(BEFORE),
            combs: COMBS.map(comb),
            all_passes: ALL_PASSES.map(Line::new),
            low: 0.0,
        }
    }

    fn step(&mut self, v: f32) -> f32 {
        self.before.push(v);
        let v = self.before.last;
        let mut sum = 0.0;
        for (line, back) in &mut self.combs {
            line.push(v + *back * line.last);
            sum += line.last;
        }
        let [first, second] = &mut self.all_passes;
        let kept = 1.0 - (0.05 + 0.8 * DAMPING);
        self.low = first.all_pass(sum) * 0.3 + kept * self.low;
        second.all_pass(self.low) * 0.6
    }

    fn clear(&mut self) {
        self.before.clear();
        self.combs.iter_mut().for_each(|c| c.0.clear());
        self.all_passes.iter_mut().for_each(Line::clear);
        self.low = 0.0;
    }
}

#[derive(Clone, Debug)]
pub struct Reverb {
    sides: [Side; 2],
}

impl Default for Reverb {
    fn default() -> Reverb {
        Reverb {
            sides: [Side::new(), Side::new()],
        }
    }
}

impl Reverb {
    pub fn step(&mut self, v: [f32; 2]) -> [f32; 2] {
        let [l, r] = &mut self.sides;
        [l.step(v[0]), r.step(v[1])]
    }

    pub fn clear(&mut self) {
        self.sides.iter_mut().for_each(Side::clear);
    }
}

/// The delay: each side comes back, quieter each time.
#[derive(Clone, Debug)]
pub struct Delay {
    sides: [Line; 2],
}

/// How long each side takes (whole blocks of 160 samples), what of it goes round again and what
/// comes out.
const DELAYS: [usize; 2] = [51 * 160, 61 * 160];
const FEEDBACK: f32 = 30.0 / 128.0;
const OUTPUT: f32 = 44.0 / 128.0;

impl Default for Delay {
    fn default() -> Delay {
        Delay {
            sides: DELAYS.map(Line::new),
        }
    }
}

impl Delay {
    pub fn step(&mut self, v: [f32; 2]) -> [f32; 2] {
        let mut out = [0.0; 2];
        for ((line, v), out) in self.sides.iter_mut().zip(v).zip(&mut out) {
            let old = line.buffer[line.at];
            line.push(v + old * FEEDBACK);
            *out = old * OUTPUT;
        }
        out
    }

    pub fn clear(&mut self) {
        self.sides.iter_mut().for_each(Line::clear);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_echoes_and_dies_away() {
        let mut r = Reverb::default();
        let out: Vec<f32> = (0..96_000)
            .map(|i| r.step([if i == 0 { 1.0 } else { 0.0 }, 0.0]))
            .map(|v| {
                assert_eq!(v[1], 0.0);
                v[0]
            })
            .collect();
        // nothing until the first comb's sound is back
        assert!(out[..1789].iter().all(|v| *v == 0.0));
        let energy = |a: usize, b: usize| out[a..b].iter().map(|v| v * v).sum::<f32>();
        let (early, late) = (energy(0, 16_000), energy(76_000, 92_000));
        assert!(early > 0.0 && late < early * 1e-3, "{early} {late}");
        r.clear();
        assert_eq!(r.step([0.0; 2]), [0.0; 2]);
    }

    #[test]
    fn the_delay_comes_back_on_each_side() {
        let mut d = Delay::default();
        let mut at = Vec::new();
        for i in 0..20_000 {
            let v = if i == 0 { 1.0 } else { 0.0 };
            let [l, r] = d.step([v, v]);
            if l != 0.0 {
                at.push((i, 'l', l));
            }
            if r != 0.0 {
                at.push((i, 'r', r));
            }
        }
        let places: Vec<_> = at.iter().map(|a| (a.0, a.1)).collect();
        assert_eq!(places, [(8160, 'l'), (9760, 'r'), (16_320, 'l'), (19_520, 'r')]);
        assert!((at[2].2 / at[0].2 - FEEDBACK).abs() < 1e-6);
    }
}
