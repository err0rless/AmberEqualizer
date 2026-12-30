//! Finds out why the sound does not change.

use std::collections::BTreeMap;

use eq_audio::{Facts, Use};
use eq_core::tr;

use super::*;
use crate::backend::Job;
use crate::finding::{Finding, Verdict};

/// Whether the sound of an output gets to Equalizer APO is only visible while
/// something plays, so this plays silence.
pub(super) struct Probe {
    /// Guid of the output.
    pub(super) output: String,
    silence: Box<dyn Job>,
    last_check: u64,
}

#[derive(Default)]
pub(super) enum Check {
    #[default]
    Idle,
    Running(Option<Probe>, Observed),
    Done(Vec<Finding>),
}

/// What has been found out so far.
#[derive(Default)]
pub(super) struct Observed {
    /// Unless Windows did not tell.
    facts: Option<Facts>,
    /// Commands of others in the setup of Equalizer APO.
    foreign: usize,
    /// The sound of the output gets to Equalizer APO, if that is known.
    arrives: Option<bool>,
}

/// Longer than Equalizer APO needs to read a new setup.
const PROBE_SECONDS: usize = 3;

impl App {
    pub(super) fn start_check(&mut self) {
        let facts = self.backend.facts().ok();
        let uses_apo = self.model.session.method == OutputMethod::Apo;
        let foreign = if uses_apo && self.backend.apo_installed() {
            self.backend.verify_apo().unwrap_or_default()
        } else {
            0
        };
        let output = self.output().filter(|d| uses_apo && d.has_apo);
        let output = output.map(|d| d.guid().to_owned());
        let last_check = self.backend.last_check();
        let probe = output.and_then(|output| {
            let length = PROBE_SECONDS * eq_voice::SAMPLE_RATE as usize;
            Some(Probe {
                output,
                silence: self.backend.play(vec![0.0; length].into()).ok()?,
                last_check,
            })
        });
        let observed = Observed {
            facts,
            foreign,
            arrives: None,
        };
        self.check = Check::Running(probe, observed);
    }

    pub(super) fn update_check(&mut self) {
        let Check::Running(probe, observed) = &mut self.check else {
            return;
        };
        if let Some(running) = probe {
            if self.backend.last_check() != running.last_check {
                observed.arrives = Some(true);
            } else if running.silence.is_finished() {
                let played = probe.take().is_some_and(|p| p.silence.finish().is_ok());
                observed.arrives = played.then_some(false);
            } else {
                return;
            }
        }
        let observed = std::mem::take(observed);
        self.check = Check::Done(self.findings(&observed));
    }

    fn findings(&self, observed: &Observed) -> Vec<Finding> {
        let mut findings = self.sound_findings(observed);
        if self.model.session.microphone.enabled {
            findings.extend(self.microphone_findings(observed.facts.as_ref()));
        }
        if observed.facts.is_none() {
            findings.push(Finding::new(
                Verdict::Note,
                tr(
                    "Windows의 소리 상태를 일부 확인하지 못했습니다",
                    "Couldn't check everything about the sound in Windows",
                ),
                tr(
                    "프로그램이 쓰는 장치와 오디오 향상 설정은 결과에 없습니다. 다시 점검하세요.",
                    "The devices that programs use and the audio enhancements are missing here. Check again.",
                ),
            ));
        }
        findings
    }

