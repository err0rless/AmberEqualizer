//! Boosting of quiet sounds.

use crate::envelope::Envelope;
use crate::gain_to_db;

/// Raises quiet sounds while loud ones stay as they are.
///
/// The gain falls shortly before a loud sound starts, or a shot would begin with a
/// click. A [`Limiter`](crate::Limiter) has to follow, because the very first peak may
/// still be raised a little.
pub struct Leveler {
    amount: f32,
    target: f32,
    smoothing: f32,
    envelope: Envelope,
    /// What is still to come out.
    delay: Vec<[f32; 2]>,
    pos: usize,
}

impl Leveler {
    const LOOKAHEAD_SECONDS: f32 = 0.0015;
    /// Share of the level difference that is removed at full amount.
    const MAX_SLOPE: f32 = 0.6;
    /// Sounds below are not raised any further...
    const KNEE_DB: f32 = -40.0;
    /// ...and noise below this level is raised less and less, down to zero.
    const NOISE_DB: f32 = -60.0;
    const SILENCE_DB: f32 = -78.0;
    /// RMS level of loud passages, which keep their loudness.
    const LOUD_DB: f32 = -12.0;

    pub fn new(sample_rate: f32, amount: f32) -> Self {
        let amount = amount.clamp(0.0, 1.0);
        Self {
            amount,
            target: amount,
            smoothing: crate::weight(0.02 * sample_rate),
            envelope: Envelope::new(sample_rate, 0.0015, 0.18),
            delay: vec![[0.0; 2]; ((sample_rate * Self::LOOKAHEAD_SECONDS) as usize).max(1)],
            pos: 0,
        }
    }

    /// Added delay in frames, also while the effect is off.
    pub fn latency(&self) -> usize {
        self.delay.len()
    }

    /// Zero switches the effect off, one is the strongest setting.
    pub fn set_amount(&mut self, amount: f32) {
        self.target = amount.clamp(0.0, 1.0);
    }

    /// Gain in dB for a steady level.
    pub(crate) fn gain_db(amount: f32, level_db: f32) -> f32 {
        let boost = Self::LOUD_DB - level_db.clamp(Self::KNEE_DB, Self::LOUD_DB);
        let audible = (level_db - Self::SILENCE_DB) / (Self::NOISE_DB - Self::SILENCE_DB);
        amount * Self::MAX_SLOPE * boost * audible.clamp(0.0, 1.0)
    }

    /// How much a sound was raised that has this level afterwards.
    pub(crate) fn raised_db(amount: f32, output_db: f32) -> f32 {
        // The output rises with the input, so halving finds it.
        let (mut low, mut high) = (output_db - 30.0, output_db);
        for _ in 0..12 {
            let middle = (low + high) / 2.0;
            if middle + Self::gain_db(amount, middle) < output_db {
                low = middle;
            } else {
                high = middle;
            }
        }
        output_db - high
    }

