use realfft::num_complex::Complex32;

use crate::{
    Error, FRAME, VoicePrint,
    encoder::Encoder,
    follower::Follower,
    lock::{narrow, power},
    models,
    nn::Weights,
    speaker::{Fingerprint, SpeakerNet},
    stft::{Analyzer, Synthesizer},
    suppressor::Suppressor,
};

/// Speech that is kept, at 16 kHz.
const PHRASES: usize = 4;
const LENGTH: usize = PHRASES * Encoder::SAMPLES;
/// Frames before and after speech that are kept, so that words stay complete.
const MARGIN: usize = 10;
/// Frames for which a problem is reported after it was last seen.
const HOLD: usize = 100;

/// Learns the user's voice from a microphone signal.
///
/// Feed it audio while the user talks as they normally do until
/// [`progress`](Self::progress) reaches 1, then call [`finish`](Self::finish).
/// Pauses do not count, so the user can take breaks.
pub struct Enroller {
    /// Samples that do not fill a frame yet.
    input: Vec<f32>,
    analyzer: Analyzer,
    suppressor: Suppressor,
    clean: Vec<Complex32>,
    scaled: Vec<Complex32>,
    synthesizer: Synthesizer,
    /// Power of the newest frames, latest first.
    before: [f32; Suppressor::LOOKAHEAD + 1],
    signal: Signal,
    /// The denoised speech without long pauses, and the last frames of a pause.
    speech: Vec<f32>,
    pause: Vec<f32>,
}

/// Why the signal is not good enough at the moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalProblem {
    /// Hardly anything arrives: muted, too far away or the wrong device.
    TooQuiet,
    /// The background is too loud compared to the voice.
    TooNoisy,
    /// The input level is so high that the signal is distorted.
    Clipping,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EnrollError {
    /// [`Enroller::progress`] has not reached 1 yet.
    NotEnoughSpeech,
    /// The recording contains more than one voice.
    SeveralVoices,
}

impl std::fmt::Display for EnrollError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotEnoughSpeech => "not enough speech",
            Self::SeveralVoices => "more than one voice",
        })
    }
}

impl std::error::Error for EnrollError {}

impl Enroller {
    /// How much speech is needed, pauses not included.
    pub const SPEECH_SECONDS: f32 = LENGTH as f32 / 16_000.0;

    /// Loads the noise suppression, which takes some 50 ms.
    pub fn new() -> Result<Self, Error> {
        const NARROW: usize = Follower::BINS - 1;
        Ok(Self {
            input: Vec::with_capacity(FRAME * 8),
            analyzer: Analyzer::new(FRAME),
            suppressor: Suppressor::new(),
            clean: vec![Complex32::ZERO; Suppressor::BINS],
            scaled: vec![Complex32::ZERO; Follower::BINS],
            synthesizer: Synthesizer::new(NARROW),
            before: Default::default(),
            signal: Signal {
                silent: HOLD,
                since_clipping: HOLD,
                since_noise: HOLD,
                ..Signal::default()
            },
            speech: Vec::with_capacity(LENGTH + (MARGIN + 1) * NARROW),
            pause: Vec::with_capacity((MARGIN + 1) * NARROW),
        })
    }

    /// Takes any amount of microphone audio. This is fast enough for an audio
    /// thread.
    pub fn push(&mut self, samples: &[f32]) {
        let good = |x: &f32| {
            if x.is_finite() {
                x.clamp(-8.0, 8.0)
            } else {
                0.0
            }
        };
        self.input.extend(samples.iter().map(good));
        let pending = std::mem::take(&mut self.input);
        let mut frames = pending.chunks_exact(FRAME);
        frames.by_ref().for_each(|frame| self.frame(frame));
        self.input.extend_from_slice(frames.remainder());
    }

    fn frame(&mut self, input: &[f32]) {
        let noisy = self.analyzer.run(input);
        self.suppressor.run(noisy, &mut self.clean);
        let clipped = input.iter().filter(|x| x.abs() > 0.985).count() > 1;
        self.before.rotate_right(1);
        self.before[0] = power(noisy);
        self.signal.watch(
            clipped,
            self.before[Suppressor::LOOKAHEAD],
            power(&self.clean),
        );
        let clean = narrow(&mut self.synthesizer, &mut self.scaled, &self.clean);
        if self.signal.problem().is_some() {
            self.pause.clear();
        } else if self.signal.silent <= MARGIN {
            self.speech.append(&mut self.pause);
            self.speech.extend_from_slice(clean);
            self.speech.truncate(LENGTH);
        } else {
            let limit = (MARGIN - 1) * clean.len();
            self.pause.drain(..self.pause.len().saturating_sub(limit));
            self.pause.extend_from_slice(clean);
        }
    }

    /// Share of the needed speech that has been collected, 0 to 1.
    pub fn progress(&self) -> f32 {
        self.speech.len() as f32 / LENGTH as f32
    }

    /// What is wrong with the signal at the moment. Audio with a problem does not
    /// count as progress.
    pub fn problem(&self) -> Option<SignalProblem> {
        self.signal.problem()
    }

