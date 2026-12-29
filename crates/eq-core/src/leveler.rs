use crate::gain_to_db;

/// Raises quiet sounds while loud ones stay as they are.
///
/// Must be followed by a [`Limiter`](crate::Limiter), because the gain needs a
/// moment to fall when a loud sound starts.
pub struct Leveler {
    amount: f32,
    target: f32,
    smoothing: f32,
    attack: f32,
    release: f32,
    /// Mean square level.
    power: f32,
}

impl Leveler {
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
        let weight = |seconds: f32| 1.0 - (-1.0 / (seconds * sample_rate)).exp();
        let amount = amount.clamp(0.0, 1.0);
        Self {
            amount,
            target: amount,
            smoothing: weight(0.02),
            attack: weight(0.004),
            release: weight(0.18),
            power: 0.0,
        }
    }

    /// Zero switches the effect off, one is the strongest setting.
    pub fn set_amount(&mut self, amount: f32) {
        self.target = amount.clamp(0.0, 1.0);
    }

    /// Gain in dB for a steady level.
    pub fn gain_db(amount: f32, level_db: f32) -> f32 {
        let boost = Self::LOUD_DB - level_db.clamp(Self::KNEE_DB, Self::LOUD_DB);
        let audible = (level_db - Self::SILENCE_DB) / (Self::NOISE_DB - Self::SILENCE_DB);
        amount * Self::MAX_SLOPE * boost * audible.clamp(0.0, 1.0)
    }

    /// Processes interleaved stereo in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        if self.amount == 0.0 && self.target == 0.0 {
            return;
        }
        for frame in samples.chunks_exact_mut(2) {
            self.amount += (self.target - self.amount) * self.smoothing;
            if (self.amount - self.target).abs() < 1e-4 {
                self.amount = self.target;
            }
            let power = (frame[0] * frame[0]).max(frame[1] * frame[1]);
            let weight = if power > self.power {
                self.attack
            } else {
                self.release
            };
            self.power += (power - self.power) * weight;
            let level = gain_to_db(self.power.sqrt());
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
        assert_eq!(change(0.0, -40.0), 0.0);
        assert!(change(1.0, -40.0) > 13.0);
        assert!((change(0.5, -40.0) - change(1.0, -40.0) / 2.0).abs() < 1.0);
        assert!(change(1.0, -9.0).abs() < 0.5);
        assert!(change(1.0, -85.0).abs() < 0.5);
    }

    #[test]
    fn curve_is_monotonic() {
        // A louder input never comes out quieter.
        let output = |level: f32| level + Leveler::gain_db(1.0, level);
        for i in -900..0 {
            let level = i as f32 / 10.0;
            assert!(output(level + 0.1) >= output(level) - 1e-4, "{level}");
        }
    }
}
