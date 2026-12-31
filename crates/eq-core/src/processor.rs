//! Equalizing in real time: everything that a profile describes, or only its dynamic
//! bands.

use crate::biquad::Delay;
use crate::detector::{Detector, level_db};
use crate::{
    Band, Coeffs, FilterKind, Leveler, Limiter, MAX_BANDS, MAX_CORRECTION, Profile, db_to_gain,
    remove_invalid, weight,
};

/// Parameters are updated once per block of this many frames.
const BLOCK: usize = 32;
const SMOOTHING_SECONDS: f32 = 0.012;
const FADE_SECONDS: f32 = 0.010;
/// Keeps a dynamic band from clicking when a shot starts.
const DYNAMIC_SECONDS: f32 = 0.0025;

/// Real-time stereo equalizer. All parameter changes are click free and
/// `process` never allocates.
pub struct Processor {
    smoothing: f32,
    fade_step: f32,
    filters: Filters,
    preamp: f32,
    preamp_target: f32,
    wet: f32,
    wet_target: f32,
    leveler: Leveler,
    leveling: f32,
    limiter: Limiter,
}

impl Processor {
    pub fn new(sample_rate: f32, profile: &Profile, enabled: bool) -> Self {
        let block = BLOCK as f32 / sample_rate;
        let mut this = Self {
            smoothing: weight(SMOOTHING_SECONDS / block),
            fade_step: block / FADE_SECONDS,
            filters: Filters::new(sample_rate),
            preamp: 1.0,
            preamp_target: 1.0,
            wet: 0.0,
            wet_target: 0.0,
            leveler: Leveler::new(sample_rate, 0.0),
            leveling: 0.0,
            limiter: Limiter::new(sample_rate),
        };
        this.set_profile(profile);
        this.set_enabled(enabled);
        this.preamp = this.preamp_target;
        this.wet = this.wet_target;
        this
    }

    /// Delay in frames added by the processor.
    pub fn latency(&self) -> usize {
        self.leveler.latency() + self.limiter.latency()
    }

    pub fn set_profile(&mut self, profile: &Profile) {
        self.preamp_target = db_to_gain(profile.effective_preamp_db());
        self.leveling = profile.leveling;
        self.update_leveler();
        self.filters.set_bands(&profile.bands);
    }

    /// Fades between the equalized and the untouched signal.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.wet_target = if enabled { 1.0 } else { 0.0 };
        self.update_leveler();
    }

    fn update_leveler(&mut self) {
        self.leveler.set_amount(self.leveling * self.wet_target);
    }

    /// Processes interleaved stereo in place, returning the limiter gain.
    pub fn process(&mut self, samples: &mut [f32]) -> f32 {
        for block in samples.chunks_mut(BLOCK * 2) {
            self.process_block(block);
        }
        self.leveler.process(samples);
        self.limiter.process(samples)
    }

    fn process_block(&mut self, block: &mut [f32]) {
        remove_invalid(block);
        let frames = (block.len() / 2) as f32;
        let mut dry = [0f32; BLOCK * 2];
        let dry = &mut dry[..block.len()];
        dry.copy_from_slice(block);

        self.filters.process_block(block, dry, |_| 0.0);

        let preamp_end = approach(self.preamp, self.preamp_target, self.smoothing, 1e-5);
        let step = self.fade_step;
        let wet_end = self.wet + (self.wet_target - self.wet).clamp(-step, step);
        let preamp_step = (preamp_end - self.preamp) / frames;
        let wet_step = (wet_end - self.wet) / frames;
        for (out, dry) in block.chunks_exact_mut(2).zip(dry.chunks_exact(2)) {
            self.preamp += preamp_step;
            self.wet += wet_step;
            for (y, x) in out.iter_mut().zip(dry) {
                *y = x + (*y * self.preamp - x) * self.wet;
            }
        }
        self.preamp = preamp_end;
        self.wet = wet_end;
    }
}

fn approach(current: f32, target: f32, amount: f32, epsilon: f32) -> f32 {
    let next = current + (target - current) * amount;
    if (next - target).abs() < epsilon {
        target
    } else {
        next
    }
}

/// The bands of a profile without the rest of it.
struct Filters {
    sample_rate: f32,
    smoothing: f64,
    dynamic_smoothing: f64,
    fade_step: f64,
    sections: Vec<Section>,
}

impl Filters {
    fn new(sample_rate: f32) -> Self {
        let blocks = |seconds: f32| seconds * sample_rate / BLOCK as f32;
        Self {
            sample_rate,
            smoothing: weight(blocks(SMOOTHING_SECONDS)) as f64,
            dynamic_smoothing: weight(blocks(DYNAMIC_SECONDS)) as f64,
            fade_step: 1.0 / blocks(FADE_SECONDS) as f64,
            sections: vec![Section::idle(sample_rate); MAX_BANDS + MAX_CORRECTION],
        }
    }

