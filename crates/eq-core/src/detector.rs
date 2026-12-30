//! Measures how loud the sound around a band is.

use crate::biquad::Delay;
use crate::{Band, Coeffs, FilterKind, Leveler, Profile, gain_to_db};

/// Level of the part of the sound that a band works on.
#[derive(Clone, Copy)]
pub(crate) struct Detector {
    /// The band whose part it is.
    band: Band,
    filter: Coeffs,
    delay: [Delay; 2],
    attack: f32,
    release: f32,
    /// Mean square of the louder channel.
    power: f32,
}

impl Detector {
    const ATTACK_SECONDS: f32 = 0.003;
    const RELEASE_SECONDS: f32 = 0.07;

    pub(crate) fn new(sample_rate: f32) -> Self {
        let weight = |seconds: f32| 1.0 - (-1.0 / (seconds * sample_rate)).exp();
        Self {
            band: Band::peak(0.0, 0.0, 0.0),
            filter: Coeffs::IDENTITY,
            delay: [Delay::default(); 2],
            attack: weight(Self::ATTACK_SECONDS),
            release: weight(Self::RELEASE_SECONDS),
            power: 0.0,
        }
    }

    /// The filter whose output is measured. For a peak it is what a notch removes.
    fn filter_for(band: &Band) -> Band {
        let (kind, q) = match band.kind {
            FilterKind::LowShelf => (FilterKind::LowPass, Band::SHELF_Q),
            FilterKind::HighShelf => (FilterKind::HighPass, Band::SHELF_Q),
            // A narrow part alone would say little about a sound.
            _ => (FilterKind::Notch, band.q.min(2.0)),
        };
        Band::new(kind, band.freq, 0.0, q)
    }

    /// Follows a band to another place.
    pub(crate) fn aim(&mut self, band: &Band, sample_rate: f32) {
        let filter = Self::filter_for(band);
        if filter != self.band {
            self.band = filter;
            self.filter = Coeffs::new(&filter, sample_rate);
        }
    }

    /// Listens to interleaved stereo.
    pub(crate) fn listen(&mut self, samples: &[f32]) {
        let is_rest = self.band.kind == FilterKind::Notch;
        for frame in samples.chunks_exact(2) {
            let mut power = 0f32;
            for (x, delay) in frame.iter().zip(&mut self.delay) {
                let x = *x as f64;
                let y = delay.tick(&self.filter, x);
                let part = if is_rest { x - y } else { y } as f32;
                power = power.max(part * part);
            }
            let weight = if power > self.power {
                self.attack
            } else {
                self.release
            };
            self.power += (power - self.power) * weight;
        }
        self.delay.iter_mut().for_each(Delay::settle);
        if !self.power.is_finite() || self.power < 1e-20 {
            self.power = 0.0;
        }
    }

    pub(crate) fn power(&self) -> f32 {
        self.power
    }

    /// Share of the power at a frequency that is measured for a band.
    pub(crate) fn weight(band: &Band, freq: f32, sample_rate: f32) -> f32 {
        let filter = Self::filter_for(band);
        let db = Coeffs::new(&filter, sample_rate).response_db(freq, sample_rate);
        let power = 10f32.powf(db / 10.0);
        if filter.kind == FilterKind::Notch {
            (1.0 - power).max(0.0)
        } else {
            power
        }
    }
}

/// A sine at full scale has a level of 0 dB.
pub(crate) fn level_db(power: f32) -> f32 {
    10.0 * (2.0 * power).max(1e-12).log10()
}

/// Finds out from the result what the dynamic bands of a profile are doing. This
/// is for displays: what applies the profile may run in another process.
pub struct Follower {
    sample_rate: f32,
    /// Mean square of everything, to find out how much it was raised.
    power: f32,
    /// One for each band of the profile.
    bands: Vec<Followed>,
}

struct Followed {
    detector: Detector,
    level_db: f32,
    share: f32,
}

