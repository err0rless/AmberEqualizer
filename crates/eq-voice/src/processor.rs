use realfft::num_complex::Complex32;

use crate::{
    Error, FRAME, VoiceConfig,
    helper::{Helper, Job, Outcome, Waste},
    lock::{Lock, power},
    stft::{Analyzer, Synthesizer},
    suppressor::Suppressor,
};

/// Look-ahead of the networks, and the second half of a window.
const LATENCY: usize = (Suppressor::LOOKAHEAD + 1) * FRAME;

/// Cleans up a live microphone signal. It is meant to be owned by an audio
/// thread: `process` never waits for another thread.
pub struct VoiceProcessor {
    config: VoiceConfig,
    /// Samples that do not fill a frame yet.
    input: Vec<f32>,
    /// The newest frames, latest first.
    past: [[f32; FRAME]; LATENCY / FRAME + 1],
    analyzer: Analyzer,
    /// The newest spectra of the input, latest first.
    recent: [Vec<Complex32>; Suppressor::LOOKAHEAD + 1],
    suppressor: Suppressor,
    clean: Vec<Complex32>,
    /// Gain of the unprocessed signal that is mixed in.
    dry: f32,
    lock: Option<Box<Lock>>,
    /// Locks that the helper has not delivered yet. Only the last one counts.
    awaited: usize,
    gains: Vec<f32>,
    helper: Helper,
    mixed: Vec<Complex32>,
    synthesizer: Synthesizer,
    /// Whether nothing was changed in the last frame.
    untouched: bool,
    meter: Meter,
    state: VoiceState,
}

/// What the processor is doing right now, for meters and indicators.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoiceState {
    /// Probability that somebody is speaking, 0 to 1.
    pub speech: f32,
    /// How much quieter the output is than the input, in dB from 0 up.
    pub reduction_db: f32,
    pub lock: LockState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LockState {
    /// Switched off, or there is no voice print.
    #[default]
    Off,
    /// A new voice print is being prepared. Until then every voice passes.
    Starting,
    /// Nobody is speaking.
    Idle,
    /// The user is speaking.
    Open,
    /// Somebody else is speaking and is held back.
    Closed,
}

impl VoiceProcessor {
    /// Loads the networks, which takes some 50 ms.
    pub fn new(config: &VoiceConfig) -> Result<Self, Error> {
        let helper = Helper::start().map_err(|e| Error(format!("cannot start a thread: {e}")))?;
        let silence = || vec![Complex32::ZERO; Suppressor::BINS];
        let mut processor = Self {
            config: VoiceConfig::default(),
            input: Vec::with_capacity(FRAME * 8),
            past: [[0.0; FRAME]; LATENCY / FRAME + 1],
            analyzer: Analyzer::new(FRAME),
            recent: std::array::from_fn(|_| silence()),
            suppressor: Suppressor::new(),
            clean: silence(),
            dry: 0.0,
            lock: None,
            awaited: 0,
            gains: vec![1.0; Suppressor::BINS],
            helper,
            mixed: silence(),
            synthesizer: Synthesizer::new(FRAME),
            untouched: false,
            meter: Meter::default(),
            state: VoiceState::default(),
        };
        processor.set_config(config);
        processor.dry = processor.dry_gain();
        Ok(processor)
    }

    /// Applies new settings without a click. All of them can change at any time.
    /// A new voice print takes effect as soon as it has been prepared in the
    /// background.
    pub fn set_config(&mut self, config: &VoiceConfig) {
        if self.config == *config {
            return;
        }
        let before = std::mem::replace(&mut self.config, config.clone().sanitized());
        let print = self.config.locked_to();
        if print != before.locked_to() {
            self.state.lock = LockState::Off;
            if let Some(print) = print {
                self.state.lock = LockState::Starting;
                self.awaited += 1;
                self.helper.give(Job::Prepare(print.clone()));
            }
            if let Some(lock) = self.lock.take() {
                self.helper.give(Job::Discard(Waste::Lock(lock)));
            }
        }
        if let Some(lock) = &mut self.lock {
            lock.set_strictness(self.config.strictness);
        }
    }

