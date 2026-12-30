//! Evens out how the voice sounds and how loud it is, after everything else has
//! been removed from the signal. Adds no delay.

use eq_core::{Band, Coeffs, Delay, FilterKind};
use realfft::num_complex::Complex32;

use crate::{FRAME, SAMPLE_RATE, Tone, VoiceConfig, level::decibels, stft::Analyzer};

/// Bands of the tone filters: one below the voice, then one per octave.
const FILTERS: [(FilterKind, f32, f32); OCTAVES + 1] = [
    (FilterKind::LowShelf, 60.0, 0.71),
    (FilterKind::Peak, 125.0, 1.0),
    (FilterKind::Peak, 250.0, 1.0),
    (FilterKind::Peak, 500.0, 1.0),
    (FilterKind::Peak, 1000.0, 1.0),
    (FilterKind::Peak, 2000.0, 1.0),
    (FilterKind::Peak, 4000.0, 1.0),
    (FilterKind::HighShelf, 7000.0, 0.71),
];
const OCTAVES: usize = 7;
/// Gain below the voice, there is only rumble.
const RUMBLE_DB: f32 = -9.0;

const CLEAR: Gains = [RUMBLE_DB, -2.0, -2.5, 0.0, 0.0, 2.0, 3.0, 1.5];
const WARM: Gains = [RUMBLE_DB, 2.0, 1.5, 0.0, 0.0, -1.0, -1.5, -2.0];

/// Level of the octaves from 125 Hz to 8 kHz in average speech, from the long-term
/// spectrum of Byrne et al. (1994).
const USUAL: [f32; OCTAVES] = [61.3, 64.6, 66.4, 59.6, 54.7, 50.5, 48.6];
/// How far the correction may go. High voices have nothing at 125 Hz, and the
/// highest octave is where hiss and sharp consonants are.
const LIMITS: [(f32, f32); OCTAVES] = [
    (-6.0, 2.0),
    (-6.0, 4.0),
    (-4.0, 4.0),
    (-4.0, 4.0),
    (-4.0, 4.0),
    (-6.0, 6.0),
    (-6.0, 4.0),
];
/// Voices differ, so only a part of the difference is a fault.
const CORRECTION: f32 = 0.6;

/// Level of speech without its pauses, as in most voice calls.
const TARGET_DB: f32 = -20.0;
const GAIN_DB: std::ops::RangeInclusive<f32> = -12.0..=24.0;
/// What is left of the background does not get louder than this.
pub(crate) const BACKGROUND_DB: f32 = -50.0;
/// Highest sample.
const CEILING: f32 = 0.89;

type Gains = [f32; FILTERS.len()];

pub(crate) struct Finisher {
    tone: Tone,
    leveling: bool,
    learned: Learned,
    analyzer: Analyzer,
    filters: [(Coeffs, Delay); FILTERS.len()],
    /// Gain of the limiter.
    limit: f32,
}

/// What is known about the voice. It stays true for the next signal from the same
/// microphone.
#[derive(Clone, Copy, Debug)]
pub struct Learned {
    /// Level of the background with this much noise removal.
    floor_db: f32,
    suppression: f32,
    /// Frames of speech in a row.
    speaking: u32,
    /// Frames of speech so far.
    heard: u32,
    /// Mean power of speech, all of it and per octave.
    power: f32,
    octaves: [f32; OCTAVES],
    gain_db: f32,
    gains: Gains,
}

impl Default for Learned {
    fn default() -> Self {
        Self {
            floor_db: f32::INFINITY,
            suppression: 1.0,
            speaking: 0,
            heard: 0,
            power: 0.0,
            octaves: [0.0; OCTAVES],
            gain_db: 0.0,
            gains: [0.0; FILTERS.len()],
        }
    }
}

impl Finisher {
    pub(crate) fn new() -> Self {
        let flat = Band::new(FilterKind::Peak, 1000.0, 0.0, 1.0);
        let filter = (Coeffs::new(&flat, SAMPLE_RATE as f32), Delay::default());
        Self {
            tone: Tone::Off,
            leveling: false,
            learned: Learned::default(),
            analyzer: Analyzer::new(FRAME),
            filters: [filter; FILTERS.len()],
            limit: 1.0,
        }
    }

    pub(crate) fn set_config(&mut self, config: &VoiceConfig) {
        (self.tone, self.leveling) = (config.tone, config.leveling);
        self.learned.expect(config.suppression);
    }

