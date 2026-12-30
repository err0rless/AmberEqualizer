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

pub(crate) fn decibels(power: f32) -> f32 {
    10.0 * (power + 1e-12).log10()
}

/// Whether the signal is cut off at full scale. A single sample may just be loud.
pub(crate) fn is_clipped(frame: &[f32]) -> bool {
    frame.iter().filter(|x| x.abs() > 0.985).count() > 1
}
