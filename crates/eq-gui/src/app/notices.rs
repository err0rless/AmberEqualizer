//! Reasons why the user would not hear what they have set, with a remedy.

use super::*;

pub(super) struct Notice {
    pub(super) text: String,
    pub(super) remedy: Remedy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remedy {
    /// A dialog explains the setup.
    SetUp(Page),
    /// The same when there is nothing left to do in it.
    ShowSetup(Page),
    SwitchOn(Page),
    Retry,
    UseDefaultMicrophone,
    OpenSoundSettings,
    Quit,
}

impl Remedy {
    pub fn label(self) -> &'static str {
        match self {
            Self::SetUp(_) => "설정하기",
            Self::ShowSetup(_) => "설정 보기",
            Self::SwitchOn(_) => "켜기",
            Self::Retry => "다시 시도",
            Self::UseDefaultMicrophone => "기본 마이크 사용",
            Self::OpenSoundSettings => "소리 설정 열기",
            Self::Quit => "종료",
        }
    }
}

fn notice(remedy: Remedy, text: impl Into<String>) -> Option<Notice> {
    Some(Notice {
        text: text.into(),
        remedy,
    })
}

impl App {
    /// What is wrong on the current page.
    pub(super) fn notice(&self) -> Option<Notice> {
        match self.page {
            Page::Sound => self.sound_notice(),
            Page::Microphone => self.microphone_notice(),
            Page::Volume | Page::Games | Page::Settings => None,
        }
    }

    pub(super) fn remedy(&mut self, ctx: &Context, remedy: Remedy) {
        match remedy {
            Remedy::SetUp(page) | Remedy::ShowSetup(page) => self.open(match page {
                Page::Microphone => Dialog::Microphone,
                _ => Dialog::Output,
            }),
            Remedy::SwitchOn(page) => match page {
                Page::Microphone => self.model.session.microphone.enabled = true,
                _ => self.model.session.enabled = true,
            },
            Remedy::Retry => self.apo_error = self.apo_error.take().map(|(e, _)| (e, 0.0)),
            Remedy::UseDefaultMicrophone => self.model.session.microphone.device = None,
            Remedy::OpenSoundSettings => self.outcome(ctx, Outcome::OpenSoundSettings),
            Remedy::Quit => self.outcome(ctx, Outcome::Quit),
        }
    }

    pub(super) fn sound_notice(&self) -> Option<Notice> {
        if self.model.session.method == OutputMethod::Relay {
            return self.relay_notice();
        }
        if !self.backend.apo_installed() {
            return notice(
                Remedy::SetUp(Page::Sound),
                "아직 소리에 적용되지 않습니다. Equalizer APO를 설치하세요.",
            );
        }
        let device = self.output()?;
        if !device.has_apo {
            let name = &device.name;
            return notice(
                Remedy::SetUp(Page::Sound),
                format!("아직 소리에 적용되지 않습니다. {name}에 한 번만 설정하면 됩니다."),
            );
        }
        self.apo_notice()
    }

    fn relay_notice(&self) -> Option<Notice> {
        match &self.status.state {
            State::NoOutput => notice(
                Remedy::SetUp(Page::Sound),
                "듣는 장치를 찾을 수 없습니다. 장치를 선택하세요.",
            ),
            State::SameDevice => notice(
                Remedy::OpenSoundSettings,
                "Windows 기본 출력이 듣는 장치와 같아 중계할 수 없습니다. 기본 출력을 다른 장치로 바꾸세요.",
            ),
            State::NoDefaultDevice => {
                notice(Remedy::OpenSoundSettings, "Windows에 출력 장치가 없습니다.")
            }
            State::Failed(reason) => notice(
                Remedy::SetUp(Page::Sound),
                format!("중계하지 못했습니다. 재시도 중입니다: {reason}"),
            ),
            State::Starting | State::Idle | State::Monitoring | State::Relaying => None,
        }
    }

    pub(super) fn microphone_notice(&self) -> Option<Notice> {
        if !self.model.session.microphone.enabled {
            return None;
        }
        if !self.backend.apo_installed() {
            return notice(
                Remedy::SetUp(Page::Microphone),
                "아직 마이크에 적용되지 않습니다. Equalizer APO를 설치하세요.",
            );
        }
        let Some(device) = self.microphone() else {
            // The chosen one is missing, the default one may be there.
            return if self.microphones.is_empty() {
                notice(
                    Remedy::OpenSoundSettings,
                    "마이크가 연결되어 있지 않습니다.",
                )
            } else {
                notice(
                    Remedy::UseDefaultMicrophone,
                    "선택한 마이크가 연결되어 있지 않습니다.",
                )
            };
        };
        if !device.has_apo {
            let name = &device.name;
            return notice(
                Remedy::SetUp(Page::Microphone),
                format!("아직 마이크에 적용되지 않습니다. {name}에 한 번만 설정하면 됩니다."),
            );
        }
        if let Some(notice) = self.apo_notice() {
            return Some(notice);
        }
        if self.voice_status.failed {
            return notice(
                Remedy::Quit,
                "소음 제거를 시작하지 못해 마이크 소리가 그대로 전달됩니다. 앱을 다시 시작하세요.",
            );
        }
        if self.needs_reboot() {
            return notice(
                Remedy::ShowSetup(Page::Microphone),
                "설정은 끝났지만 Windows가 아직 적용하지 않았습니다. PC를 재부팅하세요.",
            );
        }
        None
    }

    /// Windows has not loaded the plugin for the current microphone yet.
    pub(super) fn needs_reboot(&self) -> bool {
        let device = self.microphone().map(|d| &d.id);
        device.is_some() && device == self.mic_unreached.as_ref()
    }

    fn apo_notice(&self) -> Option<Notice> {
        let (reason, _) = self.apo_error.as_ref()?;
        notice(
            Remedy::Retry,
            format!("설정을 모두 적용하지 못했습니다: {reason}"),
        )
    }
}