    pub(crate) fn learned(&self) -> Learned {
        self.learned
    }

    pub(crate) fn recall(&mut self, learned: Learned) {
        let suppression = self.learned.suppression;
        self.learned = learned;
        self.learned.expect(suppression);
        self.design();
    }

    pub(crate) fn run(&mut self, frame: &mut [f32]) {
        let measures = self.leveling || self.tone == Tone::Auto;
        let is_speech = measures && {
            let spectrum = self.analyzer.run(frame);
            self.learned.watch(spectrum)
        };
        let filtered = self.filter(frame);
        let amplified = self.amplify(frame, is_speech);
        if filtered || amplified || self.limit < 1.0 {
            self.limit(frame);
        }
    }

    /// Returns whether anything was changed.
    fn filter(&mut self, frame: &mut [f32]) -> bool {
        let wanted = match self.tone {
            Tone::Off => [0.0; FILTERS.len()],
            Tone::Clear => CLEAR,
            Tone::Warm => WARM,
            Tone::Auto => self.learned.correction(),
        };
        let gains = &mut self.learned.gains;
        if *gains != wanted {
            for (gain, wanted) in gains.iter_mut().zip(wanted) {
                *gain += 0.03 * (wanted - *gain);
                if (wanted - *gain).abs() < 0.02 {
                    *gain = wanted;
                }
            }
            self.design();
        }
        if self.learned.gains == [0.0; FILTERS.len()] {
            self.filters
                .iter_mut()
                .for_each(|(_, delay)| *delay = Delay::default());
            return false;
        }
        for (coeffs, delay) in &mut self.filters {
            for x in frame.iter_mut() {
                *x = delay.tick(coeffs, *x as f64) as f32;
            }
            delay.settle();
        }
        true
    }

    fn design(&mut self) {
        let bands = FILTERS.iter().zip(&self.learned.gains);
        for ((coeffs, _), ((kind, freq, q), gain)) in self.filters.iter_mut().zip(bands) {
            *coeffs = Coeffs::new(&Band::new(*kind, *freq, *gain, *q), SAMPLE_RATE as f32);
        }
    }

    /// Returns whether anything was changed.
    fn amplify(&mut self, frame: &mut [f32], is_speech: bool) -> bool {
        let learned = &mut self.learned;
        let before = learned.gain_db;
        if !self.leveling {
            learned.gain_db *= 0.95;
            if learned.gain_db.abs() < 0.02 {
                learned.gain_db = 0.0;
            }
        } else if is_speech {
            learned.gain_db += learned.gain_step();
        }
        if before == 0.0 && learned.gain_db == 0.0 {
            return false;
        }
        let [from, to] = [before, learned.gain_db].map(eq_core::db_to_gain);
        let step = (to - from) / frame.len() as f32;
        for (i, x) in frame.iter_mut().enumerate() {
            *x *= from + step * (i + 1) as f32;
        }
        true
    }

    /// Turns down single peaks. The ramp ends where the loudest sample is.
    fn limit(&mut self, frame: &mut [f32]) {
        const RAMP: usize = 96;
        let (at, peak) = frame
            .iter()
            .map(|x| x.abs())
            .enumerate()
            .fold((0, 0.0), |max, x| if x.1 > max.1 { x } else { max });
        let free = self.limit + 0.1 * (1.0 - self.limit);
        let free = if free > 0.999 { 1.0 } else { free };
        let wanted = if peak * free > CEILING {
            CEILING / peak
        } else {
            free
        };
        let (start, length) = if wanted < self.limit {
            let start = at.saturating_sub(RAMP);
            (start, at - start + 1)
        } else {
            (0, frame.len())
        };
        let step = (wanted - self.limit) / length as f32;
        for (i, x) in frame.iter_mut().enumerate() {
            let done = (i + 1).saturating_sub(start).min(length);
            // An earlier peak can meet the ramp too soon.
            *x = (*x * (self.limit + step * done as f32)).clamp(-CEILING, CEILING);
        }
        self.limit = wanted;
    }
}

impl Learned {
    /// Starts over with the background when the noise removal has changed. With the
    /// old level louder noise would count as speech for a long time.
    fn expect(&mut self, suppression: f32) {
        if self.suppression != suppression {
            self.suppression = suppression;
            self.floor_db = f32::INFINITY;
        }
    }