    fn sound_findings(&self, observed: &Observed) -> Vec<Finding> {
        use Verdict::*;
        let mut findings = Vec::new();
        let session = &self.model.session;
        if !session.enabled {
            let off = Finding::new(
                Bad,
                tr("이퀄라이저가 꺼져 있습니다", "The equalizer is off"),
                "",
            );
            findings.push(off.with(Remedy::SwitchOn(Page::Sound)));
        } else if session.profile.is_neutral() {
            findings.push(Finding::new(
                Bad,
                tr(
                    "지금 설정은 소리를 바꾸지 않습니다",
                    "The current settings don't change the sound",
                ),
                tr(
                    "소리 화면에서 프리셋을 고르거나 점을 움직이세요.",
                    "Pick a preset or move a point on the Sound page.",
                ),
            ));
        } else {
            findings.push(Finding::new(
                Good,
                tr("이퀄라이저가 켜져 있습니다", "The equalizer is on"),
                "",
            ));
        }
        if let Some(notice) = self.sound_notice() {
            findings.push(Finding::new(Bad, notice.text, "").with(notice.remedy));
            return findings;
        }
        let Some(output) = self.output() else {
            let missing = Finding::new(
                Bad,
                tr("출력 장치가 없습니다", "There is no output device"),
                "",
            );
            findings.push(missing.with(Remedy::OpenSoundSettings));
            return findings;
        };
        if session.method == OutputMethod::Relay {
            let text = tr!(
                "소리를 {}(으)로 보내고 있습니다",
                "Sending the sound to {}",
                output.name
            );
            findings.push(Finding::new(Good, text, ""));
            return findings;
        }

        let unknown = Facts::default();
        let facts = observed.facts.as_ref().unwrap_or(&unknown);
        if facts.effects_off.contains(&output.id) {
            findings.push(effects_off(output));
        } else {
            findings.push(match observed.arrives {
                Some(true) => Finding::new(
                    Good,
                    tr!("{}의 소리가 정상적으로 처리되고 있습니다", "Sound on {} is being processed", output.name),
                    "",
                ),
                Some(false) => Finding::new(
                    Bad,
                    tr!("{}에 설정했지만 소리가 처리되지 않습니다", "{} is set up, but its sound isn't being processed", output.name),
                    tr(
                        "PC를 재부팅하세요. 그래도 해결되지 않으면 설정을 다시 하세요.",
                        "Restart your PC. If that doesn't help, set it up again.",
                    ),
                )
                .with(Remedy::SetUp(Page::Sound)),
                None => Finding::new(
                    Note,
                    tr(
                        "소리가 처리되는지 확인하지 못했습니다",
                        "Couldn't tell whether the sound is being processed",
                    ),
                    tr(
                        "다른 프로그램이 장치를 독점하고 있을 수 있습니다. 그 프로그램을 끄고 다시 점검하세요.",
                        "Another program may have exclusive use of the device. Close it and check again.",
                    ),
                ),
            });
        }
        // They would play the original sound on another device.
        for (device, programs) in elsewhere(&facts.playing, &self.devices, |d| d.has_apo) {
            findings.push(
                Finding::new(
                    Bad,
                    tr!("{programs}의 소리가 다른 장치로 나갑니다: {}", "{programs} plays on another device: {}", device.name),
                    tr(
                        "이퀄라이저가 적용되지 않은 장치입니다. 그 프로그램의 출력 장치를 Windows 기본값으로 바꾸세요.",
                        "It has no equalizer. Set the program's output device to the Windows default.",
                    ),
                )
                .with(Remedy::OpenSoundSettings),
            );
        }
        if facts.evened_out.contains(&output.id) && session.profile.leveling > 0.0 {
            findings.push(Finding::new(
                Note,
                tr(
                    "Windows의 '음량 균등화'도 켜져 있습니다",
                    "Loudness Equalization in Windows is also on",
                ),
                tr(
                    "'작은 소리 키우기'와 함께 쓰면 큰 소리와 작은 소리의 차이가 거의 없어집니다. 하나만 쓰세요.",
                    "Together with 'Boost quiet sounds', it leaves almost no difference between loud and quiet. Use only one.",
                ),
            ));
        }
        if observed.foreign > 0 {
            findings.push(Finding::new(
                Note,
                tr!("Equalizer APO에 다른 설정 {}개가 있습니다", "Other settings found in Equalizer APO: {}",
                    observed.foreign
                ),
                tr(
                    "이 앱의 소리에 함께 적용됩니다. 원하지 않으면 Equalizer APO의 config.txt에서 지우세요.",
                    "They apply on top of this app. To avoid that, remove them from config.txt of Equalizer APO.",
                ),
            ));
        }
        findings
    }

