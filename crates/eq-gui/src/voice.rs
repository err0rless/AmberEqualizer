//! Microphone settings and everything that runs the voice engine.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use eq_audio::VoiceFilter;
use eq_voice::{
    EnrollError, Enroller, FRAME, LockState, SignalProblem, VoiceConfig, VoicePrint, VoiceProcessor,
};
use serde::{Deserialize, Serialize};

use crate::backend::{Backend, Job};

pub const TEST_SECONDS: usize = 5;
const TEST_SAMPLES: usize = TEST_SECONDS * eq_voice::SAMPLE_RATE as usize;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Microphone {
    pub enabled: bool,
    /// Endpoint id, `None` follows the Windows default.
    pub device: Option<String>,
    pub voice: VoiceConfig,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoiceStatus {
    pub lock: LockState,
    /// The engine could not start, the microphone passes unfiltered.
    pub failed: bool,
}

/// The connection between the UI and the running filters.
#[derive(Default)]
pub struct Live {
    config: Mutex<VoiceConfig>,
    epoch: AtomicU64,
    status: Mutex<VoiceStatus>,
}

// Only the Windows backend has a microphone to filter.
#[cfg_attr(not(windows), allow(dead_code))]
impl Live {
    pub fn set(&self, config: &VoiceConfig) {
        lock(&self.config).clone_from(config);
        self.epoch.fetch_add(1, Relaxed);
    }

    pub fn status(&self) -> VoiceStatus {
        *lock(&self.status)
    }

    /// Creates a filter for one microphone stream.
    pub fn filter(self: &Arc<Self>) -> Box<dyn VoiceFilter> {
        let epoch = self.epoch.load(Relaxed);
        let config = lock(&self.config).clone();
        let processor = VoiceProcessor::new(&config).ok();
        lock(&self.status).failed = processor.is_none();
        Box::new(Filter {
            processor,
            live: self.clone(),
            epoch,
            ready: VecDeque::with_capacity(FRAME * 8),
            chunk: Vec::with_capacity(FRAME * 8),
        })
    }
}

struct Filter {
    /// Missing if the engine could not start, the voice then stays as it is.
    processor: Option<VoiceProcessor>,
    live: Arc<Live>,
    epoch: u64,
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
        lock(&self.live.status).lock = processor.state().lock;
        self.ready.extend(&self.chunk);
        if self.ready.len() < input.len() {
            // The processor works in frames. One frame of reserve is enough for
            // any block length, so this happens only once.
            for _ in 0..FRAME {
                self.ready.push_front(0.0);
            }
        }
        output.extend(self.ready.drain(..input.len().min(self.ready.len())));
    }
}

/// Processes a whole recording, without the delay of the engine.
fn process_clip(audio: &[f32], config: &VoiceConfig) -> Result<Vec<f32>, String> {
    let mut processor = VoiceProcessor::new(config).map_err(|e| e.to_string())?;
    let latency = processor.latency();
    let mut output = Vec::with_capacity(audio.len() + latency);
    for block in audio.chunks(FRAME) {
        processor.process(block, &mut output);
    }
    processor.process(&vec![0.0; latency + FRAME], &mut output);
    output.drain(..latency.min(output.len()));
    output.truncate(audio.len());
    Ok(output)
}

type Clip = Arc<Vec<f32>>;
type Processing = JoinHandle<Result<Vec<f32>, String>>;
type Samples = Arc<Mutex<Vec<f32>>>;