    /// Delay of the output in samples. It never changes.
    pub fn latency(&self) -> usize {
        LATENCY
    }

    pub fn state(&self) -> VoiceState {
        self.state
    }

    /// Takes any amount of audio and appends what is ready to `output`.
    ///
    /// The output comes in whole frames of [`FRAME`] samples, so blocks that are
    /// a multiple of that return as much as they put in.
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        // A single bad sample would stay in the memory of the networks forever.
        let good = |x: &f32| {
            if x.is_finite() {
                x.clamp(-8.0, 8.0)
            } else {
                0.0
            }
        };
        self.input.extend(input.iter().map(good));
        let pending = std::mem::take(&mut self.input);
        let mut frames = pending.chunks_exact(FRAME);
        for frame in &mut frames {
            while let Some(outcome) = self.helper.take() {
                self.receive(outcome);
            }
            output.extend_from_slice(self.frame(frame));
        }
        let rest = pending.len() - frames.remainder().len();
        self.input = pending;
        self.input.drain(..rest);
    }

    /// Waits until the work in the background is done: preparing a new voice print
    /// and telling who has just been speaking.
    fn wait(&mut self) {
        self.helper.give(Job::Report);
        while let Some(outcome) = self.helper.wait() {
            self.receive(outcome);
        }
    }

    fn receive(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Ready(mut lock) => {
                self.awaited -= 1;
                // The settings may have changed in the meantime.
                if self.awaited == 0 && self.config.locked_to().is_some() {
                    lock.set_strictness(self.config.strictness);
                    self.state.lock = LockState::Idle;
                    self.lock = Some(lock);
                } else {
                    self.helper.give(Job::Discard(Waste::Lock(lock)));
                }
            }
            Outcome::Identified(question, voice) => {
                if let Some(lock) = &mut self.lock {
                    lock.answer(question, &voice);
                }
            }
            Outcome::Learned(mut voice) => {
                if let Some(lock) = &mut self.lock {
                    voice = lock.learned(voice);
                }
                self.helper.give(Job::Discard(Waste::Voice(voice)));
            }
            Outcome::Done => {}
        }
    }

    fn dry_gain(&self) -> f32 {
        (1.0 - self.config.suppression).powi(2)
    }

    /// Processes the next frame and returns one from `LATENCY` samples ago.
    fn frame(&mut self, input: &[f32]) -> &[f32] {
        self.past.rotate_right(1);
        self.past[0].copy_from_slice(input);
        self.recent.rotate_right(1);
        self.recent[0].copy_from_slice(self.analyzer.run(input));
        let noisy = &self.recent[Suppressor::LOOKAHEAD];

        // The frames overlap, so steps from one to the next are inaudible.
        let target = self.dry_gain();
        self.dry += 0.2 * (target - self.dry);
        if (target - self.dry).abs() < 1e-3 {
            self.dry = target;
        }
        if self.dry == 1.0 && self.lock.is_none() {
            self.meter = Meter::default();
            self.state.speech = 0.0;
            self.state.reduction_db = 0.0;
            let output = self.synthesizer.run(noisy);
            // Without the overlap of the last change there is nothing to compute.
            return if std::mem::replace(&mut self.untouched, true) {
                &self.past[LATENCY / FRAME]
            } else {
                output
            };
        }
        self.untouched = false;
        self.suppressor.run(&self.recent[0], &mut self.clean);
        for ((y, x), clean) in self.mixed.iter_mut().zip(noisy).zip(&self.clean) {
            *y = clean + (x - clean) * self.dry;
        }
        if let Some(lock) = &mut self.lock {
            lock.run(input, noisy, &self.clean, &mut self.gains);
            for (y, gain) in self.mixed.iter_mut().zip(&self.gains) {
                *y *= *gain;
            }
            if let Some(question) = lock.question() {
                self.helper.give(Job::Identify(question));
            }
            if let Some(speech) = lock.lesson() {
                self.helper.give(Job::Learn(speech));
            }
            self.state.lock = lock.state();
        }
        self.meter.run(noisy, &self.clean, &self.mixed);
        self.state.speech = self.meter.speech;
        self.state.reduction_db = self.meter.reduction_db();
        self.synthesizer.run(&self.mixed)
    }
}

