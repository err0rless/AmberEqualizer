//! Finds out from recordings of a game how to make footsteps stand out.

use realfft::RealFftPlanner;

use crate::detector::{Detector, level_db};
use crate::{Band, FilterKind, Leveler, Profile};

/// Rate of the recordings in Hz.
pub const RATE: u32 = 48_000;
/// Third octaves from 25 Hz to 20 kHz.
const BANDS: usize = 30;
/// Octaves of [`Profile::octaves`].
const OCTAVES: usize = 10;
/// The ear tells above and behind apart by what is above this, so it stays.
const HIGHEST: f32 = 5000.0;

/// Interleaved stereo recordings of the same game at the same volume.
#[derive(Clone, Debug, Default)]
pub struct Recordings {
    /// The player does nothing.
    pub idle: Vec<f32>,
    pub steps: Vec<f32>,
    pub shots: Vec<f32>,
}

/// Why recordings say nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flaw {
    Silent,
    /// Nothing is louder than without footsteps.
    NoSteps,
    /// Nothing is louder than the footsteps.
    NoShots,
}

/// How much a suggestion does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Strength {
    /// Only changes how the sounds are balanced.
    Gentle,
    /// Also raises quiet sounds and makes the steps sharper.
    Normal,
    #[default]
    Strong,
}

impl Strength {
    /// [`Profile::leveling`]. Boosts would not help here: to keep loud sounds from
    /// clipping, everything would get quieter by as much. Deeper cuts would not either:
    /// they move so far within a shot that it sounds broken.
    fn leveling(self) -> f32 {
        match self {
            Self::Gentle => 0.0,
            Self::Normal => 0.6,
            Self::Strong => 1.0,
        }
    }
}

/// Here steps stand out most from wind and the like. It always applies: only while it
/// is quiet, it would raise the wind even more. The automatic preamp makes up for it,
/// and so the faintest sounds are no longer raised as if they were steps.
const SHARPENER: Band = Band {
    enabled: true,
    kind: FilterKind::Peak,
    freq: 2800.0,
    gain_db: 6.0,
    q: 0.7,
    threshold_db: None,
};

/// What a profile does to the sounds, in dB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub steps: f32,
    pub shots: f32,
}

impl Change {
    /// By how much the steps get louder compared to the shots.
    pub fn gain_db(self) -> f32 {
        self.steps - self.shots
    }
}

/// Power per third octave.
type Levels = [f32; BANDS];

#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    steps: Levels,
    shots: Levels,
}

impl Measurement {
    pub fn new(recordings: &Recordings) -> Result<Self, Flaw> {
        const SILENCE_DB: f32 = -75.0;
        const CLEARLY_DB: f32 = 3.0;
        let idle = spectra(&recordings.idle);
        let steps = spectra(&recordings.steps);
        let shots = spectra(&recordings.shots);
        // Steps are short, and shots are what covers them.
        let background = middle(&idle);
        let with_background = loudest(steps, 0.2);
        let shots = loudest(shots, 0.4);
        if loudness(&with_background).max(loudness(&shots)) < SILENCE_DB {
            return Err(Flaw::Silent);
        }
        if loudness(&with_background) < loudness(&background) + CLEARLY_DB {
            return Err(Flaw::NoSteps);
        }
        let steps = std::array::from_fn(|i| (with_background[i] - background[i]).max(0.0));
        if loudness(&shots) < loudness(&with_background) + CLEARLY_DB {
            return Err(Flaw::NoShots);
        }
        Ok(Self { steps, shots })
    }

