//! The whole way of a microphone signal, live or for a recording.

use realfft::num_complex::Complex32;

use crate::{
    Error, FRAME, Learned, Tone, VoiceConfig,
    finisher::Finisher,
    framing::Framing,
    helper::{Helper, Job, Outcome},
    lock::{Lock, LockState},
    stft::{Analyzer, Synthesizer},
    suppressor::Suppressor,
};

/// Delay of a [`VoiceProcessor`] in samples: the look-ahead of the networks and the
/// second half of a window.
pub const LATENCY: usize = (Suppressor::LOOKAHEAD + 1) * FRAME;

/// Cleans up a live microphone signal. It is meant to be owned by an audio
/// thread: `process` never waits for another thread.
pub struct VoiceProcessor {
    config: VoiceConfig,
    framing: Framing,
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
    finisher: Finisher,
    /// Whether nothing was changed in the last frame.
    untouched: bool,
    state: LockState,
}

impl VoiceProcessor {
    /// Loads the networks, which takes some 50 ms.
    pub fn new(config: &VoiceConfig) -> Result<Self, Error> {
        let helper = Helper::start().map_err(|e| Error(format!("cannot start a thread: {e}")))?;
        let silence = || vec![Complex32::ZERO; Suppressor::BINS];
        let mut processor = Self {
            config: VoiceConfig::default(),
            framing: Framing::default(),
            past: [[0.0; FRAME]; LATENCY / FRAME + 1],
            analyzer: Analyzer::new(FRAME),
            recent: std::array::from_fn(|_| silence()),
            suppressor: Suppressor::new(config.light),
            clean: silence(),
            dry: 0.0,
            lock: None,
            awaited: 0,
            gains: vec![1.0; Suppressor::BINS],
            helper,
            mixed: silence(),
            synthesizer: Synthesizer::new(FRAME),
            finisher: Finisher::new(),
            untouched: false,
            state: LockState::default(),
        };
        processor.set_config(config);
        processor.dry = processor.config.dry_gain();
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
            self.state = LockState::Off;
            if let Some(print) = print {
                self.state = LockState::Starting;
                self.awaited += 1;
                self.helper.give(Job::Prepare(print.clone()));
            }
            if let Some(lock) = self.lock.take() {
                self.helper.give(Job::Discard(lock));
            }
        }
        if let Some(lock) = &mut self.lock {
            lock.set_strictness(self.config.strictness);
        }
        self.suppressor.set_light(self.config.light);
        self.finisher.set_config(&self.config);
    }

    pub fn lock_state(&self) -> LockState {
        self.state
    }

    /// What tone correction and leveling have found out about the voice.
    pub fn learned(&self) -> Learned {
        self.finisher.learned()
    }

    /// Goes on with what an earlier processor has learned.
    pub fn recall(&mut self, learned: Learned) {
        self.finisher.recall(learned);
    }

    /// Takes any amount of audio and appends what is ready to `output`.
    ///
    /// The output comes in whole frames of [`FRAME`] samples, so blocks that are
    /// a multiple of that return as much as they put in.
    pub fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        let mut framing = std::mem::take(&mut self.framing);
        framing.run(input, |frame| {
            while let Some(outcome) = self.helper.take() {
                self.receive(outcome);
            }
            let start = output.len();
            output.extend_from_slice(self.frame(frame));
            self.finisher.run(&mut output[start..]);
        });
        self.framing = framing;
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
                    self.state = LockState::Idle;
                    self.lock = Some(lock);
                } else {
                    self.helper.give(Job::Discard(lock));
                }
            }
            Outcome::Identified(question, voice) => {
                let unused = match &mut self.lock {
                    Some(lock) => lock.answer(question, &voice),
                    None => Some(question.speech),
                };
                self.discard(unused);
            }
            Outcome::Taught(mut voice, lessons) => {
                if let Some(lock) = &mut self.lock {
                    voice = lock.learned(voice, lessons);
                }
                self.helper.give(Job::Discard(voice));
            }
            Outcome::LessonOver(speech) => {
                let unused = match &mut self.lock {
                    Some(lock) => lock.take_back(speech),
                    None => Some(speech),
                };
                self.discard(unused);
            }
            Outcome::Done => {}
        }
    }

    /// Has memory freed that belonged to a lock from before.
    fn discard(&self, speech: Option<Vec<f32>>) {
        if let Some(speech) = speech {
            self.helper.give(Job::Discard(Box::new(speech)));
        }
    }

    /// Processes the next frame and returns one from `LATENCY` samples ago.
    fn frame(&mut self, input: &[f32]) -> &[f32] {
        self.past.rotate_right(1);
        self.past[0].copy_from_slice(input);
        self.recent.rotate_right(1);
        self.recent[0].copy_from_slice(self.analyzer.run(input));
        let noisy = &self.recent[Suppressor::LOOKAHEAD];

        // The frames overlap, so steps from one to the next are inaudible.
        let target = self.config.dry_gain();
        self.dry += 0.2 * (target - self.dry);
        if (target - self.dry).abs() < 1e-3 {
            self.dry = target;
        }
        if self.dry == 1.0 && self.lock.is_none() {
            let output = self.synthesizer.run(noisy);
            // Without the overlap of the last change there is nothing to compute.
            return if std::mem::replace(&mut self.untouched, true) {
                &self.past[LATENCY / FRAME]
            } else {
                output
            };
        }
        if std::mem::take(&mut self.untouched) {
            let [_, last, before] = &self.recent;
            self.suppressor.resume([before, last]);
        }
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
            self.state = lock.state();
        }
        self.synthesizer.run(&self.mixed)
    }
}

