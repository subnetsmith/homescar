//! Changes the sample rate with a windowed sinc filter. It keeps its state between calls, so two songs
//! of the same rate run through it as one unbroken piece of audio (that is what makes gapless gapless).

pub type Frame = [f32; 2];

/// Zero crossings of the sinc on each side: 48 keeps everything up to 20 kHz flat for 44.1 -> 48 kHz.
const CROSSINGS: f64 = 48.0;
const KAISER_BETA: f64 = 9.0;

pub struct Resampler {
    up: usize,
    down: usize,
    taps: usize,
    table: Vec<f32>,
    buf: Vec<Frame>,
    phase: usize,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let g = gcd(from, to);
        let (up, down) = ((to / g) as usize, (from / g) as usize);
        let ratio = (to as f64 / from as f64).min(1.0);
        let cutoff = ratio * 0.97;
        let half = (CROSSINGS / ratio).ceil() as usize;
        let taps = half * 2;
        let mut table = Vec::with_capacity(up * taps);
        for p in 0..up {
            let frac = p as f64 / up as f64;
            let row: Vec<f64> = (0..taps)
                .map(|k| {
                    let x = k as f64 - (half - 1) as f64 - frac;
                    sinc(cutoff * x) * kaiser(x / half as f64)
                })
                .collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|v| (v / sum) as f32));
        }
        // silence before the first sample, so output 0 lines up with input 0
        Self { up, down, taps, table, buf: vec![[0.0; 2]; half - 1], phase: 0 }
    }

    pub fn process(&mut self, input: &[Frame], out: &mut Vec<Frame>) {
        if self.up == self.down {
            out.extend_from_slice(input);
            return;
        }
        self.buf.extend_from_slice(input);
        let mut at = 0;
        while at + self.taps <= self.buf.len() {
            let row = &self.table[self.phase * self.taps..][..self.taps];
            let (mut l, mut r) = (0.0, 0.0);
            for (h, f) in row.iter().zip(&self.buf[at..]) {
                l += h * f[0];
                r += h * f[1];
            }
            out.push([l, r]);
            self.phase += self.down;
            at += self.phase / self.up;
            self.phase %= self.up;
        }
        self.buf.drain(..at.min(self.buf.len()));
    }

    /// The tail still inside the filter, for when nothing follows.
    pub fn flush(&mut self, out: &mut Vec<Frame>) {
        if self.up == self.down {
            return;
        }
        let silence = vec![[0.0; 2]; self.taps / 2];
        self.process(&silence, out);
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn sinc(x: f64) -> f64 {
    let y = x * std::f64::consts::PI;
    if y.abs() < 1e-9 { 1.0 } else { y.sin() / y }
}

fn kaiser(x: f64) -> f64 {
    if x.abs() > 1.0 { 0.0 } else { bessel(KAISER_BETA * (1.0 - x * x).sqrt()) / bessel(KAISER_BETA) }
}

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / 2.0 / k as f64).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f64, rate: u32, n: usize) -> Vec<Frame> {
        (0..n).map(|i| [(i as f64 * hz * std::f64::consts::TAU / rate as f64).sin() as f32 * 0.5; 2]).collect()
    }

    /// A resampled sine is the same sine, to better than 16 bits, over the range people hear.
    #[test]
    fn stays_clean() {
        for (from, to) in [(44100, 48000), (96000, 48000), (48000, 44100), (44100, 192000)] {
            for hz in [100.0, 1000.0, 10000.0, 18000.0] {
                let mut out = vec![];
                let mut r = Resampler::new(from, to);
                for chunk in sine(hz, from, from as usize / 4).chunks(1152) {
                    r.process(chunk, &mut out);
                }
                let want = sine(hz, to, out.len());
                let worst = (2000..out.len() - 2000).map(|i| (out[i][0] - want[i][0]).abs()).fold(0.0, f32::max);
                assert!(worst < 2e-5, "{from}->{to} {hz} Hz: off by {worst}");
            }
        }
    }

    #[test]
    fn keeps_the_length() {
        let mut out = vec![];
        let mut r = Resampler::new(44100, 48000);
        r.process(&sine(440.0, 44100, 44100), &mut out);
        r.flush(&mut out);
        assert!((out.len() as i64 - 48000).abs() <= 2, "{}", out.len());
    }
}