    /// Creates the voice print. This takes some 100 ms, so do not call it from an
    /// audio or UI thread. Without enough speech the enroller can be used further,
    /// after more than one voice it takes a new one.
    pub fn finish(&self) -> Result<VoicePrint, EnrollError> {
        if self.speech.len() < LENGTH {
            return Err(EnrollError::NotEnoughSpeech);
        }
        let network = SpeakerNet::new(&Weights::new(models::SPEAKER));
        let phrases = self.speech.chunks_exact(Encoder::SAMPLES);
        let voices: Vec<Fingerprint> = phrases.map(|phrase| network.run(phrase)).collect();
        if !alike(&voices) {
            return Err(EnrollError::SeveralVoices);
        }
        Ok(VoicePrint::new(&self.speech))
    }
}

/// Judges the quality of the microphone signal. All power is that of the voice
/// band, so rumble does not count.
#[derive(Default)]
struct Signal {
    /// Frames since the last speech, the last clipping and the last noise that
    /// was too loud.
    silent: usize,
    since_clipping: usize,
    since_noise: usize,
    /// Loudest recent speech.
    peak: f32,
    /// Frames of speech so far.
    heard: usize,
    /// Usual power of speech and of what the suppressor removes from it.
    voice: f32,
    noise: f32,
}

impl Signal {
    fn watch(&mut self, clipped: bool, before: f32, after: f32) {
        self.since_clipping = if clipped { 0 } else { self.since_clipping + 1 };
        self.peak = (self.peak * 0.999).max(after);
        let speaking = after > (self.peak * 1e-3).max(1e-7);
        self.silent = if speaking { 0 } else { self.silent + 1 };
        if speaking {
            self.heard += 1;
            self.voice += 0.02 * (after - self.voice);
            self.noise += 0.02 * (before - after - self.noise);
        }
        // Louder noise leaves traces in the voice.
        const DISTANCE: f32 = 2.0;
        let noisy = self.heard > 50 && self.noise * DISTANCE > self.voice;
        self.since_noise = if noisy { 0 } else { self.since_noise + 1 };
    }

    fn problem(&self) -> Option<SignalProblem> {
        const QUIET: f32 = 3e-6;
        if self.since_clipping < HOLD {
            Some(SignalProblem::Clipping)
        } else if self.silent >= HOLD || self.voice < QUIET {
            Some(SignalProblem::TooQuiet)
        } else if self.since_noise < HOLD {
            Some(SignalProblem::TooNoisy)
        } else {
            None
        }
    }
}

/// Whether all phrases can come from the same person.
fn alike(voices: &[Fingerprint]) -> bool {
    // Phrases of the same recording rarely get below 0.5, those of two people
    // rarely above 0.3.
    const LEAST: f32 = 0.35;
    let mut pairs = (0..voices.len()).flat_map(|i| (0..i).map(move |j| (i, j)));
    pairs.all(|(i, j)| voices[i].similarity(&voices[j]) > LEAST)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::{CHILD, MAN, noise, speech};

    /// The problem that was reported most of the time.
    fn main_problem(samples: &[f32]) -> Option<SignalProblem> {
        let mut enroller = Enroller::new().unwrap();
        let mut seen = Vec::new();
        for block in samples.chunks(FRAME) {
            enroller.push(block);
            seen.push(enroller.problem());
        }
        let count = |problem: &Option<SignalProblem>| seen.iter().filter(|x| *x == problem).count();
        let candidates = [
            None,
            Some(SignalProblem::TooQuiet),
            Some(SignalProblem::TooNoisy),
            Some(SignalProblem::Clipping),
        ];
        candidates.into_iter().max_by_key(count).unwrap()
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "the networks need an optimised build")]
    fn names_what_is_wrong_with_the_signal() {
        let good = speech(MAN, 3.0, 48_000.0);
        let louder =
            |gain: f32| -> Vec<f32> { good.iter().map(|x| (x * gain).clamp(-1.0, 1.0)).collect() };
        let noisy: Vec<f32> = good
            .iter()
            .zip(noise(good.len()))
            .map(|(x, n)| x + 20.0 * n)
            .collect();
        assert_eq!(main_problem(&good), None);
        assert_eq!(main_problem(&louder(4.0)), Some(SignalProblem::Clipping));
        assert_eq!(main_problem(&louder(0.002)), Some(SignalProblem::TooQuiet));
        assert_eq!(main_problem(&noisy), Some(SignalProblem::TooNoisy));
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "the networks need an optimised build")]
    fn needs_enough_speech_of_a_single_person() {
        let mut enroller = Enroller::new().unwrap();
        assert_eq!(enroller.progress(), 0.0);
        enroller.push(&speech(MAN, 7.0, 48_000.0));
        let half = enroller.progress();
        assert!((0.4..0.6).contains(&half), "{half}");
        // Silence is no progress, except for the end of the last word.
        enroller.push(&vec![0.0; 96_000]);
        assert!(enroller.progress() < half + 0.02);
        assert_eq!(enroller.finish(), Err(EnrollError::NotEnoughSpeech));
        enroller.push(&speech(CHILD, 7.0, 48_000.0));
        assert_eq!(enroller.progress(), 1.0);
        assert_eq!(enroller.finish(), Err(EnrollError::SeveralVoices));
    }
}