/// Cleans a whole recording and removes the delay.
///
/// The result is what somebody would have heard live once tone correction and
/// leveling knew the voice. A [`VoiceProcessor`] that is fed faster than in real
/// time would decide differently, because the speaker lock gets its answers from
/// another thread.
pub fn process_recording(config: &VoiceConfig, input: &[f32]) -> Result<Vec<f32>, Error> {
    /// Frames until the answers would have arrived.
    const PATIENCE: usize = 4;
    let mut processor = VoiceProcessor::new(&VoiceConfig {
        tone: Tone::Off,
        leveling: false,
        ..config.clone()
    })?;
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

    let finish = |learned: Option<Learned>, output: &mut [f32]| {
        let mut finisher = Finisher::new();
        finisher.set_config(config);
        if let Some(learned) = learned {
            finisher.recall(learned);
        }
        output.chunks_mut(FRAME).for_each(|x| finisher.run(x));
        finisher.learned()
    };
    let learned = finish(None, &mut output.clone());
    finish(Some(learned), &mut output);
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Enroller, VoicePrint,
        follower::Follower,
        memory::largest_piece,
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
        assert!(out[..LATENCY].iter().all(|x| *x == 0.0));
        assert_eq!(out[LATENCY..], input[..out.len() - LATENCY]);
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
    fn removes_noise() {
        let mut p = VoiceProcessor::new(&VoiceConfig::default()).unwrap();
        let input = noise(3 * 48_000);
        let out = run(&mut p, &input);
        assert!(level(&out[96_000..]) < level(&input) - 40.0);
    }

    #[test]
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
    fn leveling_does_not_take_louder_noise_for_speech() {
        let mut config = VoiceConfig {
            leveling: true,
            ..VoiceConfig::default()
        };
        let mut p = VoiceProcessor::new(&config).unwrap();
        let noise = noise(6 * 48_000);
        let talk: Vec<f32> = speech(MAN, 6.0, 48_000.0)
            .iter()
            .zip(&noise)
            .map(|(x, noise)| x * 0.3 + noise)
            .collect();
        run(&mut p, &talk);
        config.suppression = 0.0;
        p.set_config(&config);
        let out = run(&mut p, &noise);
        let [start, end] = [&out[48_000..96_000], &out[240_000..]].map(level);
        assert!((end - start).abs() < 1.0, "{start} {end}");

        // The same for the next stream, which may have other settings.
        let mut p = VoiceProcessor::new(&VoiceConfig {
            leveling: true,
            ..VoiceConfig::default()
        })
        .unwrap();
        run(&mut p, &talk);
        let mut next = VoiceProcessor::new(&config).unwrap();
        next.recall(p.learned());
        let out = run(&mut next, &noise);
        let [start, end] = [&out[48_000..96_000], &out[240_000..]].map(level);
        assert!((end - start).abs() < 1.0, "{start} {end}");
    }

    #[test]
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
        config.suppression = 0.7;
        for light in [false, true, false] {
            config.light = light;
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
    fn nothing_comes_back_from_before_a_break() {
        let mut config = VoiceConfig::default();
        let mut p = VoiceProcessor::new(&config).unwrap();
        run(&mut p, &voice(1.0, 48_000.0));
        config.suppression = 0.0;
        p.set_config(&config);
        run(&mut p, &[0.0; 48_000]);
        config.suppression = 1.0;
        p.set_config(&config);
        let out = run(&mut p, &[0.0; 9600]);
        assert!(level(&out) < -90.0, "{}", level(&out));
    }

    #[test]
    fn the_lock_takes_effect_without_a_hole() {
        let mut enroller = Enroller::new();
        enroller.push(&speech(MAN, 15.0, 48_000.0));
        let mut config = VoiceConfig {
            print: Some(enroller.finish().unwrap()),
            ..VoiceConfig::default()
        };
        let input = voice(3.0, 48_000.0);
        let mut p = VoiceProcessor::new(&config).unwrap();
        let free = run(&mut p, &input);
        let mut p = VoiceProcessor::new(&config).unwrap();
        let (before, after) = input.split_at(48_000);
        run(&mut p, before);
        config.lock = true;
        p.set_config(&config);
        p.wait();
        let locked = run(&mut p, after);
        let frames = locked.chunks(FRAME).zip(free[48_000..].chunks(FRAME));
        for (i, (locked, free)) in frames.take(Follower::INCOMPLETE).enumerate() {
            let change = level(locked) - level(free);
            assert!(change.abs() < 1.0, "{change} in frame {i}");
        }
    }

    /// What the audio thread may ask for or free at once. Messages for the helper
    /// need a little.
    const SMALL: usize = 8 << 10;

    /// Has been running for a second, and its lock knows `MAN`.
    fn with_new_lock() -> (VoiceProcessor, VoiceConfig) {
        let mut config = VoiceConfig {
            print: Some(VoicePrint::new(&speech(MAN, 5.0, 16_000.0))),
            ..VoiceConfig::default()
        };
        let mut p = VoiceProcessor::new(&config).unwrap();
        run(&mut p, &noise(48_000));
        config.lock = true;
        p.set_config(&config);
        (p, config)
    }

    #[test]
    fn the_lock_starts_without_large_memory_on_the_audio_thread() {
        let (mut p, _) = with_new_lock();
        let input = speech(MAN, 0.2, 48_000.0);
        let mut out = Vec::with_capacity(input.len());
        let largest = largest_piece(|| {
            p.wait();
            input.chunks(480).for_each(|x| p.process(x, &mut out));
        });
        assert!(p.lock.is_some());
        assert!(largest < SMALL, "{largest} bytes");
    }

    #[test]
    fn learning_the_voice_needs_no_large_memory_on_the_audio_thread() {
        let (mut p, _) = with_new_lock();
        p.wait();
        let input = speech(MAN, 10.0, 48_000.0);
        let mut out = Vec::with_capacity(input.len());
        let mut lessons = 0;
        let largest = largest_piece(|| {
            for block in input.chunks(480) {
                p.process(block, &mut out);
                lessons += p.lock.as_ref().unwrap().judge().is_teaching() as usize;
                p.wait();
            }
        });
        assert!(lessons > 1);
        assert!(largest < SMALL, "{largest} bytes");
    }

    #[test]
    fn answers_for_an_old_lock_leave_no_large_memory_on_the_audio_thread() {
        let input = speech(MAN, 2.0, 48_000.0);
        for next in [None, Some(VoicePrint::new(&voice(3.0, 16_000.0)))] {
            let (mut p, mut config) = with_new_lock();
            p.wait();
            let mut out = Vec::with_capacity(input.len());
            let asks = input.chunks(480).any(|block| {
                p.process(block, &mut out);
                p.lock.as_ref().unwrap().judge().is_asking()
            });
            assert!(asks);
            config.lock = next.is_some();
            config.print = next;
            p.set_config(&config);
            let largest = largest_piece(|| p.wait());
            assert_eq!(p.lock.is_some(), config.lock);
            assert!(largest < SMALL, "{largest} bytes");
        }
    }

    #[test]
    fn survives_bad_input() {
        let mut p = VoiceProcessor::new(&VoiceConfig::default()).unwrap();
        run(&mut p, &[f32::NAN, f32::INFINITY, 1e30, -1e30].repeat(480));
        let out = run(&mut p, &noise(96_000));
        assert!(out.iter().all(|x| x.is_finite() && x.abs() < 10.0));
        assert!(level(&out[48_000..]) < -50.0);
    }

    #[test]
    fn the_lock_starts_in_the_background_and_stops_at_once() {
        let mut config = VoiceConfig {
            lock: true,
            ..VoiceConfig::default()
        };
        let mut p = VoiceProcessor::new(&config).unwrap();
        assert_eq!(p.lock_state(), LockState::Off);
        config.print = Some(VoicePrint::new(&voice(3.0, 16_000.0)));
        p.set_config(&config);
        assert_eq!(p.lock_state(), LockState::Starting);
        // Two more changes before the first one can be ready.
        config.lock = false;
        p.set_config(&config);
        config.lock = true;
        p.set_config(&config);
        p.wait();
        assert_eq!(p.lock_state(), LockState::Idle);
        assert_eq!(p.awaited, 0);
        config.lock = false;
        p.set_config(&config);
        assert_eq!(p.lock_state(), LockState::Off);
        run(&mut p, &[0.0; 480]);
        assert_eq!(p.lock_state(), LockState::Off);
    }

    #[test]
    fn the_lock_lets_only_the_enrolled_voice_pass() {
        let mut enroller = Enroller::new();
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
                assert_eq!(p.lock_state(), LockState::Open);
            } else {
                assert!(change < -30.0, "{change}");
                assert_eq!(p.lock_state(), LockState::Closed);
            }
        }
    }
}