    /// A curve that raises what is special about the steps and lowers what
    /// only the shots have, as long as it is heard: shots are lowered while someone
    /// shoots, steps raised while nobody does.
    pub fn suggest(&self, base: &Profile, strength: Strength) -> Profile {
        /// Below this distance to its loudest octave a sound is not heard there.
        const RANGE_DB: f32 = 20.0;
        const MOST_BOOST: f32 = 5.0;
        const MOST_CUT: f32 = -6.0;
        /// The ear hardly notices lower sounds, but boosting them would make everything
        /// else quieter, the steps too.
        const LOWEST_BOOST: f32 = 100.0;
        /// Of what only the shots have.
        const ONLY_SHOTS: f32 = -6.0;
        let steps = octaves(&self.steps);
        let shots = octaves(&self.shots);
        // How much each octave matters for a sound, from zero to one. Low sounds
        // cover higher ones, so they count more than their own loudness. What stays
        // as it is must not count, or everything else would just get quieter.
        let relevance = |levels: &[f32; OCTAVES], weight: f32| -> [f32; OCTAVES] {
            let heard: [f32; OCTAVES] = std::array::from_fn(|i| {
                if octave(i) > HIGHEST {
                    return f32::NEG_INFINITY;
                }
                levels[i] + weight * a_weight(octave(i))
            });
            let top = heard.into_iter().fold(f32::MIN, f32::max);
            heard.map(|level| (1.0 + (level - top) / RANGE_DB).clamp(0.0, 1.0))
        };
        let of_steps = relevance(&steps, 1.0);
        let of_shots = relevance(&shots, 0.5);
        let sum: f32 = of_steps.iter().sum();
        let advantage: [f32; OCTAVES] = std::array::from_fn(|i| steps[i] - shots[i]);
        let usual = (0..OCTAVES)
            .map(|i| advantage[i] * of_steps[i])
            .sum::<f32>()
            / sum;
        let gains = std::array::from_fn(|i| {
            let special = 0.5 * (advantage[i] - usual);
            let gain = of_steps[i] * special + (1.0 - of_steps[i]) * of_shots[i] * ONLY_SHOTS;
            let most = if octave(i) < LOWEST_BOOST {
                0.0
            } else {
                MOST_BOOST
            };
            // Half decibels are as fine as anyone can hear.
            // Adding zero turns -0 into 0.
            (gain.clamp(MOST_CUT, most) * 2.0).round() / 2.0 + 0.0
        });
        let mut profile = Profile {
            leveling: base.leveling.max(strength.leveling()),
            ..Profile::octaves(gains)
        };
        for band in profile.bands.iter_mut().filter(|b| b.is_active()) {
            // Below what shots reach, but above most steps alone: their peaks are
            // up to this far above the average that is measured here.
            const PEAKS_DB: f32 = 10.0;
            let shots = measured(band, &self.shots) - Band::DYNAMIC_RANGE - 2.0;
            let steps = measured(band, &self.steps) + PEAKS_DB;
            *band = band.with_threshold(shots.max(steps).round());
        }
        if strength != Strength::Gentle {
            let after = profile.bands.partition_point(|b| b.freq < SHARPENER.freq);
            profile.bands.insert(after, SHARPENER);
        }
        profile
    }

    /// What a profile makes of the sounds, with all that belongs to it.
    pub fn change(&self, profile: &Profile) -> Change {
        /// The leveler follows peaks, which are about this far above the average.
        const PEAKS_DB: f32 = 10.0;
        let preamp = profile.effective_preamp_db();
        let change = |levels: &Levels| {
            let share = |band: &Band| band.share(measured(band, levels));
            let bands: Vec<_> = profile.bands.iter().map(|b| (b, share(b))).collect();
            let changed = std::array::from_fn(|i| {
                let response =
                    |(band, share): &(&Band, f32)| share * band.response_db(third(i), RATE as f32);
                let db: f32 = bands.iter().map(response).sum();
                levels[i] * 10f32.powf((db + preamp) / 10.0)
            });
            let raised =
                Leveler::gain_db(profile.leveling, decibels(changed.iter().sum()) + PEAKS_DB);
            loudness(&changed) + raised - loudness(levels)
        };
        Change {
            steps: change(&self.steps),
            shots: change(&self.shots),
        }
    }
}

/// Level that a dynamic band notices.
fn measured(band: &Band, levels: &Levels) -> f32 {
    let parts = levels.iter().enumerate();
    level_db(
        parts
            .map(|(i, power)| power * Detector::weight(band, third(i), RATE as f32))
            .sum(),
    )
}

/// Centre of a third octave in Hz.
fn third(index: usize) -> f32 {
    1000.0 * 2f32.powf((index as f32 - 16.0) / 3.0)
}

fn octave(index: usize) -> f32 {
    third(3 * index + 1)
}

fn octaves(levels: &Levels) -> [f32; OCTAVES] {
    std::array::from_fn(|i| decibels(levels[3 * i..][..3].iter().sum()))
}

fn decibels(power: f32) -> f32 {
    10.0 * power.max(1e-14).log10()
}

/// How the ear judges a frequency (IEC 61672), in dB.
fn a_weight(freq: f32) -> f32 {
    let f = freq * freq;
    let low = f + 20.6 * 20.6;
    let middle = ((f + 107.7 * 107.7) * (f + 737.9 * 737.9)).sqrt();
    let high = f + 12_194.0 * 12_194.0;
    2.0 + 20.0 * (12_194f32.powi(2) * f / low * f / middle / high).log10()
}

fn loudness(levels: &Levels) -> f32 {
    let weighted = levels.iter().enumerate();
    decibels(
        weighted
            .map(|(i, power)| power * 10f32.powf(a_weight(third(i)) / 10.0))
            .sum(),
    )
}