/// Cleans a whole recording and removes the delay.
///
/// The result is what somebody would have heard live. A [`VoiceProcessor`] that is
/// fed faster than in real time would decide differently, because the speaker lock
/// gets its answers from another thread.
pub fn process_recording(config: &VoiceConfig, input: &[f32]) -> Result<Vec<f32>, Error> {
    /// Frames until the answers would have arrived.
    const PATIENCE: usize = 4;
    let mut processor = VoiceProcessor::new(config)?;
    let mut output = Vec::with_capacity(input.len() + LATENCY + FRAME);
    let rest = [0.0; LATENCY + FRAME];
    for (i, block) in input.chunks(FRAME).chain(rest.chunks(FRAME)).enumerate() {
        if i % PATIENCE == 0 {
            processor.wait();
        }
        processor.process(block, &mut output);
    }
    output.drain(..LATENCY);
    output.truncate(input.len());
    Ok(output)
}

/// Smoothed levels for the display.
#[derive(Default)]
struct Meter {
    /// Power before and after.
    input: f32,
    output: f32,
    /// Loudest recent voice.
    peak: f32,
    speech: f32,
}

impl Meter {
    fn run(&mut self, noisy: &[Complex32], clean: &[Complex32], mixed: &[Complex32]) {
        self.input += 0.1 * (power(noisy) - self.input);
        self.output += 0.1 * (power(mixed) - self.output);
        // The suppressor leaves nearly nothing but speech.
        let voice = power(clean);
        self.peak = (self.peak * 0.9995).max(voice);
        const FAINT: f32 = 1e-7;
        const RANGE: f32 = 1e-3;
        let above_db = 10.0 * (voice / (self.peak * RANGE).max(FAINT) + 1e-6).log10();
        self.speech += 0.3 * ((above_db / 10.0).clamp(0.0, 1.0) - self.speech);
    }

