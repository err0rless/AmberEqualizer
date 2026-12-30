//! A short recording that shows what the microphone and the filter do.

use eq_core::tr;
use std::io;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use eq_voice::{Assessment, VoiceConfig};

use super::Microphone;
use crate::backend::{Backend, Job};
use crate::finding::{Finding, Remedy, Verdict};
use crate::lock;

pub const TEST_SECONDS: usize = 5;
const TEST_SAMPLES: usize = TEST_SECONDS * eq_voice::SAMPLE_RATE as usize;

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
            let (clip, assessment) = thread.join().map_err(|_| {
                tr(
                    "녹음을 처리하지 못했습니다.",
                    "Couldn't process the recording.",
                )
                .to_string()
            })??;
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
        let text = tr(
            "마이크의 음소거 버튼과 Windows의 입력 장치를 확인하세요.",
            "Check the mute button of the microphone and the input device in Windows.",
        );
        return vec![
            Finding::new(
                Bad,
                tr("아무 소리도 들어오지 않습니다", "There is no sound at all"),
                text,
            )
            .with(Remedy::OpenSoundSettings),
        ];
    }
    let Some(voice) = found.voice else {
        let text = tr(
            "말을 했는데도 이렇게 나오면 다른 마이크가 선택됐거나 입력 음량이 너무 낮은 것입니다.",
            "If you did speak, another microphone is selected or the input volume is far too low.",
        );
        return vec![
            Finding::new(
                Bad,
                tr("말소리가 들리지 않습니다", "No speech was heard"),
                text,
            )
            .with(Remedy::OpenSoundSettings),
        ];
    };
    let level = format!("({voice:.0} dB)");
    let loudness = if found.clipping {
        let text = tr(
            "소리가 갈라집니다. 앱에서 되돌릴 수 없으니 Windows의 입력 음량을 낮추거나 마이크에서 떨어지세요.",
            "Your voice is distorted, which the app can't repair. Lower the input volume in Windows or move away from the microphone.",
        );
        Finding::new(
            Bad,
            tr!(
                "소리가 너무 커서 깨집니다 {level}",
                "So loud that it distorts {level}"
            ),
            text,
        )
        .with(Remedy::OpenSoundSettings)
    } else if voice > -12.0 {
        let text = tr(
            "크게 말하면 소리가 깨질 수 있습니다. Windows의 입력 음량을 조금 낮추세요.",
            "It may distort when you speak up. Lower the input volume in Windows a little.",
        );
        Finding::new(
            Note,
            tr!("소리가 큽니다 {level}", "Rather loud {level}"),
            text,
        )
        .with(Remedy::OpenSoundSettings)
    } else if voice > -36.0 {
        Finding::new(
            Good,
            tr!("음량이 적당합니다 {level}", "Good volume {level}"),
            "",
        )
    } else if mic.enabled && config.leveling && voice > -50.0 && config.can_raise(found.noise) {
        let text = tr(
            "'음량 자동 맞춤'이 키우고 있습니다.",
            "'Even out my volume' makes up for it.",
        );
        Finding::new(
            Note,
            tr!("원래 소리는 작습니다 {level}", "Quiet by itself {level}"),
            text,
        )
    } else {
        let text = if !config.leveling && !config.can_raise(found.noise) {
            tr(
                "마이크를 가까이 두거나 Windows의 입력 음량을 올리세요.",
                "Move closer to the microphone or raise the input volume in Windows.",
            )
        } else if !config.leveling {
            tr(
                "마이크를 가까이 두거나 Windows의 입력 음량을 올리세요. 아래의 '음량 자동 맞춤'도 도움이 됩니다.",
                "Move closer to the microphone or raise the input volume in Windows. 'Even out my volume' below helps too.",
            )
        } else if !mic.enabled {
            tr(
                "마이크를 가까이 두거나 Windows의 입력 음량을 올리세요. '음량 자동 맞춤'은 위에서 마이크 소음 제거를 켜야 동작합니다.",
                "Move closer to the microphone or raise the input volume in Windows. 'Even out my volume' only works with noise removal turned on above.",
            )
        } else if !config.can_raise(found.noise) {
            tr(
                "목소리를 키우면 주변 소음도 커져 '음량 자동 맞춤'으로 더 키울 수 없습니다. 마이크를 가까이 두거나 소음 제거를 올리세요.",
                "'Even out my volume' can't raise your voice without raising the noise. Move closer to the microphone or increase noise removal.",
            )
        } else {
            tr(
                "'음량 자동 맞춤'으로도 부족합니다. 마이크를 가까이 두거나 Windows의 입력 음량을 올리세요.",
                "Even 'Even out my volume' isn't enough. Move closer to the microphone or raise the input volume in Windows.",
            )
        };
        Finding::new(
            Bad,
            tr!("소리가 작습니다 {level}", "Too quiet {level}"),
            text,
        )
        .with(Remedy::OpenSoundSettings)
    };
    let distance = voice - found.noise;
    let level = tr!(
        "(목소리보다 {distance:.0} dB 작음)",
        "({distance:.0} dB below your voice)"
    );
    let removed = if !mic.enabled && config.suppression <= 0.5 {
        tr(
            "마이크 소음 제거를 켜고 아래에서 강도를 올리세요.",
            "Turn on noise removal and raise its strength below.",
        )
    } else if !mic.enabled {
        tr(
            "마이크 소음 제거를 켜면 지울 수 있습니다. '처리 후'를 눌러 미리 들어 보세요.",
            "Noise removal takes care of it. Press 'After' for a preview.",
        )
    } else if config.suppression > 0.5 {
        tr(
            "소음 제거로 지우고 있습니다. '처리 후'를 눌러 확인하세요.",
            "Noise removal takes care of it. Press 'After' to hear.",
        )
    } else {
        tr(
            "아래에서 소음 제거를 올리세요.",
            "Raise noise removal below.",
        )
    };
    let background = if distance > 30.0 {
        Finding::new(
            Good,
            tr!("주변이 조용합니다 {level}", "Quiet surroundings {level}"),
            "",
        )
    } else if distance > 12.0 {
        Finding::new(
            Note,
            tr!(
                "주변 소음이 들립니다 {level}",
                "Some background noise {level}"
            ),
            removed,
        )
    } else {
        let text = tr(
            "소음을 지우면 목소리도 손상될 수 있습니다. 마이크를 입에 가까이 두고 소음에서 멀리 떨어뜨리세요.",
            "Removing this much noise can harm your voice. Keep the microphone close to your mouth and away from the noise.",
        );
        let level = if distance > 0.0 {
            level
        } else {
            tr("(목소리만큼 큼)", "(as loud as your voice)").into()
        };
        Finding::new(
            Bad,
            tr!("주변이 시끄럽습니다 {level}", "Noisy surroundings {level}"),
            text,
        )
    };
    let mut findings = vec![loudness, background];
    if found.rumble {
        let text = tr(
            "책상의 진동이나 전원에서 오는 소리입니다. 다른 USB 단자에 꽂거나 마이크를 책상에서 띄워 보세요.",
            "It comes from vibrations of the desk or from the power supply. Try another USB port or lift the microphone off the desk.",
        );
        findings.push(Finding::new(
            Note,
            tr("낮게 웅웅거리는 소리가 있습니다", "There is a low hum"),
            text,
        ));
    }
    findings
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

        // Only promises that come true.
        let text = |found, mic: &Microphone| judge(&found, mic)[1].text.clone();
        mic.enabled = false;
        assert!(text(noisy, &mic).contains("켜면 지울 수 있습니다"));
        mic.voice.suppression = 0.0;
        assert!(text(noisy, &mic).contains("강도를 올리세요"));
        mic.voice.suppression = 1.0;
        mic.enabled = true;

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
}
