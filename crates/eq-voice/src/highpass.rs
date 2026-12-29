//! Removes rumble below the voice.
//!
//! The extractor takes rumble for a part of the voice. When it is louder or
//! quieter than during the enrolment, it no longer recognises the user.

use std::f64::consts::TAU;

/// Butterworth filter of fourth order at 16 kHz.
pub(crate) struct HighPass([Section; 2]);

struct Section {
    b: [f32; 3],
    a: [f32; 2],
    memory: [f32; 2],
}

impl HighPass {
    const CUTOFF: f64 = 80.0;

    pub(crate) fn new() -> Self {
        // The quality of the sections of a Butterworth filter.
        Self([0.541_196, 1.306_563].map(|q| {
            let (sin, cos) = (TAU * Self::CUTOFF / 16_000.0).sin_cos();
            let alpha = sin / (2.0 * q);
            let b = (1.0 + cos) / 2.0;
            Section {
                b: [b, -2.0 * b, b].map(|b| (b / (1.0 + alpha)) as f32),
                a: [-2.0 * cos, 1.0 - alpha].map(|a| (a / (1.0 + alpha)) as f32),
                memory: [0.0; 2],
            }
        }))
    }

    pub(crate) fn run(&mut self, samples: &mut [f32]) {
        for Section { b, a, memory } in &mut self.0 {
            for x in samples.iter_mut() {
                let y = b[0] * *x + memory[0];
                memory[0] = b[1] * *x - a[0] * y + memory[1];
                memory[1] = b[2] * *x - a[1] * y;
                *x = y;
            }
            // Numbers that fade out in silence get too small to be fast.
            for x in memory {
                if x.abs() < 1e-15 {
                    *x = 0.0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_rumble_and_keeps_the_voice() {
        let level_at = |hz: f32| {
            let angle = std::f32::consts::TAU * hz / 16_000.0;
            let mut x: Vec<f32> = (0..16_000).map(|i| (i as f32 * angle).sin()).collect();
            HighPass::new().run(&mut x);
            let power = x[8000..].iter().map(|x| x * x).sum::<f32>() / 8000.0;
            10.0 * (2.0 * power).log10()
        };
        assert!(level_at(20.0) < -45.0);
        assert!((level_at(80.0) + 3.0).abs() < 0.1);
        assert!(level_at(150.0) > -0.1);
        assert!(level_at(3000.0).abs() < 0.01);
    }
}
