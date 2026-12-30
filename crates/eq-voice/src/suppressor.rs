//! Noise suppression by two networks of different size.
//!
//! The large one leaves less noise and damages the voice less, but it sometimes
//! drops a distant voice in a reverberant room that the small one keeps. So the
//! output follows the large network wherever it lets about as much through as the
//! small one, and the small network where the large one falls behind.

use realfft::num_complex::Complex32;

use crate::{denoiser::Denoiser, level::PowerSums, models};

pub(crate) struct Suppressor {
    small: Denoiser,
    large: Denoiser,
    fallback: Vec<Complex32>,
    /// Of the large and of the small network.
    sums: [PowerSums; 2],
}

impl Suppressor {
    pub(crate) const BINS: usize = Denoiser::BINS;
    /// The output belongs to the input from this many frames ago.
    pub(crate) const LOOKAHEAD: usize = Denoiser::LOOKAHEAD;

    pub(crate) fn new() -> Self {
        Self {
            small: Denoiser::new(models::DENOISER_SMALL),
            large: Denoiser::new(models::DENOISER_LARGE),
            fallback: vec![Complex32::ZERO; Self::BINS],
            sums: std::array::from_fn(|_| PowerSums::new(Self::BINS)),
        }
    }

    /// Goes on after a gap, see [`Denoiser::resume`].
    pub(crate) fn resume(&mut self, before: [&[Complex32]; Self::LOOKAHEAD]) {
        self.large.resume(before);
        self.small.resume(before);
    }

    /// Takes the newest spectrum and writes the cleaned one from `LOOKAHEAD`
    /// frames ago.
    pub(crate) fn run(&mut self, spectrum: &[Complex32], clean: &mut [Complex32]) {
        self.large.run(spectrum, clean);
        self.small.run(spectrum, &mut self.fallback);
        for (sums, x) in self.sums.iter_mut().zip([&*clean, &self.fallback]) {
            sums.fill(x);
        }
        for (f, (y, x)) in clean.iter_mut().zip(&self.fallback).enumerate() {
            let share = share(&self.sums, f);
            *y = *y * share + x * (1.0 - share);
        }
    }
}

/// How far to trust the large network around bin `f`.
fn share(sums: &[PowerSums; 2], f: usize) -> f32 {
    // 3 and 9 dB below the small network.
    const FULL: f32 = 0.7;
    const NONE: f32 = 0.35;
    let width = (f * 3 / 25).max(2);
    let (from, to) = (
        f.saturating_sub(width),
        (f + width + 1).min(Suppressor::BINS),
    );
    let [large, small] = sums.each_ref().map(|sums| sums.between(from, to) + 1e-9);
    (((large / small).sqrt() - NONE) / (FULL - NONE)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_only_where_the_large_network_drops_the_voice() {
        let sums = |level: f32| {
            let mut sums = PowerSums::new(Suppressor::BINS);
            sums.fill(&[Complex32::new(level.sqrt(), 0.0); Suppressor::BINS]);
            sums
        };
        assert_eq!(share(&[sums(1.0), sums(1.0)], 100), 1.0);
        assert_eq!(share(&[sums(4.0), sums(1.0)], 100), 1.0);
        assert_eq!(share(&[sums(0.01), sums(1.0)], 100), 0.0);
        // Silence in both.
        assert_eq!(share(&[sums(0.0), sums(0.0)], 0), 1.0);
    }
}