/// A short recording to compare the voice before and after processing.
#[derive(Default)]
pub struct Test {
    recording: Option<(Box<dyn Job>, Samples)>,
    original: Option<Clip>,
    /// The result and the settings it was made with.
    processed: Option<(Clip, VoiceConfig)>,
    processing: Option<(Processing, VoiceConfig)>,
    playing: Option<(Heard, Box<dyn Job>)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Heard {
    Original,
    Processed,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TestState {
    Empty,
    /// Share of the recording that is done.
    Recording(f32),
    Processing,
    Ready(Option<Heard>),
}

impl Test {
    pub fn state(&self) -> TestState {
        if let Some((_, audio)) = &self.recording {
            TestState::Recording(lock(audio).len() as f32 / TEST_SAMPLES as f32)
        } else if self.processing.is_some() {
            TestState::Processing
        } else if self.original.is_some() {
            TestState::Ready(self.playing.as_ref().map(|(heard, _)| *heard))
        } else {
            TestState::Empty
        }
    }

    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// Something is happening that the UI should follow closely.
    pub fn is_active(&self) -> bool {
        self.recording.is_some() || self.processing.is_some() || self.playing.is_some()
    }

    pub fn record(&mut self, backend: &mut dyn Backend, device: &str) -> io::Result<()> {
        *self = Self::default();
        let audio = Arc::new(Mutex::new(Vec::with_capacity(TEST_SAMPLES)));
        let sink = audio.clone();
        let job = backend.record(
            device,
            Box::new(move |samples| {
                let mut audio = lock(&sink);
                let missing = TEST_SAMPLES - audio.len();
                audio.extend_from_slice(&samples[..samples.len().min(missing)]);
                audio.len() < TEST_SAMPLES
            }),
        )?;
        self.recording = Some((job, audio));
        Ok(())
    }

    /// Plays one version. The processed one follows changed settings.
    pub fn play(
        &mut self,
        backend: &mut dyn Backend,
        heard: Heard,
        config: &VoiceConfig,
    ) -> io::Result<()> {
        self.playing = None;
        let clip = match heard {
            Heard::Original => self.original.clone(),
            Heard::Processed => match &self.processed {
                Some((clip, with)) if with == config => Some(clip.clone()),
                _ => return self.start_processing(config.clone()),
            },
        };
        if let Some(clip) = clip {
            self.playing = Some((heard, backend.play(clip)?));
        }
        Ok(())
    }

    pub fn stop(&mut self) {
        self.playing = None;
        self.recording = None;
    }

    fn start_processing(&mut self, config: VoiceConfig) -> io::Result<()> {
        let Some(original) = self.original.clone() else {
            return Ok(());
        };
        let used = config.clone();
        let thread = thread::Builder::new()
            .name("eq-voice-test".into())
            .spawn(move || process_clip(&original, &used))?;
        self.processing = Some((thread, config));
        Ok(())
    }

    /// Continues with the next step, returns a problem to report.
    pub fn update(&mut self, backend: &mut dyn Backend, config: &VoiceConfig) -> Option<String> {
        self.advance(backend, config).err()
    }

    fn advance(&mut self, backend: &mut dyn Backend, config: &VoiceConfig) -> Result<(), String> {
        if let Some((_, job)) = self.playing.take_if(|(_, job)| job.is_finished()) {
            job.finish()?;
        }
        if let Some((job, audio)) = self.recording.take_if(|(job, _)| job.is_finished()) {
            job.finish()?;
            self.original = Some(Arc::new(std::mem::take(&mut *lock(&audio))));
            self.start_processing(config.clone())
                .map_err(|e| e.to_string())?;
        }
        if let Some((thread, config)) = self.processing.take_if(|(thread, _)| thread.is_finished())
        {
            let clip = thread
                .join()
                .map_err(|_| "녹음을 처리하지 못했습니다.".to_string())??;
            self.processed = Some((Arc::new(clip), config.clone()));
            self.play(backend, Heard::Processed, &config)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn hint(problem: SignalProblem) -> &'static str {
    match problem {
        SignalProblem::TooQuiet => "소리가 작습니다. 마이크에 가까이 대고 말해 주세요.",
        SignalProblem::TooNoisy => "주변이 시끄럽습니다. 음악이나 선풍기를 잠시 꺼 주세요.",
        SignalProblem::Clipping => "소리가 너무 큽니다. 마이크에서 조금 떨어져 주세요.",
    }
}

fn enroll_error(error: EnrollError) -> String {
    match error {
        EnrollError::SeveralVoices => {
            "여러 사람의 목소리가 섞였습니다. 혼자 있을 때 다시 해 주세요."
        }
        _ => "목소리를 충분히 듣지 못했습니다. 다시 해 주세요.",
    }
    .into()
}

/// Learns the voice of the user from the microphone.
pub struct Enrollment {
    job: Option<Box<dyn Job>>,
    shared: Arc<Mutex<Enrolled>>,
}

#[derive(Default)]
struct Enrolled {
    progress: f32,
    hint: Option<&'static str>,
    result: Option<Result<VoicePrint, String>>,
}

impl Enrollment {
    pub fn start(backend: &mut dyn Backend, device: &str) -> Result<Self, String> {
        let mut enroller = Some(Enroller::new().map_err(|e| e.to_string())?);
        let shared = Arc::new(Mutex::new(Enrolled::default()));
        let sink = shared.clone();
        let job = backend
            .record(
                device,
                Box::new(move |samples| {
                    let Some(active) = &mut enroller else {
                        return false;
                    };
                    active.push(samples);
                    let progress = active.progress();
                    {
                        let mut shared = lock(&sink);
                        shared.progress = progress;
                        shared.hint = active.problem().map(hint);
                    }
                    if progress < 1.0 {
                        return true;
                    }
                    let result = active.finish().map_err(enroll_error);
                    enroller = None;
                    lock(&sink).result = Some(result);
                    false
                }),
            )
            .map_err(|e| e.to_string())?;
        Ok(Self {
            job: Some(job),
            shared,
        })
    }

    pub fn progress(&self) -> f32 {
        lock(&self.shared).progress
    }

    /// What the user should change for a better result.
    pub fn hint(&self) -> Option<&'static str> {
        lock(&self.shared).hint
    }

    /// The voice print or the reason why there is none, once it has ended.
    pub fn result(&mut self) -> Option<Result<VoicePrint, String>> {
        let job = self.job.take_if(|job| job.is_finished())?;
        let ended = job.finish();
        let result = lock(&self.shared).result.take();
        Some(match (ended, result) {
            (_, Some(result)) => result,
            (Err(e), None) => Err(e),
            (Ok(()), None) => Err("녹음이 중단되었습니다.".into()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // The first sample of the sine is zero, too.
        for (y, x) in output[start..].iter().zip(&input[1..]) {
            assert!((y - x).abs() < 1e-4);
        }
    }
}