    /// Takes the spectrum of a frame and returns whether it is speech.
    fn watch(&mut self, spectrum: &[Complex32]) -> bool {
        const SCALE: f32 = 1.0 / (FRAME * FRAME) as f32;
        let power = |from: usize, to: usize| {
            spectrum[from..to].iter().map(|x| x.norm_sqr()).sum::<f32>() * SCALE
        };
        // From 100 Hz to 8 kHz in steps of 50 Hz.
        let now = power(2, 160);
        let level = decibels(now);
        // Nothing at all, like before the first sound, says nothing about the
        // background.
        if level < -90.0 {
            self.speaking = 0;
            return false;
        }
        // Falls at once and rises by 2 dB per second.
        self.floor_db = (self.floor_db + 0.02).min(level);
        if level < (self.floor_db + 12.0).max(-55.0) {
            self.speaking = 0;
            return false;
        }
        self.speaking += 1;
        // Clicks are shorter.
        if self.speaking < 4 {
            return false;
        }
        self.heard = self.heard.saturating_add(1);
        let share = |frames: u32| 1.0 / self.heard.min(frames) as f32;
        self.power += share(300) * (now - self.power);
        let share = share(2000);
        for (i, octave) in self.octaves.iter_mut().enumerate() {
            // 125 Hz is bin 2.5, the borders are half an octave away.
            let border = |i: usize| (2.5 * 2f32.powf(i as f32 - 0.5)).round() as usize;
            *octave += share * (power(border(i), border(i + 1)) - *octave);
        }
        true
    }

    /// Tone gains that bring the voice closer to an average one.
    fn correction(&self) -> Gains {
        let mut gains = [0.0; FILTERS.len()];
        if self.heard == 0 {
            return gains;
        }
        gains[0] = RUMBLE_DB;
        let difference: [f32; OCTAVES] =
            std::array::from_fn(|i| USUAL[i] - decibels(self.octaves[i]));
        // Where most of the voice is, so that it does not get louder.
        let middle = difference[2..5].iter().sum::<f32>() / 3.0;
        let trust = self.heard as f32 / (self.heard as f32 + 100.0);
        for (i, gain) in gains[1..].iter_mut().enumerate() {
            let (least, most) = LIMITS[i];
            *gain = trust * (CORRECTION * (difference[i] - middle)).clamp(least, most);
        }
        gains
    }

