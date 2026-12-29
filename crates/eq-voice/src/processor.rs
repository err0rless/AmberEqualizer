use std::collections::VecDeque;

use crate::{Error, FRAME, VoiceConfig};

/// Delay of the models behind this API.
const LATENCY: usize = 1920;

/// Cleans up a live microphone signal. It is meant to be owned by an audio
/// thread: `process` never waits for another thread.
pub struct VoiceProcessor {
    config: VoiceConfig,
    input: Vec<f32>,
    delay: VecDeque<f32>,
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
    pub fn new(config: &VoiceConfig) -> Result<Self, Error> {
        Ok(Self {
            config: config.clone().sanitized(),
            input: Vec::with_capacity(FRAME * 8),
            delay: VecDeque::from(vec![0.0; LATENCY]),
            state: VoiceState::default(),
        })
    }

    /// Applies new settings without a click. All of them can change at any time.
    /// A new voice print takes effect as soon as it has been prepared in the
    /// background.
    pub fn set_config(&mut self, config: &VoiceConfig) {
        if self.config != *config {
            self.config = config.clone().sanitized();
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
        self.input.extend_from_slice(input);
        let ready = self.input.len() / FRAME * FRAME;
        self.delay.extend(self.input.drain(..ready));
        output.extend(self.delay.drain(..ready));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let input: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.05).sin() * 0.3).collect();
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
        for i in d..out.len() {
            assert!((out[i] - input[i - d]).abs() < 1e-6);
        }
    }
}