impl Follower {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            power: 0.0,
            bands: Vec::new(),
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Listens to interleaved stereo that `profile` was applied to.
    pub fn update(&mut self, profile: &Profile, samples: &[f32]) {
        let rate = self.sample_rate;
        self.bands.resize_with(profile.bands.len(), || Followed {
            detector: Detector::new(rate),
            level_db: level_db(0.0),
            share: 0.0,
        });
        if !profile.bands.iter().any(Band::is_dynamic) {
            return;
        }
        let mut always = profile.effective_preamp_db();
        if profile.leveling > 0.0 && !samples.is_empty() {
            let sum: f32 = samples.iter().map(|x| x * x).sum();
            let power = sum / samples.len() as f32;
            // As slow as the leveler when it gets quieter.
            let seconds = samples.len() as f32 / 2.0 / rate;
            let rest = self.power * (-seconds / 0.18).exp();
            self.power = if power.is_finite() {
                power.max(rest)
            } else {
                0.0
            };
            always += Leveler::raised_db(profile.leveling, gain_to_db(self.power.sqrt()));
        }
        for i in 0..self.bands.len() {
            let band = &profile.bands[i];
            if !band.is_dynamic() {
                continue;
            }
            // Before, it was louder or quieter by this. A shelf only has its full
            // gain away from its frequency.
            let place = match band.kind {
                FilterKind::LowShelf => band.freq / 2.0,
                FilterKind::HighShelf => band.freq * 2.0,
                _ => band.freq,
            };
            let bands = profile.bands.iter().zip(&self.bands);
            let change: f32 = bands
                .map(|(b, state)| {
                    let share = if b.is_dynamic() { state.share } else { 1.0 };
                    share * b.response_db(place, rate)
                })
                .sum();
            let state = &mut self.bands[i];
            state.detector.aim(band, rate);
            state.detector.listen(samples);
            state.level_db = level_db(state.detector.power()) - change - always;
            state.share += (band.share(state.level_db) - state.share) * 0.5;
        }
    }

    /// Level before the profile, if the band is dynamic.
    pub fn level_db(&self, band: usize) -> f32 {
        self.bands
            .get(band)
            .map_or(level_db(0.0), |state| state.level_db)
    }

    /// How much of the gain of a dynamic band applies now, from zero to one.
    pub fn share(&self, band: usize) -> f32 {
        self.bands.get(band).map_or(0.0, |state| state.share)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Processor;

    const RATE: f32 = 48_000.0;

    fn tone(freq: f32, level: f32) -> Vec<f32> {
        let amplitude = crate::db_to_gain(level);
        (0..24_000)
            .flat_map(|i| [(std::f32::consts::TAU * freq * i as f32 / RATE).sin() * amplitude; 2])
            .collect()
    }

    #[test]
    fn only_the_part_of_the_band_counts() {
        for band in [
            Band::peak(1000.0, -6.0, 1.4),
            Band::new(FilterKind::LowShelf, 1000.0, -6.0, 0.7),
            Band::new(FilterKind::HighShelf, 1000.0, -6.0, 0.7),
        ] {
            for freq in [100.0, 1000.0, 9000.0] {
                let mut detector = Detector::new(RATE);
                detector.aim(&band, RATE);
                detector.listen(&tone(freq, -20.0));
                let expected = -20.0 + 10.0 * Detector::weight(&band, freq, RATE).log10();
                let level = level_db(detector.power());
                // The attack is faster than the release, so it is near the peak.
                assert!(
                    (-0.5..3.5).contains(&(level - expected)),
                    "{band:?} {freq}: {level} for {expected}"
                );
            }
        }
    }

    #[test]
    fn a_display_is_right_about_shelves() {
        let band = Band::new(FilterKind::LowShelf, 110.0, -8.0, 0.71).with_threshold(-34.0);
        let profile = Profile {
            bands: vec![band],
            ..Profile::flat()
        };
        for level in [-40.0, -31.0, -28.0, -24.0] {
            let mut audio = tone(50.0, level);
            let mut follower = Follower::new(RATE);
            Processor::new(RATE, &profile, true).process(&mut audio);
            for part in audio.chunks(1600) {
                follower.update(&profile, part);
            }
            let mut detector = Detector::new(RATE);
            detector.aim(&band, RATE);
            detector.listen(&tone(50.0, level));
            let real = band.share(level_db(detector.power()));
            assert!((follower.share(0) - real).abs() < 0.15, "{level}: {real}");
        }
    }

    #[test]
    fn a_display_finds_out_what_the_processor_does() {
        let band = Band::peak(1000.0, -9.0, 1.4).with_threshold(-30.0);
        let profile = |leveling| Profile {
            leveling,
            bands: vec![Band::peak(1000.0, 6.0, 1.0), band],
            ..Profile::flat()
        };
        let cases = [
            (0.0, -45.0, 0.0),
            (0.0, -10.0, 1.0),
            (1.0, -45.0, 0.0),
            (1.0, -10.0, 1.0),
        ];
        for (leveling, level, share) in cases {
            let profile = profile(leveling);
            let mut audio = tone(1000.0, level);
            Processor::new(RATE, &profile, true).process(&mut audio);
            let mut follower = Follower::new(RATE);
            for part in audio.chunks(1600) {
                follower.update(&profile, part);
            }
            assert!((follower.share(1) - share).abs() < 0.05);
            assert!((follower.level_db(1) - level).abs() < 3.5);
            assert_eq!(follower.share(0), 0.0);
        }
    }
}
