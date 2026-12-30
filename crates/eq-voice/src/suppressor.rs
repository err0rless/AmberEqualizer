//! Noise suppression by two networks of different size.
//!
//! The large one leaves less noise and damages the voice less, but it sometimes
//! drops a distant voice in a reverberant room that the small one keeps. So the
//! output follows the large network wherever it lets about as much through as the
//! small one, and the small network where the large one falls behind.
//!
//! To save time the small one can work alone.

use realfft::num_complex::Complex32;

use crate::{denoiser::Denoiser, level::PowerSums, models};

pub(crate) struct Suppressor {
    small: Denoiser,
    large: Denoiser,
    fallback: Vec<Complex32>,
    /// Whether the small network should work alone.
    light: bool,
    /// Weight of the large network, 0 while it rests.
    weight: f32,
    /// Of the large and of the small network.
    sums: [PowerSums; 2],
}

impl Suppressor {
    pub(crate) const BINS: usize = Denoiser::BINS;
    /// The output belongs to the input from this many frames ago.
    pub(crate) const LOOKAHEAD: usize = Denoiser::LOOKAHEAD;

    pub(crate) fn new(light: bool) -> Self {
        Self {
            small: Denoiser::new(models::DENOISER_SMALL),
            large: Denoiser::new(models::DENOISER_LARGE),
            fallback: vec![Complex32::ZERO; Self::BINS],
            light,
            weight: if light { 0.0 } else { 1.0 },
            sums: std::array::from_fn(|_| PowerSums::new(Self::BINS)),
        }
    }

    /// Changes to the small network alone or back, without a click.
    pub(crate) fn set_light(&mut self, light: bool) {
        self.light = light;
    }

    /// Goes on after a gap, see [`Denoiser::resume`].
    pub(crate) fn resume(&mut self, before: [&[Complex32]; Self::LOOKAHEAD]) {
        self.large.resume(before);
        self.small.resume(before);
    }

    /// Takes the newest spectrum and writes the cleaned one from `LOOKAHEAD`
    /// frames ago.
    pub(crate) fn run(&mut self, spectrum: &[Complex32], clean: &mut [Complex32]) {
        // The large network knows nothing of what came while it rested, so it gets
        // a second to listen before it counts in full.
        const LEAVE: f32 = 0.1;
        const RETURN: f32 = 0.01;
        if self.light {
            self.weight = (self.weight - LEAVE).max(0.0);
            if self.weight == 0.0 {
                return self.small.run(spectrum, clean);
            }
        } else if self.weight < 1.0 {
            if self.weight == 0.0 {
                self.large.resume(self.small.before());
            }
            self.weight = (self.weight + RETURN).min(1.0);
        }
        self.large.run(spectrum, clean);
        self.small.run(spectrum, &mut self.fallback);
        for (sums, x) in self.sums.iter_mut().zip([&*clean, &self.fallback]) {
            sums.fill(x);
        }
        for (f, (y, x)) in clean.iter_mut().zip(&self.fallback).enumerate() {
            let share = share(&self.sums, f) * self.weight;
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
    use crate::{
        FRAME,
        signals::{noise, voice},
        stft::Analyzer,
    };

    #[test]
    fn the_small_network_works_alone_and_the_large_one_comes_back() {
        let signal: Vec<f32> = voice(8.0, 48_000.0)
            .iter()
            .zip(noise(8 * 48_000))
            .map(|(x, noise)| x * 0.4 + noise)
            .collect();
        let mut analyzer = Analyzer::new(FRAME);
        let mut small = Denoiser::new(models::DENOISER_SMALL);
        let [mut full, mut changing] = [Suppressor::new(false), Suppressor::new(false)];
        let mut light = Suppressor::new(true);
        let mut differs = 0.0;
        for (i, frame) in signal.chunks_exact(FRAME).enumerate() {
            let spectrum = analyzer.run(frame);
            changing.set_light((100..300).contains(&i));
            let [mut a, mut b, mut c, mut d] =
                [(); 4].map(|_| vec![Complex32::ZERO; Suppressor::BINS]);
            small.run(spectrum, &mut a);
            full.run(spectrum, &mut b);
            changing.run(spectrum, &mut c);
            light.run(spectrum, &mut d);
            assert_eq!(a, d, "{i}");
            match i {
                0..100 => assert_eq!(b, c, "{i}"),
                // It takes a moment to change over.
                112..300 => assert_eq!(a, c, "{i}"),
                500.. => {
                    let power = |x: &[Complex32]| x.iter().map(|x| x.norm_sqr()).sum::<f32>();
                    let difference: Vec<_> = b.iter().zip(&c).map(|(b, c)| b - c).collect();
                    differs += power(&difference) / (power(&b) + 1e-3) / 300.0;
                }
                _ => {}
            }
        }
        assert!(differs < 0.01, "{differs}");
    }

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
