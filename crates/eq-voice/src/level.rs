//! What all judgements about a signal have in common.

use realfft::num_complex::Complex32;

use crate::FRAME;

/// Bins from 100 Hz to 4 kHz, where the voice is strong.
pub(crate) const VOICE: std::ops::Range<usize> = 2..80;

/// Power of the voice band, 1 for full scale.
pub(crate) fn power(spectrum: &[Complex32]) -> f32 {
    const SCALE: f32 = 1.0 / (FRAME * FRAME) as f32;
    spectrum[VOICE].iter().map(|x| x.norm_sqr()).sum::<f32>() * SCALE
}

/// Sums of the power up to each bin, for the power of any range of them.
pub(crate) struct PowerSums(Vec<f32>);

impl PowerSums {
    pub(crate) fn new(bins: usize) -> Self {
        Self(vec![0.0; bins + 1])
    }

    pub(crate) fn fill(&mut self, spectrum: &[Complex32]) {
        assert_eq!(spectrum.len() + 1, self.0.len());
        for (f, x) in spectrum.iter().enumerate() {
            self.0[f + 1] = self.0[f] + x.norm_sqr();
        }
    }

    /// Never negative, although the difference of large sums is not exact.
    pub(crate) fn between(&self, from: usize, to: usize) -> f32 {
        (self.0[to] - self.0[from]).max(0.0)
    }
}

pub(crate) fn decibels(power: f32) -> f32 {
    10.0 * (power + 1e-12).log10()
}

/// Whether the signal is cut off at full scale. A single sample may just be loud.
pub(crate) fn is_clipped(frame: &[f32]) -> bool {
    frame.iter().filter(|x| x.abs() > 0.985).count() > 1
}
