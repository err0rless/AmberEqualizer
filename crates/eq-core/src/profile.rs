//! What the user can set: bands, their ranges and what follows from them.

use serde::{Deserialize, Serialize};

use crate::Coeffs;

pub const MAX_BANDS: usize = 20;
/// Bands of a correction for headphones, which come on top.
pub const MAX_CORRECTION: usize = 10;

/// Allowed parameter ranges, shared by the DSP, the importers and the UI.
pub mod ranges {
    use std::ops::RangeInclusive;

    pub const FREQ: RangeInclusive<f32> = 20.0..=20_000.0;
    pub const GAIN: RangeInclusive<f32> = -15.0..=15.0;
    /// Of what is not set by hand.
    pub const CORRECTION: RangeInclusive<f32> = -20.0..=20.0;
    pub const Q: RangeInclusive<f32> = 0.1..=12.0;
    pub const PREAMP: RangeInclusive<f32> = -30.0..=12.0;
    pub const LEVELING: RangeInclusive<f32> = 0.0..=1.0;
    pub const THRESHOLD: RangeInclusive<f32> = -60.0..=0.0;

    /// `value` within `range`, or `neutral` if it is not a number.
    pub(super) fn limit(value: f32, range: RangeInclusive<f32>, neutral: f32) -> f32 {
        if value.is_finite() {
            value.clamp(*range.start(), *range.end())
        } else {
            neutral
        }
    }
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
        self == Self::Peak || self.is_shelf()
    }

    pub(crate) fn is_shelf(self) -> bool {
        matches!(self, Self::LowShelf | Self::HighShelf)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub enabled: bool,
    pub kind: FilterKind,
    pub freq: f32,
    pub gain_db: f32,
    pub q: f32,
    /// Makes the gain depend on the sound around the band: it is lowered only while
    /// it is louder than this, or raised only while it is quieter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold_db: Option<f32>,
}

impl Band {
    pub const DEFAULT_Q: f32 = 1.41;
    pub const SHELF_Q: f32 = 0.71;
    pub const DEFAULT_THRESHOLD: f32 = -30.0;
    /// The gain changes over this many decibels above the threshold, or more for a
    /// large gain.
    pub(crate) const DYNAMIC_RANGE: f32 = 12.0;