    fn set_bands(&mut self, bands: &[Band]) {
        for (i, section) in self.sections.iter_mut().enumerate() {
            match bands.get(i) {
                Some(band) => section.target = band.sanitized_correction(),
                None => section.target.enabled = false,
            }
        }
    }

    /// `original` is what the levels are taken from. `others` tells the power of
    /// other channels for a band.
    fn process_block(
        &mut self,
        block: &mut [f32],
        original: &[f32],
        others: impl Fn(usize) -> f32,
    ) {
        for (i, section) in self.sections.iter_mut().enumerate() {
            section.follow(
                original,
                others(i),
                self.sample_rate,
                self.dynamic_smoothing,
            );
            section.advance(self.sample_rate as f64, self.smoothing, self.fade_step);
            section.process(block);
        }
    }
}

/// Only the dynamic bands of a profile, for where something else does the rest.
pub struct Dynamics {
    filters: Filters,
    count: usize,
}

impl Dynamics {
    pub fn new(sample_rate: f32, bands: &[Band]) -> Self {
        let mut filters = Filters::new(sample_rate);
        // Headsets run at low rates while their microphone is in use.
        let bands: Vec<Band> = bands
            .iter()
            .filter(|b| b.is_dynamic() && b.lowest_rate() < sample_rate)
            .copied()
            .collect();
        filters.set_bands(&bands);
        Self {
            count: bands.len().min(MAX_BANDS),
            filters,
        }
    }

    /// Processes interleaved stereo in place. `others` is the highest
    /// [power](Self::powers) of the other channels for a band, so that all of
    /// them change together.
    pub fn process(&mut self, samples: &mut [f32], others: impl Fn(usize) -> f32) {
        if self.count == 0 {
            return;
        }
        let mut original = [0f32; BLOCK * 2];
        for block in samples.chunks_mut(BLOCK * 2) {
            remove_invalid(block);
            let original = &mut original[..block.len()];
            original.copy_from_slice(block);
            self.filters.process_block(block, original, &others);
        }
    }

    /// How loud it is around each band.
    pub fn powers(&self) -> impl Iterator<Item = f32> {
        let sections = self.filters.sections[..self.count].iter();
        sections.map(|s| s.detector.power())
    }
}

/// One band with smoothed parameters. Kind changes and toggles are cross
/// faded because there is no meaningful interpolation between filter types.
#[derive(Clone, Copy)]
struct Section {
    target: Band,
    kind: FilterKind,
    log_freq: f64,
    gain_db: f64,
    log_q: f64,
    settled: bool,
    mix: f64,
    mix_step: f64,
    coeffs: Coeffs,
    delay: [Delay; 2],
    detector: Detector,
    /// How much of the gain applies.
    share: f64,
}

impl Section {
    fn idle(sample_rate: f32) -> Self {
        let mut target = Band::peak(1000.0, 0.0, 1.0);
        target.enabled = false;
        Self {
            target,
            kind: target.kind,
            log_freq: 0.0,
            gain_db: 0.0,
            log_q: 0.0,
            settled: false,
            mix: 0.0,
            mix_step: 0.0,
            coeffs: Coeffs::IDENTITY,
            delay: [Delay::default(); 2],
            detector: Detector::new(sample_rate),
            share: 1.0,
        }
    }

    /// Whether the filter that is running now is still wanted.
    fn stays(&self) -> bool {
        self.target.enabled && self.target.kind == self.kind
    }

    /// Makes the gain fit to the sound.
    fn follow(&mut self, original: &[f32], others: f32, rate: f32, smoothing: f64) {
        let goal = if !self.stays() {
            // Nobody wants to hear the full gain while the band fades out.
            self.share
        } else if self.target.is_dynamic() {
            self.detector.aim(&self.target, rate);
            self.detector.listen(original);
            let level = level_db(self.detector.power().max(others));
            self.target.share(level) as f64
        } else {
            1.0
        };
        if self.share != goal {
            self.share += (goal - self.share) * smoothing;
            if (self.share - goal).abs() < 1e-3 {
                self.share = goal;
            }
            self.settled = false;
        }
    }

