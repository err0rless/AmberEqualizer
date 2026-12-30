//! The spectrum that is drawn behind the curve.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

/// Log-frequency spectrum with display ballistics.
pub struct Analyzer {
    sample_rate: f32,
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    ring: Vec<f32>,
    pos: usize,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    levels: Vec<f32>,
}

impl Analyzer {
    const SIZE: usize = 4096;
    pub const FLOOR_DB: f32 = -90.0;
    /// Music falls off by roughly this much, compensating gives a level display.
    const TILT_DB_PER_OCTAVE: f32 = 3.0;

    pub fn new(sample_rate: f32, points: usize) -> Self {
        let fft = RealFftPlanner::new().plan_fft_forward(Self::SIZE);
        let window = (0..Self::SIZE)
            .map(|i| {
                let x = std::f32::consts::TAU * i as f32 / Self::SIZE as f32;
                0.5 - 0.5 * x.cos()
            })
            .collect();
        Self {
            sample_rate,
            window,
            ring: vec![0.0; Self::SIZE],
            pos: 0,
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            levels: vec![Self::FLOOR_DB; points.max(2)],
            fft,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Frequency of display point `index`, logarithmic from 20 Hz to 20 kHz.
    pub fn frequency(&self, index: usize) -> f32 {
        20.0 * 1000f32.powf(index as f32 / (self.levels.len() - 1) as f32)
    }

    /// Smoothed levels in dBFS.
    pub fn levels(&self) -> &[f32] {
        &self.levels
    }

    /// Feeds interleaved stereo.
    pub fn push(&mut self, samples: &[f32]) {
        for frame in samples.chunks_exact(2) {
            // The levels are smoothed, they would never recover from an infinite one.
            let mut mono = [(frame[0] + frame[1]) * 0.5];
            crate::remove_invalid(&mut mono);
            [self.ring[self.pos]] = mono;
            self.pos = (self.pos + 1) % Self::SIZE;
        }
    }

    /// Recomputes the spectrum. `dt` is the time since the last call.
    pub fn update(&mut self, dt: f32) {
        let (newest, oldest) = self.ring.split_at(self.pos);
        let ordered = oldest.iter().chain(newest);
        for ((x, s), w) in self.input.iter_mut().zip(ordered).zip(&self.window) {
            *x = s * w;
        }
        self.fft
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .expect("buffer sizes come from the plan");

        // Hann window: coherent gain 0.5, single sided spectrum.
        let scale = 4.0 / Self::SIZE as f32;
        let bin_width = self.sample_rate / Self::SIZE as f32;
        let last_bin = self.output.len() - 1;
        let half_step = 1000f32.powf(0.5 / (self.levels.len() - 1) as f32);
        let attack = 1.0 - (-dt / 0.03).exp();
        let release = 1.0 - (-dt / 0.25).exp();

        for i in 0..self.levels.len() {
            let freq = self.frequency(i);
            let low = freq / half_step / bin_width;
            let high = freq * half_step / bin_width;
            let magnitude = |bin: usize| self.output[bin.min(last_bin)].norm();
            let peak = if high - low < 1.0 {
                // Fewer than one bin per point: interpolate.
                let x = freq / bin_width;
                let t = x.fract();
                magnitude(x as usize) * (1.0 - t) + magnitude(x as usize + 1) * t
            } else {
                (low.round() as usize..=high.round() as usize)
                    .map(magnitude)
                    .fold(0.0, f32::max)
            };
            let tilt = Self::TILT_DB_PER_OCTAVE * (freq / 1000.0).log2();
            let level = (crate::gain_to_db(peak * scale) + tilt).max(Self::FLOOR_DB);
            let speed = if level > self.levels[i] {
                attack
            } else {
                release
            };
            self.levels[i] += (level - self.levels[i]) * speed;
        }
    }

    /// True when the display has fully decayed.
    pub fn is_silent(&self) -> bool {
        self.levels.iter().all(|l| *l <= Self::FLOOR_DB + 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_tone_at_right_place_and_level() {
        let mut a = Analyzer::new(48_000.0, 200);
        let tone: Vec<f32> = (0..8192)
            .flat_map(|i| [(std::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin() * 0.1; 2])
            .collect();
        a.push(&tone);
        a.update(10.0);
        let (index, level) = a
            .levels()
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert!((a.frequency(index) / 1000.0).log2().abs() < 0.06);
        assert!((level + 20.0).abs() < 1.5, "{level}");
        a.push(&vec![0.0; 8192 * 2]);
        a.update(10.0);
        assert!(a.is_silent());
    }

    #[test]
    fn invalid_samples_do_not_stay() {
        for invalid in [f32::INFINITY, f32::NAN, f32::MAX] {
            let mut a = Analyzer::new(48_000.0, 200);
            a.push(&[invalid; 2]);
            for _ in 0..200 {
                a.push(&[0.0; 1600]);
                a.update(0.016);
                assert!(a.levels().iter().all(|l| l.is_finite()), "{invalid}");
            }
            assert!(a.is_silent(), "{invalid}");
        }
    }
}
