//! Connects two devices whose clocks do not run at the same speed.

use std::f64::consts::PI;

const TAPS: usize = 48;
const PHASES: usize = 256;

/// Stereo FIFO that is read at a variable speed.
///
/// Capture and playback devices run from different clocks. Reading slightly
/// faster or slower keeps the FIFO level constant without audible artefacts.
pub struct Resampler {
    /// `PHASES + 1` filters of `taps` values each.
    kernel: Vec<f32>,
    taps: usize,
    fifo: Vec<[f32; 2]>,
    read: usize,
    phase: f64,
}

impl Default for Resampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Resampler {
    /// For speeds close to 1.
    pub fn new() -> Self {
        Self::for_speed(1.0)
    }

    /// For speeds around `speed`. When reading faster, everything that the
    /// lower output rate cannot carry is filtered out.
    pub fn for_speed(speed: f64) -> Self {
        let cutoff = 1.0 / speed.max(1.0);
        let taps = TAPS * speed.max(1.0).ceil() as usize;
        let half = taps as f64 / 2.0;
        let mut kernel = Vec::with_capacity((PHASES + 1) * taps);
        for p in 0..=PHASES {
            let offset = p as f64 / PHASES as f64;
            let filter: Vec<f64> = (0..taps)
                .map(|i| {
                    let x = i as f64 - (half - 1.0) - offset;
                    let angle = PI * x * cutoff;
                    let sinc = if angle.abs() < 1e-9 {
                        1.0
                    } else {
                        angle.sin() / angle
                    };
                    sinc * kaiser(x / half, 7.0)
                })
                .collect();
            let sum: f64 = filter.iter().sum();
            kernel.extend(filter.iter().map(|t| (t / sum) as f32));
        }
        let mut this = Self {
            kernel,
            taps,
            fifo: Vec::with_capacity(1 << 16),
            read: 0,
            phase: 0.0,
        };
        this.clear();
        this
    }

    /// Drops all audio. The history starts silent so playback fades in cleanly.
    pub fn clear(&mut self) {
        self.fifo.clear();
        self.fifo.resize(self.taps - 1, [0.0; 2]);
        self.read = 0;
        self.phase = 0.0;
    }

    /// Number of frames that can be read at speed 1.
    pub fn buffered(&self) -> usize {
        (self.fifo.len() + 1).saturating_sub(self.read + self.taps)
    }

    pub fn push(&mut self, samples: &[f32]) {
        if self.read > 8192 {
            let done = self.read.min(self.fifo.len());
            self.fifo.drain(..done);
            self.read -= done;
        }
        self.fifo
            .extend(samples.chunks_exact(2).map(|f| [f[0], f[1]]));
    }

    /// Fills `out` with interleaved stereo and returns the frames produced,
    /// which is less than requested when the FIFO runs dry.
    pub fn pull(&mut self, out: &mut [f32], speed: f64) -> usize {
        let mut frames = 0;
        for frame in out.chunks_exact_mut(2) {
            let Some(window) = self.fifo.get(self.read..self.read + self.taps) else {
                break;
            };
            let position = self.phase * PHASES as f64;
            let index = (position as usize).min(PHASES - 1);
            let t = (position - index as f64) as f32;
            let filters = &self.kernel[index * self.taps..(index + 2) * self.taps];
            let (a, b) = filters.split_at(self.taps);
            let mut acc = [0f32; 2];
            for ((x, a), b) in window.iter().zip(a).zip(b) {
                let k = a + (b - a) * t;
                acc[0] += x[0] * k;
                acc[1] += x[1] * k;
            }
            frame.copy_from_slice(&acc);
            self.phase += speed;
            let whole = self.phase.floor();
            self.read += whole as usize;
            self.phase -= whole;
            frames += 1;
        }
        // `read` may now point past the end. The next audio starts there, so
        // that the timing stays exact.
        frames
    }
}

fn kaiser(x: f64, beta: f64) -> f64 {
    if x.abs() >= 1.0 {
        return 0.0;
    }
    bessel_i0(beta * (1.0 - x * x).sqrt()) / bessel_i0(beta)
}

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    for k in 1..32 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
    }
    sum
}