    fn advance(&mut self, rate: f64, smoothing: f64, fade_step: f64) {
        let goal = [
            (self.target.freq as f64).ln(),
            self.target.gain_db as f64,
            (self.target.q as f64).ln(),
        ];
        let current = [&mut self.log_freq, &mut self.gain_db, &mut self.log_q];
        if self.mix == 0.0 {
            // Inaudible: jump to the target with a clean state.
            for (c, g) in current.into_iter().zip(goal) {
                *c = g;
            }
            self.kind = self.target.kind;
            self.delay = [Delay::default(); 2];
            self.settled = false;
        } else {
            let mut moved = false;
            for (c, g) in current.into_iter().zip(goal) {
                if *c != g {
                    *c += (g - *c) * smoothing;
                    if (*c - g).abs() < 1e-4 {
                        *c = g;
                    }
                    moved = true;
                }
            }
            self.settled &= !moved;
        }
        // An idle section settles when a band takes it over. Until then this would
        // design a filter for nothing in every block.
        if !self.settled && (self.mix != 0.0 || self.target.enabled) {
            self.coeffs = Coeffs::design(
                self.kind,
                self.log_freq.exp(),
                self.gain_db * self.share,
                self.log_q.exp(),
                rate,
            );
            self.settled = true;
        }

        let mix_goal = if self.stays() { 1.0 } else { 0.0 };
        let end = self.mix + (mix_goal - self.mix).clamp(-fade_step, fade_step);
        self.mix_step = (end - self.mix) / BLOCK as f64;
    }

