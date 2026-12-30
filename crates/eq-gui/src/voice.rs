//! Microphone settings and everything that runs the voice engine.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use eq_audio::VoiceFilter;
use eq_voice::{
    Assessment, EnrollError, Enroller, FRAME, Learned, LockState, SignalProblem, VoiceConfig,
    VoicePrint, VoiceProcessor,
};
use serde::{Deserialize, Serialize};

use crate::app::check::{Finding, Verdict};
use crate::app::notices::Remedy;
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
    /// The microphone that is filtered.
    device: Mutex<String>,
    /// What the last filter knew about the voice, and its microphone.
    learned: Mutex<Option<(String, Learned)>>,
}

// Only the Windows backend has a microphone to filter.
#[cfg_attr(not(windows), allow(dead_code))]
impl Live {
    pub fn set(&self, config: &VoiceConfig) {
        lock(&self.config).clone_from(config);
        self.epoch.fetch_add(1, Relaxed);
    }

    /// Call it before streams of another microphone can start.
    pub fn set_device(&self, guid: &str) {
        *lock(&self.device) = guid.into();
    }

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
        lock(&self.status).failed = processor.is_none();
        Box::new(Filter {
            processor,
            live: self.clone(),
            device,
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
    device: String,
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
        lock(&self.live.status).lock = processor.lock_state();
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

impl Drop for Filter {
    fn drop(&mut self) {
        if let Some(processor) = &self.processor {
            let device = std::mem::take(&mut self.device);
            *lock(&self.live.learned) = Some((device, processor.learned()));
        }
    }
}

type Clip = Arc<Vec<f32>>;
type Processing = JoinHandle<Result<(Vec<f32>, Assessment), String>>;
type Samples = Arc<Mutex<Vec<f32>>>;

/// A short recording to compare the voice before and after processing.
#[derive(Default)]
pub struct Test {
    recording: Option<(Box<dyn Job>, Samples)>,
    original: Option<Clip>,
    assessment: Option<Assessment>,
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

    /// What the recording says about the microphone.
    pub fn findings(&self, mic: &Microphone) -> Vec<Finding> {
        self.assessment.map_or(Vec::new(), |a| judge(&a, mic))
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
        self.processing = None;
    }

    fn start_processing(&mut self, config: VoiceConfig) -> io::Result<()> {
        let Some(original) = self.original.clone() else {
            return Ok(());
        };
        let used = config.clone();
        let assessment = self.assessment;
        let thread = thread::Builder::new()
            .name("eq-voice-test".into())
            .spawn(move || {
                let clip = eq_voice::process_recording(&used, &original);
                let assessment = assessment.unwrap_or_else(|| Assessment::new(&original));
                Ok((clip.map_err(|e| e.to_string())?, assessment))
            })?;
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
            let (clip, assessment) = thread
                .join()
                .map_err(|_| "녹음을 처리하지 못했습니다.".to_string())??;
            self.assessment = Some(assessment);
            self.processed = Some((Arc::new(clip), config.clone()));
            self.play(backend, Heard::Processed, &config)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn judge(found: &Assessment, mic: &Microphone) -> Vec<Finding> {
    use Verdict::{Bad, Good, Note};
    let config = &mic.voice;
    if found.silent {
        let text = "마이크의 음소거 버튼과 Windows의 입력 장치를 확인하세요.";
        return vec![
            Finding::new(Bad, "아무 소리도 들어오지 않습니다", text)
                .with(Remedy::OpenSoundSettings),
        ];
    }
    let Some(voice) = found.voice else {
        let text = "말을 했는데도 이렇게 나오면 다른 마이크가 선택되었거나 입력 음량이 너무 낮은 것입니다.";
        return vec![
            Finding::new(Bad, "말소리가 들리지 않습니다", text).with(Remedy::OpenSoundSettings),
        ];
    };
    let level = format!("({voice:.0} dB)");
    let loudness = if found.clipping {
        let text = "소리가 갈라집니다. 앱에서 되돌릴 수 없으니 Windows의 입력 음량을 낮추거나 마이크에서 떨어지세요.";
        Finding::new(Bad, format!("소리가 너무 커서 깨집니다 {level}"), text)
            .with(Remedy::OpenSoundSettings)
    } else if voice > -12.0 {
        let text = "크게 말하면 깨질 수 있습니다. Windows의 입력 음량을 조금 낮추세요.";
        Finding::new(Note, format!("소리가 큽니다 {level}"), text).with(Remedy::OpenSoundSettings)
    } else if voice > -36.0 {
        Finding::new(Good, format!("음량이 적당합니다 {level}"), "")
    } else if mic.enabled && config.leveling && voice > -50.0 && config.can_raise(found.noise) {
        let text = "'음량 자동 맞춤'이 키우고 있습니다.";
        Finding::new(Note, format!("원래 소리는 작습니다 {level}"), text)
    } else {
        let text = if !config.leveling {
            "마이크를 가까이 두거나 Windows의 입력 음량을 올리세요. 아래의 '음량 자동 맞춤'도 도움이 됩니다."
        } else if !mic.enabled {
            "마이크를 가까이 두거나 Windows의 입력 음량을 올리세요. '음량 자동 맞춤'은 위에서 마이크 소음 제거를 켜야 동작합니다."
        } else if !config.can_raise(found.noise) {
            "키우면 주변 소음도 커져서 '음량 자동 맞춤'이 키우지 못합니다. 마이크를 가까이 두거나 소음 제거를 올리세요."
        } else {
            "'음량 자동 맞춤'으로도 모자랍니다. 마이크를 가까이 두거나 Windows의 입력 음량을 올리세요."
        };
        Finding::new(Bad, format!("소리가 작습니다 {level}"), text).with(Remedy::OpenSoundSettings)
    };
    let distance = voice - found.noise;
    let level = format!("(목소리보다 {distance:.0} dB 작음)");
    let removed = if !mic.enabled {
        "마이크 소음 제거를 켜면 지웁니다. '처리 후'에서 미리 들어 보세요."
    } else if config.suppression > 0.5 {
        "소음 제거가 지웁니다. '처리 후'에서 확인하세요."
    } else {
        "아래에서 소음 제거를 올리세요."
    };
    let background = if distance > 30.0 {
        Finding::new(Good, format!("주변이 조용합니다 {level}"), "")
    } else if distance > 12.0 {
        Finding::new(Note, format!("주변 소음이 들립니다 {level}"), removed)
    } else {
        let text = "소음을 지우면 목소리도 상할 수 있습니다. 마이크를 입에 가까이 두고 소음에서 멀리 떨어뜨리세요.";
        let level = if distance > 0.0 {
            level
        } else {
            "(목소리만큼 큼)".into()
        };
        Finding::new(Bad, format!("주변이 시끄럽습니다 {level}"), text)
    };
    let mut findings = vec![loudness, background];
    if found.rumble {
        let text = "책상의 진동이나 전원에서 오는 소리입니다. 다른 USB 단자에 꽂거나 마이크를 책상에서 띄워 보세요.";
        findings.push(Finding::new(Note, "낮게 웅 하는 소리가 있습니다", text));
    }
    findings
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
        let mut enroller = Some(Enroller::new());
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
    fn a_recording_is_judged_by_what_the_user_can_change() {
        let good = Assessment {
            voice: Some(-24.0),
            noise: -65.0,
            clipping: false,
            rumble: false,
            silent: false,
        };
        let mut mic = Microphone {
            enabled: true,
            ..Microphone::default()
        };
        let verdicts = |found: Assessment, mic: &Microphone| -> Vec<Verdict> {
            judge(&found, mic).iter().map(|f| f.verdict).collect()
        };
        use Verdict::{Bad, Good, Note};
        assert_eq!(verdicts(good, &mic), [Good, Good]);
        let clipping = Assessment {
            clipping: true,
            ..good
        };
        assert_eq!(verdicts(clipping, &mic), [Bad, Good]);
        let noisy = Assessment {
            noise: -45.0,
            rumble: true,
            ..good
        };
        assert_eq!(verdicts(noisy, &mic), [Good, Note, Note]);
        let hopeless = Assessment {
            noise: -20.0,
            ..good
        };
        assert_eq!(verdicts(hopeless, &mic), [Good, Bad]);
        for silent in [true, false] {
            let nobody = Assessment {
                voice: None,
                silent,
                ..good
            };
            assert_eq!(verdicts(nobody, &mic), [Bad]);
        }

        // Whether a quiet voice is raised depends on more than the switch.
        let quiet = Assessment {
            voice: Some(-42.0),
            noise: -55.0,
            ..good
        };
        assert_eq!(verdicts(quiet, &mic)[0], Bad);
        mic.voice.leveling = true;
        assert_eq!(verdicts(quiet, &mic)[0], Note);
        mic.voice.suppression = 0.0;
        assert_eq!(verdicts(quiet, &mic)[0], Bad);
        mic.voice.suppression = 1.0;
        mic.enabled = false;
        assert_eq!(verdicts(quiet, &mic)[0], Bad);
    }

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
        // The first sample of the sine is zero, too.
        for (y, x) in output[start..].iter().zip(&input[1..]) {
            assert!((y - x).abs() < 1e-4);
        }
    }
}