/// Turns the FIFO level into a playback speed.
pub struct DriftController {
    target: f64,
    rate: f64,
    level: f64,
}

impl DriftController {
    /// Largest speed deviation, about 7 cents.
    const LIMIT: f64 = 0.004;
    /// Speed change per second of level error.
    const GAIN: f64 = 0.15;
    const AVERAGING_SECONDS: f64 = 0.7;

    pub fn new(sample_rate: f32, target_frames: usize) -> Self {
        Self {
            target: target_frames as f64,
            rate: sample_rate as f64,
            level: target_frames as f64,
        }
    }

    pub fn reset(&mut self) {
        self.level = self.target;
    }

    /// `level` is the current FIFO level, `elapsed` the frames since last call.
    pub fn speed(&mut self, level: usize, elapsed: usize) -> f64 {
        let weight = 1.0 - (-(elapsed as f64) / (self.rate * Self::AVERAGING_SECONDS)).exp();
        self.level += (level as f64 - self.level) * weight;
        let error_seconds = (self.level - self.target) / self.rate;
        1.0 + (error_seconds * Self::GAIN).clamp(-Self::LIMIT, Self::LIMIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn tone(freq: f64, frames: std::ops::Range<usize>) -> Vec<f32> {
        frames
            .flat_map(|i| [(TAU * freq * i as f64 / 48_000.0).sin() as f32 * 0.5; 2])
            .collect()
    }

    #[test]
    fn unit_speed_is_a_pure_delay() {
        let mut r = Resampler::new();
        let input = tone(1000.0, 0..2000);
        r.push(&input);
        assert_eq!(r.buffered(), 2000);
        let mut out = vec![0.0; 4000];
        assert_eq!(r.pull(&mut out, 1.0), 2000);
        assert_eq!(r.buffered(), 0);
        let d = TAPS / 2 * 2;
        for i in d..out.len() {
            assert!((out[i] - input[i - d]).abs() < 1e-5);
        }
    }

    #[test]
    fn varispeed_keeps_high_frequencies_clean() {
        let speed = 1.002;
        for freq in [1000.0, 12_000.0, 18_000.0] {
            let mut r = Resampler::new();
            r.push(&tone(freq, 0..30_000));
            let mut out = vec![0.0; 40_000];
            assert_eq!(r.pull(&mut out, speed), 20_000);
            // Least squares fit of the expected tone; the rest is error.
            let w = TAU * freq * speed / 48_000.0;
            let mono: Vec<f64> = out[2000..].chunks_exact(2).map(|f| f[0] as f64).collect();
            let n = mono.len() as f64;
            let (mut s, mut c) = (0.0, 0.0);
            for (i, x) in mono.iter().enumerate() {
                s += x * (w * i as f64).sin() * 2.0 / n;
                c += x * (w * i as f64).cos() * 2.0 / n;
            }
            let error = mono
                .iter()
                .enumerate()
                .map(|(i, x)| (x - s * (w * i as f64).sin() - c * (w * i as f64).cos()).powi(2))
                .sum::<f64>()
                / n;
            let amplitude = (s * s + c * c).sqrt();
            assert!((amplitude - 0.5).abs() < 0.01, "{freq}: {amplitude}");
            assert!(error.sqrt() < 5e-4, "{freq}: residual {}", error.sqrt());
        }
    }

    #[test]
    fn controller_holds_the_level_despite_drift() {
        for ppm in [-300.0, 300.0] {
            let mut r = Resampler::new();
            let mut ctl = DriftController::new(48_000.0, 960);
            r.push(&vec![0.0; 960 * 2]);
            let mut owed = 0.0;
            let mut out = vec![0.0; 960];
            for _ in 0..6000 {
                owed += 480.0 * (1.0 + ppm / 1e6);
                let frames = owed as usize;
                owed -= frames as f64;
                r.push(&vec![0.0; frames * 2]);
                let speed = ctl.speed(r.buffered(), 480);
                assert_eq!(r.pull(&mut out, speed), 480);
            }
            let level = r.buffered() as f64;
            assert!((300.0..1400.0).contains(&level), "{ppm} ppm: level {level}");
        }
    }
}