    fn microphone_findings(&self, facts: Option<&Facts>) -> Vec<Finding> {
        use Verdict::*;
        let mut findings = Vec::new();
        if let Some(notice) = self.microphone_notice() {
            findings.push(Finding::new(Bad, notice.text, "").with(notice.remedy));
            return findings;
        }
        let Some(microphone) = self.microphone() else {
            return findings;
        };
        let name = &microphone.name;
        let is_known = facts.is_some();
        let unknown = Facts::default();
        let facts = facts.unwrap_or(&unknown);
        if facts.effects_off.contains(&microphone.id) {
            findings.push(effects_off(microphone));
        }
        let is_ours = |d: &Device| d.id == microphone.id;
        for (device, programs) in elsewhere(&facts.recording, &self.mic.devices, is_ours) {
            findings.push(Finding::new(
                Bad,
                tr!(
                    "{programs}에서 다른 마이크를 쓰고 있습니다: {}",
                    "{programs} uses another microphone: {}",
                    device.name
                ),
                tr!(
                    "소음 제거는 {name}에만 적용됩니다. 그 프로그램의 입력 장치를 바꾸세요.",
                    "Noise removal only works on {name}. Change the input device of the program."
                ),
            ));
        }
        let used = facts.recording.iter().any(|u| u.device == microphone.id);
        findings.push(match (self.mic.status.streams > 0, used) {
            (true, _) => Finding::new(
                Good,
                tr!(
                    "{name}의 소음을 지우고 있습니다",
                    "Removing noise from {name}"
                ),
                timing(
                    self.mic.voice.delay + self.mic.status.delay,
                    self.mic.status.gaps,
                ),
            ),
            (false, true) => Finding::new(
                Bad,
                tr!(
                    "{name}에 설정했지만 소리가 처리되지 않습니다",
                    "{name} is set up, but its sound isn't being processed"
                ),
                tr("PC를 재부팅하세요.", "Restart your PC."),
            ),
            (false, false) if !is_known => return findings,
            (false, false) => Finding::new(
                Note,
                tr(
                    "지금 마이크를 쓰는 프로그램이 없습니다",
                    "No program is using the microphone right now",
                ),
                tr(
                    "Discord로 통화하면서 다시 점검하면 마이크도 확인합니다.",
                    "Check again during a Discord call to include the microphone.",
                ),
            ),
        });
        findings
    }
}

/// How late the voice is, and whether parts of it got lost.
fn timing(delay: f32, gaps: u64) -> String {
    let delay = 1000.0 * delay;
    let gaps = match gaps {
        0 => tr("0번", "0").into(),
        n => tr!("{n}번", "{n}"),
    };
    tr!(
        "목소리가 약 {delay:.0}ms 늦게 전달됩니다. 앱을 켠 뒤 끊긴 횟수: {gaps}",
        "Your voice is sent about {delay:.0} ms late. Dropouts since the app started: {gaps}"
    )
}

fn effects_off(device: &Device) -> Finding {
    Finding::new(
        Verdict::Bad,
        tr!("Windows에서 {}의 오디오 향상이 꺼져 있습니다", "Audio enhancements are off for {} in Windows", device.name),
        tr(
            "소리 설정에서 이 장치를 열고 '오디오 향상'을 '장치 기본 효과'로 바꾸세요.",
            "Open the device in the sound settings and set 'Audio enhancements' to 'Device Default Effects'.",
        ),
    )
    .with(Remedy::OpenSoundSettings)
}

/// The devices apart from the right ones that programs use, with their names.
fn elsewhere<'a>(
    uses: &[Use],
    devices: &'a [Device],
    is_right: impl Fn(&Device) -> bool,
) -> Vec<(&'a Device, String)> {
    let mut found: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    for used in uses {
        let index = devices.iter().position(|d| d.id == used.device);
        if let Some(index) = index.filter(|i| !is_right(&devices[*i])) {
            let program = &used.program;
            let name = program
                .rsplit_once('.')
                .map_or(&**program, |(name, _)| name);
            found.entry(index).or_default().push(name);
        }
    }
    let found = found.into_iter();
    found
        .map(|(index, names)| (&devices[index], names.join(", ")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_how_late_the_voice_is_and_how_often_it_broke_up() {
        let text = timing(0.04, 0);
        assert!(text.contains("40ms") && text.ends_with(": 0번"));
        assert!(timing(0.04, 3).ends_with(": 3번"));
    }
}