    fn process(&mut self, block: &mut [f32]) {
        if self.mix == 0.0 && self.mix_step == 0.0 {
            return;
        }
        for frame in block.chunks_exact_mut(2) {
            self.mix += self.mix_step;
            for (x, delay) in frame.iter_mut().zip(&mut self.delay) {
                let input = *x as f64;
                let wet = delay.tick(&self.coeffs, input);
                *x = (input + (wet - input) * self.mix) as f32;
            }
        }
        self.delay.iter_mut().for_each(Delay::settle);
        // Snap accumulated rounding so that the end points are exact.
        if self.mix < 1e-6 {
            self.mix = 0.0;
        } else if self.mix > 1.0 - 1e-6 {
            self.mix = 1.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gain_to_db;

    use std::f32::consts::TAU;

    const RATE: f32 = 48_000.0;

    fn sine(freq: f32, amp: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| [(TAU * freq * i as f32 / RATE).sin() * amp; 2])
            .collect()
    }

    fn rms_db(samples: &[f32]) -> f32 {
        let power = samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32;
        10.0 * (power * 2.0).log10()
    }

    fn manual(bands: Vec<Band>) -> Profile {
        Profile {
            preamp_db: 0.0,
            auto_preamp: false,
            leveling: 0.0,
            bands,
        }
    }

    #[test]
    fn processed_level_matches_the_displayed_curve() {
        let profile = manual(vec![
            Band::new(FilterKind::LowShelf, 100.0, 5.0, 0.71),
            Band::peak(1000.0, -7.0, 2.0),
            Band::new(FilterKind::HighPass, 40.0, 0.0, 0.71),
        ]);
        for freq in [60.0, 1000.0, 1500.0, 9000.0] {
            let mut p = Processor::new(RATE, &profile, true);
            let mut audio = sine(freq, 0.1, 48_000);
            p.process(&mut audio);
            let measured = rms_db(&audio[48_000..]) + 20.0;
            let expected = profile.response_db(freq, RATE);
            assert!(
                (measured - expected).abs() < 0.1,
                "{freq} Hz: {measured} vs {expected}"
            );
        }
    }

    #[test]
    fn dynamic_bands_wait_for_the_right_level() {
        let cut = Band::new(FilterKind::LowShelf, 150.0, -8.0, 0.71).with_threshold(-32.0);
        let boost = Band::peak(3000.0, 5.0, 1.2).with_threshold(-40.0);
        let profile = manual(vec![cut, boost]);
        for (freq, level, expected) in [
            (60.0, -40.0, 0.0),
            (60.0, -12.0, cut.response_db(60.0, RATE)),
            (3000.0, -50.0, 5.0),
            (3000.0, -20.0, 0.0),
        ] {
            let original = sine(freq, db_to_gain(level), 48_000);
            let mut whole = original.clone();
            Processor::new(RATE, &profile, true).process(&mut whole);
            let mut alone = original.clone();
            Dynamics::new(RATE, &profile.bands).process(&mut alone, |_| 0.0);
            for audio in [whole, alone] {
                let change = rms_db(&audio[48_000..]) - level;
                assert!((change - expected).abs() < 0.3, "{freq} {level}: {change}");
            }
        }
    }

    #[test]
    fn a_shot_does_not_lower_the_steps_afterwards() {
        let band = Band::peak(1000.0, -10.0, 1.0).with_threshold(-30.0);
        let mut audio = sine(1000.0, db_to_gain(-45.0), 48_000);
        for x in &mut audio[24_000..33_600] {
            *x *= 100.0;
        }
        let original = audio.clone();
        Dynamics::new(RATE, &[band]).process(&mut audio, |_| 0.0);
        let change =
            |from: usize, to: usize| rms_db(&audio[from..to]) - rms_db(&original[from..to]);
        assert!(change(12_000, 24_000).abs() < 0.1);
        // It works 10 ms after the start and is over half a second after the end.
        assert!(change(24_960, 33_600) < -9.0);
        assert!(change(81_600, 96_000).abs() < 0.1);
    }

    #[test]
    fn a_dynamic_band_leaves_without_a_jump() {
        for (gain, amp) in [(-12.0, 0.005), (12.0, 0.2)] {
            let band = Band::peak(1000.0, gain, 0.7).with_threshold(-30.0);
            let mut off = band;
            off.enabled = false;
            let other = Band::new(FilterKind::HighShelf, 15_000.0, -0.1, 0.7);
            for next in [vec![], vec![off], vec![other]] {
                let mut p = Processor::new(RATE, &manual(vec![band]), true);
                let mut audio = sine(1000.0, amp, 48_000);
                p.process(&mut audio[..48_000]);
                p.set_profile(&manual(next));
                p.process(&mut audio[48_000..]);
                for part in audio[24_000..72_000].chunks_exact(480) {
                    let change = rms_db(part) - gain_to_db(amp);
                    assert!(change.abs() < 0.3, "{gain}: {change}");
                }
            }
        }
    }

    #[test]
    fn recovers_from_invalid_samples() {
        let bands: Vec<_> = Profile::octaves([3.0; 10]).bands;
        let dynamic: Vec<_> = bands.iter().map(|b| b.with_threshold(-30.0)).collect();
        for bad in [f32::NAN, f32::INFINITY, f32::MIN, f32::MAX] {
            let mut processor = Processor::new(RATE, &manual(bands.clone()), true);
            let mut dynamics = Dynamics::new(RATE, &dynamic);
            let mut start = [bad, 0.5, bad, bad];
            dynamics.process(&mut start.clone(), |_| 0.0);
            processor.process(&mut start);
            let mut whole = sine(1000.0, 0.1, 4800);
            let mut alone = whole.clone();
            processor.process(&mut whole);
            dynamics.process(&mut alone, |_| 0.0);
            for audio in [whole, alone] {
                assert!(audio.iter().all(|x| x.is_finite()));
                assert!((rms_db(&audio[4800..]) + 20.0).abs() < 6.0, "{bad}");
            }
        }
    }

    #[test]
    fn channels_change_together() {
        let band = Band::peak(1000.0, -10.0, 1.0).with_threshold(-30.0);
        let mut quiet = sine(1000.0, 0.001, 24_000);
        let before = rms_db(&quiet[24_000..]);
        Dynamics::new(RATE, &[band]).process(&mut quiet, |_| 0.1);
        assert!((rms_db(&quiet[24_000..]) - before + 10.0).abs() < 0.1);
        // Too high for the sample rate.
        assert_eq!(Dynamics::new(1900.0, &[band]).powers().count(), 0);
    }

    #[test]
    fn disabled_is_bit_transparent_apart_from_latency() {
        let profile = Profile::octaves([6.0; 10]);
        let mut p = Processor::new(RATE, &profile, false);
        let input = sine(440.0, 0.4, 4800);
        let mut out = input.clone();
        p.process(&mut out);
        let d = p.latency() * 2;
        for i in d..out.len() {
            assert!((out[i] - input[i - d]).abs() < 1e-6);
        }
    }

    #[test]
    fn changes_do_not_click() {
        let mut p = Processor::new(RATE, &Profile::flat(), true);
        let mut audio = sine(200.0, 0.2, 48_000);
        let changes = [
            manual(vec![Band::peak(200.0, 12.0, 1.0)]),
            manual(vec![Band::new(FilterKind::Notch, 5000.0, 0.0, 1.0)]),
            manual(vec![]),
            Profile::octaves([8.0; 10]),
            manual(vec![Band::new(FilterKind::LowPass, 90.0, 0.0, 0.7)]),
        ];
        for (i, chunk) in audio.chunks_mut(9600).enumerate() {
            p.set_profile(&changes[i % changes.len()]);
            p.set_enabled(i % 4 != 3);
            p.process(chunk);
        }
        // A 200 Hz sine at the maximum amplitude of 0.8 moves by 0.021 per frame.
        let jump = audio
            .chunks_exact(2)
            .zip(audio.chunks_exact(2).skip(1))
            .map(|(a, b)| (a[0] - b[0]).abs())
            .fold(0.0, f32::max);
        assert!(jump < 0.03, "discontinuity of {jump}");
    }

    #[test]
    fn output_never_clips() {
        let mut profile = Profile::octaves([15.0; 10]);
        profile.auto_preamp = false;
        profile.preamp_db = 12.0;
        let mut p = Processor::new(RATE, &profile, true);
        let mut audio = sine(100.0, 1.0, 24_000);
        let reduction = p.process(&mut audio);
        assert!(reduction < 0.5);
        assert!(audio.iter().all(|x| x.abs() < 1.0));
    }
}
