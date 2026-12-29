use serde::{Deserialize, Serialize};

use crate::Coeffs;

pub const MAX_BANDS: usize = 20;

/// Allowed parameter ranges, shared by the DSP, the importers and the UI.
pub mod ranges {
    use std::ops::RangeInclusive;

    pub const FREQ: RangeInclusive<f32> = 20.0..=20_000.0;
    pub const GAIN: RangeInclusive<f32> = -15.0..=15.0;
    pub const Q: RangeInclusive<f32> = 0.1..=12.0;
    pub const PREAMP: RangeInclusive<f32> = -30.0..=12.0;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    Peak,
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
    Notch,
}

impl FilterKind {
    pub const ALL: [Self; 6] = [
        Self::Peak,
        Self::LowShelf,
        Self::HighShelf,
        Self::HighPass,
        Self::LowPass,
        Self::Notch,
    ];

    pub fn has_gain(self) -> bool {
        matches!(self, Self::Peak | Self::LowShelf | Self::HighShelf)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub enabled: bool,
    pub kind: FilterKind,
    pub freq: f32,
    pub gain_db: f32,
    pub q: f32,
}

impl Band {
    pub const DEFAULT_Q: f32 = 1.41;
    pub const SHELF_Q: f32 = 0.71;

    pub fn new(kind: FilterKind, freq: f32, gain_db: f32, q: f32) -> Self {
        Self {
            enabled: true,
            kind,
            freq,
            gain_db,
            q,
        }
        .sanitized()
    }

    pub fn peak(freq: f32, gain_db: f32, q: f32) -> Self {
        Self::new(FilterKind::Peak, freq, gain_db, q)
    }

    /// Whether the band changes the signal at all.
    pub fn is_active(&self) -> bool {
        self.enabled && (!self.kind.has_gain() || self.gain_db != 0.0)
    }

    pub fn response_db(&self, freq: f32, sample_rate: f32) -> f32 {
        if self.is_active() {
            Coeffs::new(self, sample_rate).response_db(freq, sample_rate)
        } else {
            0.0
        }
    }

    /// Clamps every parameter into its range; non finite values become neutral.
    pub fn sanitized(mut self) -> Self {
        let fix = |v: f32, range: std::ops::RangeInclusive<f32>, neutral: f32| {
            if v.is_finite() {
                v.clamp(*range.start(), *range.end())
            } else {
                neutral
            }
        };
        self.freq = fix(self.freq, ranges::FREQ, 1000.0);
        self.gain_db = fix(self.gain_db, ranges::GAIN, 0.0);
        self.q = fix(self.q, ranges::Q, Self::DEFAULT_Q);
        self
    }
}

/// A complete equalizer setting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    /// Manual preamp, used when `auto_preamp` is off.
    pub preamp_db: f32,
    /// Derive the preamp from the curve so that boosts cannot clip.
    pub auto_preamp: bool,
    /// How much quiet sounds are raised, from zero to one.
    #[serde(default)]
    pub leveling: f32,
    pub bands: Vec<Band>,
}

impl Default for Profile {
    fn default() -> Self {
        Self::flat()
    }
}

impl Profile {
    pub const DEFAULT_FREQS: [f32; 10] = [
        31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16_000.0,
    ];

    /// Ten octave bands at 0 dB.
    pub fn flat() -> Self {
        Self::octaves([0.0; 10])
    }

    /// Octave band profile. The outermost bands are shelves.
    pub fn octaves(gains: [f32; 10]) -> Self {
        let last = gains.len() - 1;
        let bands = Self::DEFAULT_FREQS
            .into_iter()
            .zip(gains)
            .enumerate()
            .map(|(i, (freq, gain))| match i {
                0 => Band::new(FilterKind::LowShelf, freq, gain, Band::SHELF_Q),
                _ if i == last => Band::new(FilterKind::HighShelf, freq, gain, Band::SHELF_Q),
                _ => Band::peak(freq, gain, Band::DEFAULT_Q),
            })
            .collect();
        Self {
            preamp_db: 0.0,
            auto_preamp: true,
            leveling: 0.0,
            bands,
        }
    }

    /// Curve of all bands without the preamp.
    pub fn response_db(&self, freq: f32, sample_rate: f32) -> f32 {
        self.bands
            .iter()
            .map(|b| b.response_db(freq, sample_rate))
            .sum()
    }

    /// Highest point of the curve, never below 0 dB.
    pub fn peak_gain_db(&self, sample_rate: f32) -> f32 {
        let active: Vec<Coeffs> = self
            .bands
            .iter()
            .filter(|b| b.is_active())
            .map(|b| Coeffs::new(b, sample_rate))
            .collect();
        if active.is_empty() {
            return 0.0;
        }
        let at = |f: f32| -> f32 { active.iter().map(|c| c.response_db(f, sample_rate)).sum() };
        // A log grid finds broad maxima, the band centres catch narrow ones.
        let top = (sample_rate * 0.49).min(20_000.0);
        let grid = (0..=240).map(|i| 20.0 * (top / 20.0).powf(i as f32 / 240.0));
        let centres = self.bands.iter().map(|b| b.freq.min(top));
        grid.chain(centres).map(at).fold(0.0, f32::max)
    }

    /// Whether the profile changes anything apart from the volume.
    pub fn is_neutral(&self) -> bool {
        self.leveling == 0.0 && !self.bands.iter().any(Band::is_active)
    }

    /// The preamp that is actually applied.
    pub fn effective_preamp_db(&self) -> f32 {
        if self.auto_preamp {
            // Not a negation, which would turn 0 into -0.
            0.0 - self.peak_gain_db(48_000.0)
        } else {
            self.preamp_db
        }
    }

    pub fn sanitized(mut self) -> Self {
        self.bands.truncate(MAX_BANDS);
        for band in &mut self.bands {
            *band = band.sanitized();
        }
        self.preamp_db = if self.preamp_db.is_finite() {
            self.preamp_db
                .clamp(*ranges::PREAMP.start(), *ranges::PREAMP.end())
        } else {
            0.0
        };
        self.leveling = if self.leveling.is_finite() {
            self.leveling.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_profile_is_neutral() {
        let p = Profile::flat();
        assert_eq!(p.effective_preamp_db(), 0.0);
        assert_eq!(p.response_db(1000.0, 48_000.0), 0.0);
    }

    #[test]
    fn auto_preamp_cancels_the_peak() {
        let mut p = Profile::flat();
        p.bands = vec![Band::peak(3137.0, 9.0, 12.0)];
        assert!((p.effective_preamp_db() + 9.0).abs() < 0.02);
        p.bands[0].enabled = false;
        assert_eq!(p.effective_preamp_db(), 0.0);
        p.auto_preamp = false;
        p.preamp_db = -4.0;
        assert_eq!(p.effective_preamp_db(), -4.0);
    }

    #[test]
    fn sanitize_repairs_hostile_values() {
        let p = Profile {
            preamp_db: f32::NAN,
            auto_preamp: false,
            leveling: f32::NAN,
            bands: vec![
                Band {
                    enabled: true,
                    kind: FilterKind::Peak,
                    freq: f32::INFINITY,
                    gain_db: 900.0,
                    q: -1.0
                };
                50
            ],
        }
        .sanitized();
        assert_eq!(p.bands.len(), MAX_BANDS);
        assert_eq!((p.preamp_db, p.leveling), (0.0, 0.0));
        assert_eq!(p.bands[0].freq, 1000.0);
        assert_eq!(p.bands[0].gain_db, 15.0);
        assert_eq!(p.bands[0].q, 0.1);
    }
}