/// The spectrum over time.
fn spectra(audio: &[f32]) -> Vec<Levels> {
    const SIZE: usize = 4096;
    const HOP: usize = SIZE / 4;
    let fft = RealFftPlanner::new().plan_fft_forward(SIZE);
    let window: Vec<f32> = (0..SIZE)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / SIZE as f32).cos())
        .collect();
    // A sine at full scale has the power of one half. Half of the energy of the
    // window is lost, half of the spectrum is not calculated.
    let scale = 2.0 / (SIZE as f32).powi(2) / 0.375;
    let edge = 2f32.powf(1.0 / 6.0);
    let bins: [_; BANDS] = std::array::from_fn(|i| {
        let bin = |freq: f32| (freq * SIZE as f32 / RATE as f32).round() as usize;
        let first = bin(third(i) / edge);
        first..bin(third(i) * edge).clamp(first + 1, SIZE / 2)
    });
    let mut input = fft.make_input_vec();
    let mut output = fft.make_output_vec();
    let frames = audio.len() / 2;
    let starts = (0..frames.saturating_sub(SIZE - 1)).step_by(HOP);
    let spectrum = |start: usize| {
        let mut levels = [0.0; BANDS];
        for channel in 0..2 {
            let samples = audio[2 * start + channel..].iter().step_by(2);
            for ((x, sample), w) in input.iter_mut().zip(samples).zip(&window) {
                *x = sample * w;
            }
            fft.process(&mut input, &mut output)
                .expect("buffer sizes come from the plan");
            for (level, bins) in levels.iter_mut().zip(&bins) {
                let power: f32 = output[bins.clone()].iter().map(|c| c.norm_sqr()).sum();
                *level += 0.5 * scale * power;
            }
        }
        levels
    };
    starts.map(spectrum).collect()
}

/// Average of the loudest part, given as a share.
fn loudest(mut spectra: Vec<Levels>, share: f32) -> Levels {
    spectra.sort_by(|a, b| loudness(b).total_cmp(&loudness(a)));
    let count = ((spectra.len() as f32 * share) as usize).clamp(1, spectra.len().max(1));
    std::array::from_fn(|i| spectra.iter().take(count).map(|s| s[i]).sum::<f32>() / count as f32)
}

