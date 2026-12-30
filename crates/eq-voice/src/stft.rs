//! Conversion between overlapping frames and spectra.

use std::{f32::consts::PI, sync::Arc};

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex, num_complex::Complex32};

use crate::{FRAME, NARROW_FRAME};

/// Windowed Fourier transforms of one size.
pub(crate) struct Stft {
    window: Vec<f32>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    buffer: Vec<f32>,
    spectrum: Vec<Complex32>,
    scratch: Vec<Complex32>,
}

impl Stft {
    pub(crate) fn new(window: Vec<f32>) -> Self {
        let mut planner = RealFftPlanner::new();
        let forward = planner.plan_fft_forward(window.len());
        let inverse = planner.plan_fft_inverse(window.len());
        let scratch = forward.get_scratch_len().max(inverse.get_scratch_len());
        Self {
            buffer: vec![0.0; window.len()],
            spectrum: forward.make_output_vec(),
            scratch: vec![Complex32::ZERO; scratch],
            window,
            forward,
            inverse,
        }
    }

    pub(crate) fn window(&self) -> &[f32] {
        &self.window
    }

    /// Spectrum of `x` under the window.
    pub(crate) fn analyze(&mut self, x: &[f32], out: &mut [Complex32]) {
        for ((y, x), w) in self.buffer.iter_mut().zip(x).zip(&self.window) {
            *y = x * w;
        }
        let n = self.forward.get_scratch_len();
        self.forward
            .process_with_scratch(&mut self.buffer, out, &mut self.scratch[..n])
            .expect("the sizes match");
    }

    /// Adds the signal of a spectrum to `out`, again under the window.
    pub(crate) fn synthesize(&mut self, spectrum: &[Complex32], out: &mut [f32]) {
        self.spectrum.copy_from_slice(spectrum);
        // These two are real by definition, the transform insists on it.
        let last = self.spectrum.len() - 1;
        self.spectrum[0].im = 0.0;
        self.spectrum[last].im = 0.0;
        let n = self.inverse.get_scratch_len();
        self.inverse
            .process_with_scratch(&mut self.spectrum, &mut self.buffer, &mut self.scratch[..n])
            .expect("the sizes match");
        let scale = 1.0 / self.window.len() as f32;
        for ((y, x), w) in out.iter_mut().zip(&self.buffer).zip(&self.window) {
            *y += x * w * scale;
        }
    }
}

/// Turns a signal into the spectra of frames that overlap by half.
pub(crate) struct Analyzer {
    stft: Stft,
    /// The newest two hops of the signal.
    signal: Vec<f32>,
    spectrum: Vec<Complex32>,
}

impl Analyzer {
    pub(crate) fn new(hop: usize) -> Self {
        Self {
            stft: Stft::new(vorbis(2 * hop)),
            signal: vec![0.0; 2 * hop],
            spectrum: vec![Complex32::ZERO; hop + 1],
        }
    }

    /// Takes the next hop.
    pub(crate) fn run(&mut self, x: &[f32]) -> &[Complex32] {
        self.signal.copy_within(x.len().., 0);
        let start = self.signal.len() - x.len();
        self.signal[start..].copy_from_slice(x);
        self.stft.analyze(&self.signal, &mut self.spectrum);
        &self.spectrum
    }
}

/// Turns the spectra of an `Analyzer` back into a signal, one hop later.
pub(crate) struct Synthesizer {
    stft: Stft,
    /// The finished hop and the one that still lacks its second half.
    signal: Vec<f32>,
}

impl Synthesizer {
    pub(crate) fn new(hop: usize) -> Self {
        Self {
            stft: Stft::new(vorbis(2 * hop)),
            signal: vec![0.0; 2 * hop],
        }
    }

    pub(crate) fn run(&mut self, spectrum: &[Complex32]) -> &[f32] {
        let hop = self.signal.len() / 2;
        self.signal.copy_within(hop.., 0);
        self.signal[hop..].fill(0.0);
        self.stft.synthesize(spectrum, &mut self.signal);
        &self.signal[..hop]
    }
}

/// Turns full band spectra into the signal at 16 kHz.
pub(crate) struct Narrow {
    synthesizer: Synthesizer,
    scaled: Vec<Complex32>,
}

impl Narrow {
    pub(crate) fn new() -> Self {
        Self {
            synthesizer: Synthesizer::new(NARROW_FRAME),
            scaled: vec![Complex32::ZERO; NARROW_FRAME + 1],
        }
    }

    pub(crate) fn run(&mut self, spectrum: &[Complex32]) -> &[f32] {
        const SCALE: f32 = NARROW_FRAME as f32 / FRAME as f32;
        for (y, x) in self.scaled.iter_mut().zip(spectrum) {
            *y = x * SCALE;
        }
        self.synthesizer.run(&self.scaled)
    }
}

/// Window whose square adds up to one at half overlap.
pub(crate) fn vorbis(n: usize) -> Vec<f32> {
    let sine = |i: usize| (PI * (i as f32 + 0.5) / n as f32).sin();
    (0..n).map(|i| (PI / 2.0 * sine(i).powi(2)).sin()).collect()
}

pub(crate) fn hann(n: usize) -> Vec<f32> {
    let angle = |i: usize| 2.0 * PI * i as f32 / n as f32;
    (0..n).map(|i| 0.5 - 0.5 * angle(i).cos()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_frames_add_up_to_the_input() {
        let x: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.07).sin()).collect();
        let (mut there, mut back) = (Analyzer::new(480), Synthesizer::new(480));
        let y: Vec<f32> = x
            .chunks(480)
            .flat_map(|x| back.run(there.run(x)).to_vec())
            .collect();
        assert!(y[..480].iter().all(|y| y.abs() < 1e-6));
        for i in 480..x.len() {
            assert!((x[i - 480] - y[i]).abs() < 1e-6);
        }
    }
}