    fn reduction_db(&self) -> f32 {
        const SILENCE: f32 = 1e-9;
        const MOST: f32 = 60.0;
        let ratio = (self.input + SILENCE) / (self.output + SILENCE);
        (10.0 * ratio.log10()).clamp(0.0, MOST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Enroller, VoicePrint,
        signals::{CHILD, MAN, noise, speech, voice},
    };

    fn run(p: &mut VoiceProcessor, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        input.chunks(480).for_each(|x| p.process(x, &mut out));
        out
    }

    fn level(x: &[f32]) -> f32 {
        10.0 * (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32 + 1e-12).log10()
    }

    #[test]
    fn can_move_to_an_audio_thread() {
        fn assert_send<T: Send>() {}
        assert_send::<VoiceProcessor>();
    }

    #[test]
    fn without_suppression_the_signal_is_only_delayed() {
        let config = VoiceConfig {
            suppression: 0.0,
            ..VoiceConfig::default()
        };
        let mut p = VoiceProcessor::new(&config).unwrap();
        let input = voice(1.0, 48_000.0);
        let mut out = Vec::new();
        let mut rest = &input[..];
        for size in [1, 479, 480, 481, 7, 1024, 4000].into_iter().cycle() {
            let (block, tail) = rest.split_at(size.min(rest.len()));
            p.process(block, &mut out);
            rest = tail;
            if rest.is_empty() {
                break;
            }
        }
        assert_eq!(out.len(), input.len() / FRAME * FRAME);
        let d = p.latency();
        assert!(out[..d].iter().all(|x| *x == 0.0));
        assert_eq!(out[d..], input[..out.len() - d]);
    }

    #[test]
    fn recordings_come_back_without_delay() {
        let config = VoiceConfig {
            suppression: 0.0,
            ..VoiceConfig::default()
        };
        for length in [0, 100, 9600, 9601] {
            let input = &voice(1.0, 48_000.0)[..length];
            let output = process_recording(&config, input).unwrap();
            assert_eq!(output, input);
        }
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "the networks need an optimised build")]
    fn removes_noise() {
        let mut p = VoiceProcessor::new(&VoiceConfig::default()).unwrap();
        let input = noise(3 * 48_000);
        let out = run(&mut p, &input);
        assert!(level(&out[96_000..]) < level(&input) - 40.0);
        assert!(p.state().reduction_db > 30.0);
        assert!(p.state().speech < 0.1);
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "the networks need an optimised build")]
    fn half_the_strength_leaves_some_noise() {
        let config = VoiceConfig {
            suppression: 0.5,
            ..VoiceConfig::default()
        };
        let mut p = VoiceProcessor::new(&config).unwrap();
        let input = noise(3 * 48_000);
        let out = run(&mut p, &input);
        assert!((level(&out[96_000..]) - level(&input) + 12.0).abs() < 1.0);
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "the networks need an optimised build")]
    fn settings_change_without_clicks() {
        let mut config = VoiceConfig::default();
        let mut p = VoiceProcessor::new(&config).unwrap();
        // A hum that the suppressor removes shows every step.
        let hum: Vec<f32> = (0..96_000)
            .map(|i| (i as f32 * std::f32::consts::TAU * 200.0 / 48_000.0).sin() * 0.3)
            .collect();
        let mut out = run(&mut p, &hum);
        for suppression in [0.0, 1.0, 0.3, 0.0] {
            config.suppression = suppression;
            p.set_config(&config);
            out.extend(run(&mut p, &hum[..24_000]));
        }
        let steepest = |x: &[f32]| {
            x.windows(2)
                .map(|x| (x[1] - x[0]).abs())
                .fold(0.0, f32::max)
        };
        assert!(steepest(&out) < 1.2 * steepest(&hum));
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "the networks need an optimised build")]
    fn survives_bad_input() {
        let mut p = VoiceProcessor::new(&VoiceConfig::default()).unwrap();
        run(&mut p, &[f32::NAN, f32::INFINITY, 1e30, -1e30].repeat(480));
        let out = run(&mut p, &noise(96_000));
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 10.0));
        assert!(level(&out[48_000..]) < -50.0);
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "the networks need an optimised build")]
    fn the_lock_starts_in_the_background_and_stops_at_once() {
        let mut config = VoiceConfig {
            lock: true,
            ..VoiceConfig::default()
        };
        let mut p = VoiceProcessor::new(&config).unwrap();
        assert_eq!(p.state().lock, LockState::Off);
        config.print = Some(VoicePrint::new(&voice(3.0, 16_000.0)));
        p.set_config(&config);
        assert_eq!(p.state().lock, LockState::Starting);
        // Two more changes before the first one can be ready.
        config.lock = false;
        p.set_config(&config);
        config.lock = true;
        p.set_config(&config);
        p.wait();
        assert_eq!(p.state().lock, LockState::Idle);
        assert_eq!(p.awaited, 0);
        config.lock = false;
        p.set_config(&config);
        assert_eq!(p.state().lock, LockState::Off);
        run(&mut p, &[0.0; 480]);
        assert_eq!(p.state().lock, LockState::Off);
    }

    #[test]
    #[cfg_attr(debug_assertions, ignore = "the networks need an optimised build")]
    fn the_lock_lets_only_the_enrolled_voice_pass() {
        let mut enroller = Enroller::new().unwrap();
        enroller.push(&speech(MAN, 15.0, 48_000.0));
        let config = VoiceConfig {
            lock: true,
            print: Some(enroller.finish().unwrap()),
            ..VoiceConfig::default()
        };
        for (speaker, passes) in [(MAN, true), (CHILD, false)] {
            let mut p = VoiceProcessor::new(&config).unwrap();
            p.wait();
            let input = speech(speaker, 5.0, 48_000.0);
            let out = run(&mut p, &input);
            let change = level(&out[48_000..]) - level(&input[48_000..]);
            if passes {
                assert!(change.abs() < 2.0, "{change}");
                assert_eq!(p.state().lock, LockState::Open);
            } else {
                assert!(change < -30.0, "{change}");
                assert_eq!(p.state().lock, LockState::Closed);
            }
        }
    }
}