    /// Change of the gain during a frame of speech.
    fn gain_step(&self) -> f32 {
        // Less than a word says nothing.
        if self.heard < 30 {
            return 0.0;
        }
        let quiet_enough = (BACKGROUND_DB - self.floor_db).max(0.0);
        let wanted = (TARGET_DB - decibels(self.power))
            .clamp(*GAIN_DB.start(), *GAIN_DB.end())
            .min(quiet_enough);
        let missing = wanted - self.gain_db;
        // Large differences are those of the microphone, small ones are how
        // people speak.
        let up = if missing > 6.0 { 0.12 } else { 0.03 };
        missing.clamp(-0.12, up)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::{MAN, noise, speech};

    fn finisher(tone: Tone, leveling: bool) -> Finisher {
        let mut finisher = Finisher::new();
        finisher.set_config(&VoiceConfig {
            tone,
            leveling,
            ..VoiceConfig::default()
        });
        finisher
    }

    fn run(finisher: &mut Finisher, input: &[f32]) -> Vec<f32> {
        let mut output = input[..input.len() / FRAME * FRAME].to_vec();
        output.chunks_mut(FRAME).for_each(|x| finisher.run(x));
        output
    }

    /// Level of the loud half of the frames.
    fn speech_level(x: &[f32]) -> f32 {
        let mut powers: Vec<f32> = x
            .chunks(FRAME)
            .map(|x| x.iter().map(|x| x * x).sum::<f32>() / FRAME as f32)
            .collect();
        powers.sort_by(f32::total_cmp);
        let loud = &powers[powers.len() / 2..];
        decibels(loud.iter().sum::<f32>() / loud.len() as f32)
    }

    fn scaled(x: &[f32], gain: f32) -> Vec<f32> {
        x.iter().map(|x| x * gain).collect()
    }

    #[test]
    fn changes_nothing_when_it_is_off() {
        let input = speech(MAN, 2.0, 48_000.0);
        assert_eq!(run(&mut finisher(Tone::Off, false), &input), input);
        // Also after it was on.
        let mut f = finisher(Tone::Clear, true);
        run(&mut f, &input);
        f.set_config(&VoiceConfig::default());
        run(&mut f, &input);
        assert_eq!(run(&mut f, &input), input);
    }

    #[test]
    fn quiet_and_loud_voices_end_up_equally_loud() {
        let input = speech(MAN, 14.0, 48_000.0);
        let levels = [0.2, 0.5, 1.5].map(|gain| {
            let out = run(&mut finisher(Tone::Off, true), &scaled(&input, gain));
            assert!(out.iter().all(|x| x.abs() <= CEILING));
            speech_level(&out[480_000..])
        });
        for level in levels {
            assert!((level - levels[1]).abs() < 1.5, "{levels:?}");
            assert!((level - TARGET_DB).abs() < 3.0, "{levels:?}");
        }
    }

    #[test]
    fn pauses_and_background_noise_are_not_amplified() {
        let mut f = finisher(Tone::Off, true);
        run(&mut f, &scaled(&speech(MAN, 5.0, 48_000.0), 0.1));
        run(&mut f, &[0.0; 960]);
        let gain = f.learned.gain_db;
        assert!(gain > 10.0, "{gain}");
        run(&mut f, &[0.0; 48_000]);
        run(&mut f, &scaled(&noise(480_000), 0.05));
        assert_eq!(f.learned.gain_db, gain);
        // Noise alone at a level where speech would be, after a silent start.
        let mut f = finisher(Tone::Off, true);
        run(&mut f, &[0.0; 48_000]);
        run(&mut f, &noise(480_000));
        assert_eq!(f.learned.gain_db, 0.0);
    }

    #[test]
    fn a_shout_is_turned_down_without_a_jump() {
        let quiet = scaled(&speech(MAN, 5.0, 48_000.0), 0.1);
        let mut f = finisher(Tone::Off, true);
        run(&mut f, &quiet);
        let tone = |i: usize| (i as f32 * std::f32::consts::TAU * 200.0 / 48_000.0).sin();
        let shout: Vec<f32> = (0..9600).map(|i| 0.5 * tone(i)).collect();
        let out = run(&mut f, &shout);
        assert!(out.iter().all(|x| x.abs() <= CEILING));
        let steepest = out
            .windows(2)
            .map(|x| (x[1] - x[0]).abs())
            .fold(0.0, f32::max);
        assert!(steepest < 0.2, "{steepest}");
    }

    #[test]
    fn a_dull_microphone_gets_clearer_and_a_thin_one_fuller() {
        let input = speech(MAN, 12.0, 48_000.0);
        let coloured = |kind, freq, gain| {
            let coeffs = Coeffs::new(&Band::new(kind, freq, gain, 0.71), 48_000.0);
            let mut delay = Delay::default();
            let tick = |x: &f32| delay.tick(&coeffs, *x as f64) as f32;
            input.iter().map(tick).collect::<Vec<f32>>()
        };
        let gains = |x: &[f32]| {
            let mut f = finisher(Tone::Auto, false);
            run(&mut f, x);
            f.learned.gains
        };
        let dull = gains(&coloured(FilterKind::HighShelf, 2500.0, -9.0));
        let sharp = gains(&coloured(FilterKind::HighShelf, 2500.0, 9.0));
        let thin = gains(&coloured(FilterKind::LowShelf, 350.0, -9.0));
        let boomy = gains(&coloured(FilterKind::LowShelf, 350.0, 9.0));
        assert!(dull[6] > sharp[6] + 3.0, "{dull:?} {sharp:?}");
        assert!(thin[2] > boomy[2] + 3.0, "{thin:?} {boomy:?}");
        for gains in [dull, sharp, thin, boomy] {
            for (gain, (least, most)) in gains[1..].iter().zip(LIMITS) {
                assert!((least..=most).contains(gain));
            }
        }
    }

    #[test]
    fn the_tone_changes_without_clicks() {
        let hum: Vec<f32> = (0..24_000)
            .map(|i| (i as f32 * std::f32::consts::TAU * 200.0 / 48_000.0).sin() * 0.2)
            .collect();
        let mut f = Finisher::new();
        let mut out = Vec::new();
        for tone in [Tone::Off, Tone::Clear, Tone::Warm, Tone::Off] {
            f.tone = tone;
            out.extend(run(&mut f, &hum));
        }
        let steepest = |x: &[f32]| {
            x.windows(2)
                .map(|x| (x[1] - x[0]).abs())
                .fold(0.0, f32::max)
        };
        assert!(steepest(&out) < 1.35 * steepest(&hum));
    }
}
