//! Conversion from 48 to 16 kHz.

use std::f64::consts::PI;

/// Low-pass filter that keeps every third sample.
pub(crate) struct Decimator {
    taps: Vec<f32>,
    /// The end of the previous input, followed by the current one.
    history: Vec<f32>,
}

impl Decimator {
    pub(crate) const FACTOR: usize = 3;
    /// How much later the output is, in output samples.
    pub(crate) const DELAY: usize = 18;
    const TAPS: usize = 2 * Self::DELAY * Self::FACTOR + 1;

    pub(crate) fn new() -> Self {
        // Windowed sinc with 60 dB of rejection from 8.8 kHz on. What folds back
        // between 7.2 and 8 kHz is far below the voice there.
        const CUTOFF: f64 = 8.0 / 48.0;
        const BETA: f64 = 5.65;
        let middle = (Self::TAPS / 2) as f64;
        let taps: Vec<f64> = (0..Self::TAPS)
            .map(|i| {
                let x = i as f64 - middle;
                let sinc = if x == 0.0 {
                    2.0 * CUTOFF
                } else {
                    (2.0 * PI * CUTOFF * x).sin() / (PI * x)
                };
                sinc * bessel_i0(BETA * (1.0 - (x / middle).powi(2)).sqrt()) / bessel_i0(BETA)
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        Self {
            taps: taps.iter().map(|t| (t / sum) as f32).collect(),
            history: vec![0.0; Self::TAPS - 1],
        }
    }

    /// Appends one sample for every three of `input`.
    pub(crate) fn run(&mut self, input: &[f32], out: &mut Vec<f32>) {
        debug_assert_eq!(input.len() % Self::FACTOR, 0);
        self.history.extend_from_slice(input);
        // The first output belongs to the first input sample.
        let windows = self.history.windows(Self::TAPS).step_by(Self::FACTOR);
        out.extend(windows.map(|x| x.iter().zip(&self.taps).map(|(x, t)| x * t).sum::<f32>()));
        self.history.drain(..input.len());
    }
}

fn bessel_i0(x: f64) -> f64 {
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..50 {
        term *= (x / 2.0 / k as f64).powi(2);
        sum += term;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level_at(hz: f32) -> f32 {
        let tone = |i: usize, rate: f32| (std::f32::consts::TAU * hz * i as f32 / rate).sin();
        let x: Vec<f32> = (0..9600).map(|i| tone(i, 48_000.0)).collect();
        let mut out = Vec::new();
        let mut decimator = Decimator::new();
        x.chunks(480).for_each(|x| decimator.run(x, &mut out));
        assert_eq!(out.len(), 3200);
        if hz < 7000.0 {
            for (i, y) in out.iter().enumerate().skip(100) {
                assert!((y - tone(i - Decimator::DELAY, 16_000.0)).abs() < 0.01);
            }
        }
        let power = out[100..].iter().map(|x| x * x).sum::<f32>() / 3100.0;
        10.0 * (2.0 * power).log10()
    }

    #[test]
    fn keeps_speech_and_rejects_what_would_fold_back() {
        assert!(level_at(1000.0).abs() < 0.05);
        assert!(level_at(6900.0).abs() < 0.1);
        assert!(level_at(9000.0) < -55.0);
        assert!(level_at(15_000.0) < -55.0);
    }
}