/// What is there most of the time.
fn middle(spectra: &[Levels]) -> Levels {
    std::array::from_fn(|i| {
        let mut powers: Vec<f32> = spectra.iter().map(|s| s[i]).collect();
        powers.sort_by(f32::total_cmp);
        powers.get(powers.len() / 2).copied().unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Band, Coeffs, Delay, FilterKind};

    /// Bursts of noise around a frequency, `every` that many seconds.
    fn bursts(freq: f32, level: f32, every: f32, decay: f32) -> Vec<f32> {
        let coeffs = |kind| Coeffs::new(&Band::new(kind, freq, 0.0, 0.7), RATE as f32);
        let filters = [coeffs(FilterKind::LowPass), coeffs(FilterKind::HighPass)];
        let mut delays = [Delay::default(); 2];
        let mut seed = 1u32;
        // Lower noise of this kind has less power.
        let level = level * (1000.0 / freq).sqrt();
        (0..4 * RATE)
            .flat_map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let mut x = seed as f64 / u32::MAX as f64 - 0.5;
                for (filter, delay) in filters.iter().zip(&mut delays) {
                    x = delay.tick(filter, x);
                }
                let t = (i as f32 / RATE as f32) % every;
                [x as f32 * level * (-t / decay).exp(); 2]
            })
            .collect()
    }

    fn mix(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().zip(b).map(|(a, b)| a + b).collect()
    }

    fn game(steps: f32, shots: f32) -> Recordings {
        let idle = bursts(200.0, 0.003, 100.0, 1e9);
        Recordings {
            steps: mix(&idle, &bursts(steps, 0.05, 0.4, 0.05)),
            shots: mix(&idle, &bursts(shots, 0.8, 0.2, 0.1)),
            idle,
        }
    }

    #[test]
    fn levels_are_right() {
        let sine: Vec<f32> = (0..RATE)
            .flat_map(|i| [(std::f32::consts::TAU * 1000.0 * i as f32 / RATE as f32).sin(); 2])
            .collect();
        let levels = middle(&spectra(&sine));
        assert!((loudness(&levels) + 3.0).abs() < 0.2, "{levels:?}");
        assert!(a_weight(1000.0).abs() < 0.1);
        assert!((a_weight(100.0) + 19.1).abs() < 0.2);
        assert!((octave(5) - 1000.0).abs() < 1.0 && (octave(0) - 31.0).abs() < 1.0);
    }

    #[test]
    fn steps_stand_out_with_the_suggestion() {
        for (steps, shots) in [(2000.0, 300.0), (500.0, 2500.0), (3000.0, 120.0)] {
            let found = Measurement::new(&game(steps, shots)).unwrap();
            let base = Profile {
                leveling: 0.2,
                ..Profile::flat()
            };
            let suggested = found.suggest(&base, Strength::Gentle);
            let gain = found.change(&suggested).gain_db() - found.change(&base).gain_db();
            assert!((2.0..12.0).contains(&gain), "{gain} {suggested:?}");
            assert_eq!(suggested.leveling, 0.2);
            let near = |freq: f32| {
                let distance = |b: &&Band| (b.freq / freq).log2().abs();
                let bands = suggested.bands.iter();
                bands
                    .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                    .unwrap()
                    .gain_db
            };
            assert!(near(steps) > near(shots) + 3.0, "{suggested:?}");
            // Steps alone are raised, but not lowered. Shots are the other way round.
            let recordings = game(steps, shots);
            for band in suggested.bands.iter().filter(|b| b.is_dynamic()) {
                let highest = |audio: &[f32]| {
                    let mut detector = Detector::new(RATE as f32);
                    detector.aim(band, RATE as f32);
                    let levels = audio.chunks(64).map(|part| {
                        detector.listen(part);
                        level_db(detector.power())
                    });
                    band.share(levels.fold(-120.0, f32::max))
                };
                let (alone, shot) = (highest(&recordings.steps), highest(&recordings.shots));
                if band.gain_db < 0.0 {
                    assert!(alone < 0.35 && shot > 0.6, "{band:?} {alone} {shot}");
                } else {
                    assert!(alone > 0.65, "{band:?} {alone}");
                }
            }
            for band in &suggested.bands {
                assert!((-6.0..=5.0).contains(&band.gain_db));
                assert!(band.freq < HIGHEST || band.gain_db == 0.0);
            }
        }
    }

    #[test]
    fn more_strength_does_more() {
        // As loud as real shots. Faint ones would be raised together with the steps.
        let mut recordings = game(2000.0, 300.0);
        recordings.shots.iter_mut().for_each(|x| *x *= 4.0);
        let found = Measurement::new(&recordings).unwrap();
        let base = Profile::flat();
        let [gentle, normal, strong] =
            [Strength::Gentle, Strength::Normal, Strength::Strong].map(|strength| {
                let suggested = found.suggest(&base, strength);
                found.change(&suggested)
            });
        assert!(normal.gain_db() > gentle.gain_db() + 3.0, "{normal:?}");
        assert!(strong.gain_db() > normal.gain_db() + 1.0, "{strong:?}");
        assert!(normal.steps > 2.0 && strong.steps > normal.steps + 2.0);
        assert!(normal.shots < 0.0 && strong.shots < 0.0, "{strong:?}");
        // More than the suggestion was chosen before.
        let base = Profile {
            leveling: 0.9,
            ..Profile::flat()
        };
        assert_eq!(found.suggest(&base, Strength::Normal).leveling, 0.9);
    }

    #[test]
    fn steps_become_sharper_unless_it_should_be_gentle() {
        let found = Measurement::new(&game(2000.0, 300.0)).unwrap();
        for (strength, count) in [
            (Strength::Gentle, 0),
            (Strength::Normal, 1),
            (Strength::Strong, 1),
        ] {
            let bands = found.suggest(&Profile::flat(), strength).bands;
            assert_eq!(bands.iter().filter(|b| **b == SHARPENER).count(), count);
            assert!(bands.is_sorted_by_key(|b| b.freq as u32));
        }
    }

    #[test]
    fn a_rumble_in_the_steps_is_not_raised() {
        let mut recordings = game(2000.0, 300.0);
        recordings.steps = mix(&recordings.steps, &bursts(62.0, 0.15, 0.4, 0.1));
        let found = Measurement::new(&recordings).unwrap();
        for strength in [Strength::Gentle, Strength::Normal, Strength::Strong] {
            let suggested = found.suggest(&Profile::flat(), strength);
            let low = suggested.bands.iter().filter(|b| b.freq < 100.0);
            assert!(low.into_iter().all(|b| b.gain_db <= 0.0), "{suggested:?}");
        }
    }

    #[test]
    fn equal_sounds_need_no_change() {
        let found = Measurement::new(&game(1000.0, 1000.0)).unwrap();
        let suggested = found.suggest(&Profile::flat(), Strength::Gentle);
        let gain = found.change(&suggested).gain_db();
        assert!((-0.5..1.5).contains(&gain), "{gain}");
    }

    #[test]
    fn useless_recordings_are_recognised() {
        let good = game(2000.0, 300.0);
        let flaw = |recordings: Recordings| Measurement::new(&recordings).unwrap_err();
        assert_eq!(flaw(Recordings::default()), Flaw::Silent);
        let still = Recordings {
            steps: good.idle.clone(),
            ..good.clone()
        };
        assert_eq!(flaw(still), Flaw::NoSteps);
        let peaceful = Recordings {
            shots: good.steps.clone(),
            ..good
        };
        assert_eq!(flaw(peaceful), Flaw::NoShots);
    }
}
