//! Finds out why the sound does not change.

use std::collections::BTreeMap;

use eq_audio::{Facts, Use};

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
    facts: Facts,
    /// Commands of others in the setup of Equalizer APO.
    foreign: usize,
    /// The sound of the output gets to Equalizer APO, if that is known.
    arrives: Option<bool>,
}

/// Longer than Equalizer APO needs to read a new setup.
const PROBE_SECONDS: usize = 3;

impl App {
    pub(super) fn start_check(&mut self) {
        let facts = self.backend.facts().unwrap_or_default();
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
            findings.extend(self.microphone_findings(&observed.facts));
        }
        findings
    }

    fn sound_findings(&self, observed: &Observed) -> Vec<Finding> {
        use Verdict::*;
        let mut findings = Vec::new();
        let session = &self.model.session;
        if !session.enabled {
            let off = Finding::new(Bad, "이퀄라이저가 꺼져 있습니다", "");
            findings.push(off.with(Remedy::SwitchOn(Page::Sound)));
        } else if session.profile.is_neutral() {
            findings.push(Finding::new(
                Bad,
                "지금 설정은 소리를 바꾸지 않습니다",
                "소리 화면에서 프리셋을 고르거나 점을 움직이세요.",
            ));
        } else {
            findings.push(Finding::new(Good, "이퀄라이저가 켜져 있습니다", ""));
        }
        if let Some(notice) = self.sound_notice() {
            findings.push(Finding::new(Bad, notice.text, "").with(notice.remedy));
            return findings;
        }
        let Some(output) = self.output() else {
            let missing = Finding::new(Bad, "출력 장치가 없습니다", "");
            findings.push(missing.with(Remedy::OpenSoundSettings));
            return findings;
        };
        if session.method == OutputMethod::Relay {
            let text = format!("{}로 소리를 보내고 있습니다", output.name);
            findings.push(Finding::new(Good, text, ""));
            return findings;
        }

        let facts = &observed.facts;
        if facts.effects_off.contains(&output.id) {
            findings.push(effects_off(output));
        } else {
            findings.push(match observed.arrives {
                Some(true) => Finding::new(
                    Good,
                    format!("{}의 소리가 실제로 처리되고 있습니다", output.name),
                    "",
                ),
                Some(false) => Finding::new(
                    Bad,
                    format!("{}에 설정했지만 소리가 처리되지 않습니다", output.name),
                    "PC를 재부팅하세요. 그래도 같으면 설정을 다시 하세요.",
                )
                .with(Remedy::SetUp(Page::Sound)),
                None => Finding::new(
                    Note,
                    "소리가 처리되는지 확인하지 못했습니다",
                    "다른 프로그램이 장치를 혼자 쓰고 있을 수 있습니다. 끄고 다시 점검하세요.",
                ),
            });
        }
        // They would play the original sound on another device.
        for (device, programs) in elsewhere(&facts.playing, &self.devices, |d| d.has_apo) {
            findings.push(
                Finding::new(
                    Bad,
                    format!("{programs}의 소리는 {}로 나갑니다", device.name),
                    "이퀄라이저가 없는 장치입니다. 그 프로그램의 출력 장치를 Windows 기본값으로 바꾸세요.",
                )
                .with(Remedy::OpenSoundSettings),
            );
        }
        if facts.evened_out.contains(&output.id) && session.profile.leveling > 0.0 {
            findings.push(Finding::new(
                Note,
                "Windows의 '음량 균등화'도 켜져 있습니다",
                "'작은 소리 키우기'와 겹치면 크고 작은 소리의 차이가 거의 없어집니다. 하나만 쓰세요.",
            ));
        }
        if observed.foreign > 0 {
            findings.push(Finding::new(
                Note,
                format!(
                    "Equalizer APO에 다른 설정 {}개가 있습니다",
                    observed.foreign
                ),
                "이 앱의 소리에 더해집니다. 원하지 않으면 Equalizer APO의 config.txt에서 지우세요.",
            ));
        }
        findings
    }

    fn microphone_findings(&self, facts: &Facts) -> Vec<Finding> {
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
        if facts.effects_off.contains(&microphone.id) {
            findings.push(effects_off(microphone));
        }
        let is_ours = |d: &Device| d.id == microphone.id;
        for (device, programs) in elsewhere(&facts.recording, &self.mic.devices, is_ours) {
            findings.push(Finding::new(
                Bad,
                format!("{programs}에서 {}를 쓰고 있습니다", device.name),
                format!("소음 제거는 {name}에만 적용됩니다. 그 프로그램의 입력 장치를 바꾸세요."),
            ));
        }
        let used = facts.recording.iter().any(|u| u.device == microphone.id);
        findings.push(match (self.mic.status.streams > 0, used) {
            (true, _) => Finding::new(
                Good,
                format!("{name}의 소음을 지우고 있습니다"),
                timing(&self.mic.status),
            ),
            (false, true) => Finding::new(
                Bad,
                format!("{name}에 설정했지만 소리가 처리되지 않습니다"),
                "PC를 재부팅하세요.",
            ),
            (false, false) => Finding::new(
                Note,
                "지금 마이크를 쓰는 프로그램이 없습니다",
                "Discord에서 통화 중일 때 다시 점검하면 마이크까지 확인합니다.",
            ),
        });
        findings
    }
}

/// How late the voice is, and whether parts of it got lost.
fn timing(status: &MicStatus) -> String {
    let filter = eq_voice::LATENCY as f32 / eq_voice::SAMPLE_RATE as f32;
    let delay = 1000.0 * (filter + status.delay);
    let gaps = match status.gaps {
        0 => "끊긴 적이 없습니다".into(),
        n => format!("{n}번 끊겼습니다"),
    };
    format!("목소리가 약 {delay:.0}ms 늦게 나갑니다. 앱을 켠 뒤 {gaps}.")
}

fn effects_off(device: &Device) -> Finding {
    Finding::new(
        Verdict::Bad,
        format!("Windows에서 {}의 오디오 향상이 꺼져 있습니다", device.name),
        "소리 설정에서 이 장치를 열고 '오디오 향상'을 '장치 기본 효과'로 바꾸세요.",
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
        let mut status = MicStatus {
            delay: 0.01,
            ..MicStatus::default()
        };
        let text = timing(&status);
        assert!(text.contains("40ms") && text.contains("끊긴 적이 없습니다"));
        status.gaps = 3;
        assert!(timing(&status).contains("3번 끊겼습니다"));
    }
}
