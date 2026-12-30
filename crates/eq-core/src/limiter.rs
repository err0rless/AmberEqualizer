//! The last step of the output: nothing gets louder than full scale.

use std::collections::VecDeque;

/// Stereo linked look-ahead peak limiter.
///
/// The gain is the moving average of a sliding minimum over the look-ahead
/// window, which guarantees that no sample exceeds the ceiling.
pub struct Limiter {
    ceiling: f32,
    release: f64,
    len: usize,
    pos: usize,
    clock: u64,
    delay: Vec<[f32; 2]>,
    history: Vec<f64>,
    sum: f64,
    envelope: f64,
    /// Increasing `(time, gain)` candidates for the sliding minimum.
    minima: VecDeque<(u64, f64)>,
}

impl Limiter {
    /// Leaves room for what happens between the samples.
    const CEILING_DB: f32 = -0.3;
    const LOOKAHEAD_SECONDS: f32 = 0.0015;
    const RELEASE_SECONDS: f64 = 0.08;

    pub fn new(sample_rate: f32) -> Self {
        let len = ((sample_rate * Self::LOOKAHEAD_SECONDS) as usize).max(1);
        Self {
            ceiling: crate::db_to_gain(Self::CEILING_DB),
            release: 1.0 - (-1.0 / (Self::RELEASE_SECONDS * sample_rate as f64)).exp(),
            len,
            pos: 0,
            clock: 0,
            delay: vec![[0.0; 2]; len],
            history: vec![1.0; len],
            sum: len as f64,
            envelope: 1.0,
            minima: VecDeque::with_capacity(len + 1),
        }
    }

    /// Added delay in frames.
    pub fn latency(&self) -> usize {
        self.len - 1
    }

    /// Processes interleaved stereo and returns the lowest gain applied.
    pub fn process(&mut self, samples: &mut [f32]) -> f32 {
        let mut lowest = 1f64;
        for frame in samples.chunks_exact_mut(2) {
            let peak = frame[0].abs().max(frame[1].abs());
            let wanted = if peak > self.ceiling {
                (self.ceiling / peak) as f64
            } else {
                1.0
            };

            while self.minima.back().is_some_and(|&(_, g)| g >= wanted) {
                self.minima.pop_back();
            }
            self.minima.push_back((self.clock, wanted));
            if self.minima[0].0 + self.len as u64 <= self.clock {
                self.minima.pop_front();
            }
            self.clock += 1;
            let held = self.minima[0].1;
            self.envelope = if held < self.envelope {
                held
            } else {
                self.envelope + (held - self.envelope) * self.release
            };

            self.delay[self.pos] = [frame[0], frame[1]];
            self.sum += self.envelope - self.history[self.pos];
            self.history[self.pos] = self.envelope;
            self.pos += 1;
            if self.pos == self.len {
                self.pos = 0;
                // Drop the rounding error of the running sum.
                self.sum = self.history.iter().sum();
            }

            let gain = self.sum / self.len as f64;
            lowest = lowest.min(gain);
            let delayed = self.delay[self.pos];
            for (out, x) in frame.iter_mut().zip(delayed) {
                *out = (x * gain as f32).clamp(-self.ceiling, self.ceiling);
            }
        }
        lowest as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_audio_is_only_delayed() {
        let mut l = Limiter::new(48_000.0);
        let input: Vec<f32> = (0..4000).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        let mut out = input.clone();
        assert!(l.process(&mut out) > 0.999_999);
        let d = l.latency() * 2;
        for i in d..out.len() {
            assert!((out[i] - input[i - d]).abs() < 1e-5);
        }
    }

    #[test]
    fn loud_audio_stays_below_the_ceiling_without_hard_clipping() {
        let mut l = Limiter::new(48_000.0);
        let input: Vec<f32> = (0..48_000)
            .flat_map(|i| {
                let amp = if i % 9000 > 6000 { 4.0 } else { 0.3 };
                let x = (i as f32 * 0.07).sin() * amp;
                [x, -x * 0.5]
            })
            .collect();
        let mut out = input.clone();
        l.process(&mut out);
        let ceiling = crate::db_to_gain(-0.3);
        assert!(out.iter().all(|x| x.abs() <= ceiling));
        // Channels stay linked: the ratio is preserved, so nothing was clipped.
        for f in out.chunks_exact(2) {
            assert!((f[0] * 0.5 + f[1]).abs() < 1e-4);
        }
    }
}
