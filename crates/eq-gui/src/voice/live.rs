//! The filter for the microphone.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use eq_audio::VoiceFilter;
use eq_voice::{FRAME, LATENCY, Learned, SAMPLE_RATE, VoiceConfig, VoiceProcessor};

use super::VoiceStatus;
use crate::lock;

/// The connection between the UI and the running filters.
#[derive(Default)]
pub struct Live {
    config: Mutex<VoiceConfig>,
    epoch: AtomicU64,
    status: Mutex<VoiceStatus>,
    /// The microphone that is filtered.
    device: Mutex<String>,
    /// What the last filter knew about the voice, and its microphone.
    learned: Mutex<Option<(String, Learned)>>,
}

impl Live {
    pub fn set(&self, config: &VoiceConfig) {
        lock(&self.config).clone_from(config);
        self.epoch.fetch_add(1, Relaxed);
    }

    /// Call it before streams of another microphone can start.
    pub fn set_device(&self, guid: &str) {
        *lock(&self.device) = guid.into();
    }

    #[cfg(windows)]
    pub fn status(&self) -> VoiceStatus {
        *lock(&self.status)
    }

    /// Creates a filter for one microphone stream.
    pub fn filter(self: &Arc<Self>) -> Box<dyn VoiceFilter> {
        let epoch = self.epoch.load(Relaxed);
        let config = lock(&self.config).clone();
        let mut processor = VoiceProcessor::new(&config).ok();
        let device = lock(&self.device).clone();
        if let (Some(processor), Some((of, learned))) = (&mut processor, &*lock(&self.learned))
            && *of == device
        {
            processor.recall(*learned);
        }
        *lock(&self.status) = VoiceStatus {
            failed: processor.is_none(),
            ..VoiceStatus::default()
        };
        Box::new(Filter {
            processor,
            live: self.clone(),
            device,
            epoch,
            delay: LATENCY,
            ready: VecDeque::with_capacity(FRAME * 8),
            chunk: Vec::with_capacity(FRAME * 8),
        })
    }
}

struct Filter {
    /// Missing if the engine could not start, the voice then stays as it is.
    processor: Option<VoiceProcessor>,
    live: Arc<Live>,
    device: String,
    epoch: u64,
    /// In samples.
    delay: usize,
    /// Processed audio that has not been handed out yet.
    ready: VecDeque<f32>,
    chunk: Vec<f32>,
}

impl VoiceFilter for Filter {
    fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
        let Some(processor) = &mut self.processor else {
            output.extend_from_slice(input);
            return;
        };
        let epoch = self.live.epoch.load(Relaxed);
        if self.epoch != epoch {
            self.epoch = epoch;
            processor.set_config(&lock(&self.live.config));
        }
        self.chunk.clear();
        processor.process(input, &mut self.chunk);
        self.ready.extend(&self.chunk);
        if self.ready.len() < input.len() {
            // The processor works in frames. One frame of reserve is enough for
            // any block length, so this happens only once.
            for _ in 0..FRAME {
                self.ready.push_front(0.0);
            }
            self.delay += FRAME;
        }
        // The UI may be interrupted while it reads, and there is no time to wait.
        if let Ok(mut status) = self.live.status.try_lock() {
            status.lock = processor.lock_state();
            status.delay = self.delay as f32 / SAMPLE_RATE as f32;
        }
        output.extend(self.ready.drain(..input.len().min(self.ready.len())));
    }
}

impl Drop for Filter {
    fn drop(&mut self) {
        if let Some(processor) = &self.processor {
            let device = std::mem::take(&mut self.device);
            *lock(&self.live.learned) = Some((device, processor.learned()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_stream_goes_on_with_what_is_known_about_the_voice() {
        let live = Arc::new(Live::default());
        live.set(&VoiceConfig {
            leveling: true,
            ..VoiceConfig::default()
        });
        let voice: Vec<f32> = eq_voice::demo_speech(4.0).iter().map(|x| x * 0.1).collect();
        let loudness = |filter: &mut Box<dyn VoiceFilter>| {
            let mut output = Vec::new();
            voice[..96_000]
                .chunks(FRAME)
                .for_each(|x| filter.process(x, &mut output));
            output.iter().map(|x| x * x).sum::<f32>()
        };
        let mut filter = live.filter();
        let first = loudness(&mut filter);
        voice
            .chunks(FRAME)
            .for_each(|x| filter.process(x, &mut Vec::new()));
        drop(filter);
        assert!(loudness(&mut live.filter()) > 2.0 * first);
        // Another microphone is not as quiet.
        live.set_device("{other}");
        assert!(loudness(&mut live.filter()) < 1.1 * first);
    }

    #[test]
    fn odd_block_lengths_leave_no_gaps() {
        let live = Arc::new(Live::default());
        live.set(&VoiceConfig {
            suppression: 0.0,
            ..VoiceConfig::default()
        });
        let mut filter = live.filter();
        let input: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.02).sin() * 0.2).collect();
        let mut output = Vec::new();
        let mut rest = &input[..];
        for size in [479, 481, 480, 441].into_iter().cycle() {
            let (block, tail) = rest.split_at(size.min(rest.len()));
            let before = output.len();
            filter.process(block, &mut output);
            assert_eq!(output.len() - before, block.len());
            rest = tail;
            if rest.is_empty() {
                break;
            }
        }
        let start = output.iter().position(|x| *x != 0.0).unwrap();
        let delay = lock(&live.status).delay * SAMPLE_RATE as f32;
        assert_eq!(start, delay as usize + 1);
        // The first sample of the sine is zero, too.
        for (y, x) in output[start..].iter().zip(&input[1..]) {
            assert!((y - x).abs() < 1e-4);
        }
    }
}