    pub fn new(kind: FilterKind, freq: f32, gain_db: f32, q: f32) -> Self {
        Self {
            enabled: true,
            kind,
            freq,
            gain_db,
            q,
            threshold_db: None,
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

    /// The lowest sample rate that has room for the band.
    pub fn lowest_rate(&self) -> f32 {
        self.freq * 2.05
    }

    pub fn with_threshold(self, threshold_db: f32) -> Self {
        Self {
            threshold_db: Some(threshold_db),
            ..self
        }
        .sanitized()
    }

    /// Whether the gain depends on the sound.
    pub fn is_dynamic(&self) -> bool {
        self.is_active() && self.kind.has_gain() && self.threshold_db.is_some()
    }

    /// How much of the gain applies at a level, from zero to one.
    pub fn share(&self, level_db: f32) -> f32 {
        let Some(threshold) = self.threshold_db.filter(|_| self.kind.has_gain()) else {
            return 1.0;
        };
        // A louder sound must not come out quieter than a softer one.
        let range = Self::DYNAMIC_RANGE.max(1.25 * self.gain_db.abs());
        let loud = ((level_db - threshold) / range).clamp(0.0, 1.0);
        if self.gain_db < 0.0 { loud } else { 1.0 - loud }
    }

    /// The response with the full gain.
    pub fn response_db(&self, freq: f32, sample_rate: f32) -> f32 {
        if self.is_active() {
            Coeffs::new(self, sample_rate).response_db(freq, sample_rate)
        } else {
            0.0
        }
    }

    /// Whether the band can make a loud sound louder. A dynamic cut does not help
    /// the others: until it works, the sound is as loud as without it. A dynamic
    /// boost still applies when a loud sound starts.
    fn needs_headroom(&self) -> bool {
        !self.is_dynamic() || self.gain_db > 0.0
    }

    /// Where a shelf with a high Q rises above its gain: at the resonance of its
    /// poles, which the gain moves away from the frequency of the band.
    fn overshoot_freq(&self, sample_rate: f32) -> Option<f32> {
        let direction = match self.kind {
            FilterKind::LowShelf => -1.0,
            FilterKind::HighShelf => 1.0,
            _ => return None,
        };
        let shift = 10f32.powf(direction * self.gain_db / 80.0);
        // The filter is designed on a warped frequency axis.
        let per_hz = std::f32::consts::PI / sample_rate;
        let corner = (self.freq.min(sample_rate * 0.49) * per_hz).tan();
        Some((corner * shift).atan() / per_hz)
    }

    /// Clamps every parameter into its range; non finite values become neutral.
    pub fn sanitized(self) -> Self {
        self.limited(ranges::GAIN)
    }

    /// The same for one that is not set by hand.
    pub fn sanitized_correction(self) -> Self {
        self.limited(ranges::CORRECTION)
    }

    fn limited(mut self, gain: std::ops::RangeInclusive<f32>) -> Self {
        self.freq = ranges::limit(self.freq, ranges::FREQ, 1000.0);
        self.gain_db = ranges::limit(self.gain_db, gain, 0.0);
        self.q = ranges::limit(self.q, ranges::Q, Self::DEFAULT_Q);
        let threshold = |db| ranges::limit(db, ranges::THRESHOLD, Self::DEFAULT_THRESHOLD);
        self.threshold_db = self.threshold_db.map(threshold);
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
    const DEFAULT_FREQS: [f32; 10] = [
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

    /// Highest point the curve can have while the sound is loud, never below 0 dB.
    fn peak_gain_db(&self, sample_rate: f32) -> f32 {
        let counts = |b: &&Band| b.is_active() && b.needs_headroom();
        let active: Vec<Coeffs> = self
            .bands
            .iter()
            .filter(counts)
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
        // Narrow shelves overshoot beside their frequency, too sharply for the grid.
        let overshoots = self
            .bands
            .iter()
            .filter(counts)
            .filter_map(|b| b.overshoot_freq(sample_rate))
            .flat_map(|f| (-12..=12).map(move |i| f * 2f32.powf(i as f32 / 120.0)))
            .map(|f| f.clamp(20.0, top));
        grid.chain(centres)
            .chain(overshoots)
            .map(at)
            .fold(0.0, f32::max)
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

    /// Together with a correction for the headphones. Its bands come last. A preamp that
    /// was set by hand gets lower by what the correction needs.
    pub fn corrected(&self, correction: &[Band]) -> Self {
        let mut this = self.clone();
        if !correction.is_empty() {
            this.preamp_db += Self::room_for(correction);
            this.bands.extend(correction);
        }
        this
    }

    /// The preamp that keeps these bands on their own from clipping.
    pub fn room_for(bands: &[Band]) -> f32 {
        let alone = Self {
            bands: bands.to_vec(),
            ..Self::flat()
        };
        alone.effective_preamp_db()
    }

    pub fn sanitized(mut self) -> Self {
        self.bands.truncate(MAX_BANDS);
        for band in &mut self.bands {
            *band = band.sanitized();
        }
        self.preamp_db = ranges::limit(self.preamp_db, ranges::PREAMP, 0.0);
        self.leveling = ranges::limit(self.leveling, ranges::LEVELING, 0.0);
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
    fn a_correction_gets_its_headroom() {
        let correction = [Band::peak(3000.0, 5.0, 1.0)];
        let mut p = Profile::flat();
        assert_eq!(p.corrected(&[]), p);
        assert!((p.corrected(&correction).effective_preamp_db() + 5.0).abs() < 0.05);
        // Both only add up where they meet.
        p.bands = vec![Band::peak(60.0, 4.0, 4.0)];
        assert!((p.corrected(&correction).effective_preamp_db() + 5.0).abs() < 0.1);
        p.auto_preamp = false;
        p.preamp_db = -2.0;
        let corrected = p.corrected(&correction);
        assert!((corrected.effective_preamp_db() + 7.0).abs() < 0.05);
        assert_eq!(corrected.bands[0], p.bands[0]);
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
    fn auto_preamp_finds_the_overshoot_of_narrow_shelves() {
        for (kind, freq, gain, q) in [
            (FilterKind::HighShelf, 16_000.0, 12.0, 12.0),
            (FilterKind::HighShelf, 14_681.0, 12.0, 5.0),
            (FilterKind::HighShelf, 12_000.0, 15.0, 12.0),
            (FilterKind::LowShelf, 105.0, 15.0, 12.0),
            (FilterKind::LowShelf, 12_000.0, -15.0, 12.0),
        ] {
            let p = Profile {
                bands: vec![Band::new(kind, freq, gain, q)],
                ..Profile::flat()
            };
            let highest = (0..=20_000)
                .map(|i| p.response_db(20.0 * 1000f32.powf(i as f32 / 20_000.0), 48_000.0))
                .fold(0.0, f32::max);
            let left = highest + p.effective_preamp_db();
            assert!(left < 0.05, "{kind:?} {freq} {gain} {q}: {left}");
        }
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
                    q: -1.0,
                    threshold_db: Some(f32::NAN),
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
        assert_eq!(p.bands[0].threshold_db, Some(Band::DEFAULT_THRESHOLD));
    }

    #[test]
    fn dynamic_bands_depend_on_the_level() {
        let cut = Band::peak(100.0, -6.0, 1.0).with_threshold(-30.0);
        assert_eq!(
            [-50.0, -30.0, -24.0, -10.0].map(|l| cut.share(l)),
            [0.0, 0.0, 0.5, 1.0]
        );
        let boost = Band::peak(100.0, 6.0, 1.0).with_threshold(-30.0);
        assert_eq!(
            [-50.0, -24.0, -10.0].map(|l| boost.share(l)),
            [1.0, 0.5, 0.0]
        );
        assert_eq!(Band::peak(100.0, 6.0, 1.0).share(-50.0), 1.0);
        let deep = Band::peak(100.0, -15.0, 1.0).with_threshold(-30.0);
        let output = |level: f32| level + deep.share(level) * deep.gain_db;
        assert!((-40..0).all(|l| output(l as f32 + 1.0) > output(l as f32)));
    }

    #[test]
    fn dynamic_bands_get_enough_headroom() {
        let preamp = |band: Band| {
            Profile {
                bands: vec![Band::peak(1000.0, 4.0, 1.0), band],
                ..Profile::flat()
            }
            .effective_preamp_db()
        };
        let near = |a: f32, b: f32| (a - b).abs() < 0.05;
        assert!(near(preamp(Band::peak(1000.0, 5.0, 1.0)), -9.0));
        assert!(near(
            preamp(Band::peak(1000.0, 5.0, 1.0).with_threshold(-30.0)),
            -9.0
        ));
        assert!(near(preamp(Band::peak(1000.0, -4.0, 1.0)), 0.0));
        assert!(near(
            preamp(Band::peak(1000.0, -4.0, 1.0).with_threshold(-30.0)),
            -4.0
        ));
    }

    #[test]
    fn older_files_have_no_threshold() {
        let old = r#"{"enabled":true,"kind":"peak","freq":100.0,"gain_db":1.0,"q":1.0}"#;
        let band: Band = serde_json::from_str(old).unwrap();
        assert_eq!(band, Band::peak(100.0, 1.0, 1.0));
        assert!(!serde_json::to_string(&band).unwrap().contains("threshold"));
    }
}