    /// Processes interleaved stereo in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        self.process_linked(samples, 0.0);
    }

    /// Mean square level after the last block.
    pub fn power(&self) -> f32 {
        self.envelope.power()
    }

    /// Like `process` for a part of the channels. `others` is the highest
    /// [`power`](Self::power) of the other parts, which keeps their balance.
    pub fn process_linked(&mut self, samples: &mut [f32], others: f32) {
        let is_off = self.amount == 0.0 && self.target == 0.0;
        for frame in samples.chunks_exact_mut(2) {
            let now = [frame[0], frame[1]];
            frame.copy_from_slice(&std::mem::replace(&mut self.delay[self.pos], now));
            self.pos = (self.pos + 1) % self.delay.len();
            if is_off {
                continue;
            }
            self.amount += (self.target - self.amount) * self.smoothing;
            if (self.amount - self.target).abs() < 1e-4 {
                self.amount = self.target;
            }
            self.envelope.push((now[0] * now[0]).max(now[1] * now[1]));
            let level = gain_to_db(self.power().max(others).sqrt());
            let gain = crate::db_to_gain(Self::gain_db(self.amount, level));
            frame[0] *= gain;
            frame[1] *= gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steady level change for a tone with the given RMS level.
    fn change(amount: f32, level_db: f32) -> f32 {
        let amplitude = crate::db_to_gain(level_db + 3.01);
        let mut audio: Vec<f32> = (0..48_000)
            .flat_map(|i| [(i as f32 * 0.13).sin() * amplitude; 2])
            .collect();
        let rms = |a: &[f32]| (a.iter().map(|x| x * x).sum::<f32>() / a.len() as f32).sqrt();
        let before = rms(&audio[48_000..]);
        Leveler::new(48_000.0, amount).process(&mut audio);
        gain_to_db(rms(&audio[48_000..]) / before)
    }

    #[test]
    fn quiet_rises_loud_stays_and_noise_is_left_alone() {
        assert!(change(0.0, -40.0).abs() < 0.01);
        assert!(change(1.0, -40.0) > 13.0);
        assert!((change(0.5, -40.0) - change(1.0, -40.0) / 2.0).abs() < 1.0);
        assert!(change(1.0, -9.0).abs() < 0.5);
        assert!(change(1.0, -85.0).abs() < 0.5);
    }

    #[test]
    fn a_shot_does_not_start_with_a_click() {
        let mut leveler = Leveler::new(48_000.0, 1.0);
        let input: Vec<f32> = (0..48_000)
            .flat_map(|i| {
                let level = if i < 24_000 { 0.005 } else { 0.4 };
                [(i as f32 * 0.4).sin() * level; 2]
            })
            .collect();
        let mut output = input.clone();
        leveler.process(&mut output);
        let peak = |audio: &[f32]| audio.iter().fold(0f32, |p, x| p.max(x.abs()));
        let change = |from: usize, frames: usize| {
            let before = peak(&input[2 * from..][..2 * frames]);
            let after = peak(&output[2 * (from + leveler.latency())..][..2 * frames]);
            gain_to_db(after / before)
        };
        assert!(change(23_000, 500) > 12.0);
        // Hardly more than what stays for the rest of the sound.
        assert!(change(24_000, 48) < change(40_000, 48) + 3.0);
    }

    #[test]
    fn recovers_from_invalid_samples() {
        for bad in [f32::NAN, f32::INFINITY, 1e30] {
            let mut leveler = Leveler::new(48_000.0, 1.0);
            leveler.process(&mut [bad; 2]);
            let mut audio = vec![0.01; 96_000];
            leveler.process(&mut audio);
            assert!(audio[95_999] > 0.02, "{bad}");
        }
    }

    #[test]
    fn curve_is_monotonic() {
        // A louder input never comes out quieter.
        let output = |level: f32| level + Leveler::gain_db(1.0, level);
        for i in -900..0 {
            let level = i as f32 / 10.0;
            assert!(output(level + 0.1) >= output(level) - 1e-4, "{level}");
            let raised = Leveler::raised_db(1.0, output(level));
            assert!(
                (raised - Leveler::gain_db(1.0, level)).abs() < 0.1,
                "{level}"
            );
        }
    }

    #[test]
    fn linked_parts_keep_their_balance() {
        let tone = |gain: f32| -> Vec<f32> {
            (0..96_000)
                .map(|i| ((i / 2) as f32 * 0.1).sin() * gain)
                .collect()
        };
        let (mut front, mut rear) = (tone(0.2), tone(0.02));
        let mut levelers = [Leveler::new(48_000.0, 1.0), Leveler::new(48_000.0, 1.0)];
        for (a, b) in front.chunks_mut(960).zip(rear.chunks_mut(960)) {
            let powers = [levelers[0].power(), levelers[1].power()];
            levelers[0].process_linked(a, powers[1]);
            levelers[1].process_linked(b, levelers[0].power());
        }
        let peak = |audio: &[f32]| audio[80_000..].iter().fold(0f32, |p, x| p.max(x.abs()));
        let ratio = peak(&front) / peak(&rear);
        assert!((ratio - 10.0).abs() < 1.0, "{ratio}");
    }
}
