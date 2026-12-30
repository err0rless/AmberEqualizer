//! Reasons why the user would not hear what they have set, with a remedy.

use super::*;
use eq_core::tr;

pub(super) struct Notice {
    pub(super) text: String,
    pub(super) remedy: Remedy,
}

fn notice(remedy: Remedy, text: impl Into<String>) -> Option<Notice> {
    Some(Notice {
        text: text.into(),
        remedy,
    })
}

impl App {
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
            Remedy::OpenSoundSettings => self.open_sound_settings(ctx),
            Remedy::Quit => self.quit(ctx),
        }
    }

    pub(super) fn sound_notice(&self) -> Option<Notice> {
        if self.model.session.method == OutputMethod::Relay {
            return self.relay_notice();
        }
        if !self.backend.apo_installed() {
            return notice(
                Remedy::SetUp(Page::Sound),
                tr(
                    "아직 소리에 적용되지 않았습니다. Equalizer APO를 설치하세요.",
                    "Your sound isn't being changed yet. Install Equalizer APO.",
                ),
            );
        }
        let device = self.output()?;
        if !device.has_apo {
            let name = &device.name;
            return notice(
                Remedy::SetUp(Page::Sound),
                tr!(
                    "아직 소리에 적용되지 않았습니다. {name}에 한 번만 설정하면 됩니다.",
                    "Your sound isn't being changed yet. Set up {name} once and you're done."
                ),
            );
        }
        self.apo_notice()
    }

    fn relay_notice(&self) -> Option<Notice> {
        match &self.status.state {
            State::NoOutput => notice(
                Remedy::SetUp(Page::Sound),
                tr(
                    "듣는 장치를 찾을 수 없습니다. 장치를 선택하세요.",
                    "The device you listen on is missing. Choose a device.",
                ),
            ),
            State::SameDevice => notice(
                Remedy::OpenSoundSettings,
                tr(
                    "Windows 기본 출력과 듣는 장치가 같아 중계할 수 없습니다. 기본 출력을 다른 장치로 바꾸세요.",
                    "The Windows default output is also the device you listen on, so relaying isn't possible. Set another default output.",
                ),
            ),
            State::NoDefaultDevice => notice(
                Remedy::OpenSoundSettings,
                tr(
                    "Windows에 출력 장치가 없습니다.",
                    "Windows has no output device.",
                ),
            ),
            State::Failed(reason) => notice(
                Remedy::SetUp(Page::Sound),
                tr!(
                    "중계하지 못해 다시 시도하고 있습니다: {reason}",
                    "Relaying failed. Trying again: {reason}"
                ),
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
                tr(
                    "아직 마이크에 적용되지 않았습니다. Equalizer APO를 설치하세요.",
                    "Your microphone isn't being processed yet. Install Equalizer APO.",
                ),
            );
        }
        let Some(device) = self.microphone() else {
            // The chosen one is missing, the default one may be there.
            return if self.mic.devices.is_empty() {
                notice(
                    Remedy::OpenSoundSettings,
                    tr(
                        "마이크가 연결되어 있지 않습니다.",
                        "No microphone is connected.",
                    ),
                )
            } else {
                notice(
                    Remedy::UseDefaultMicrophone,
                    tr(
                        "선택한 마이크가 연결되어 있지 않습니다.",
                        "The microphone you chose isn't connected.",
                    ),
                )
            };
        };
        if !device.has_apo {
            let name = &device.name;
            return notice(
                Remedy::SetUp(Page::Microphone),
                tr!(
                    "아직 마이크에 적용되지 않았습니다. {name}에 한 번만 설정하면 됩니다.",
                    "Your microphone isn't being processed yet. Set up {name} once and you're done."
                ),
            );
        }
        if let Some(notice) = self.apo_notice() {
            return Some(notice);
        }
        if self.mic.voice.failed {
            return notice(
                Remedy::Quit,
                tr(
                    "소음 제거를 시작하지 못해 마이크 소리를 그대로 전달하고 있습니다. 앱을 다시 시작하세요.",
                    "Noise removal couldn't start, so your microphone is sent as it is. Restart the app.",
                ),
            );
        }
        if self.needs_reboot() {
            return notice(
                Remedy::ShowSetup(Page::Microphone),
                tr(
                    "설정은 끝났지만 Windows가 아직 적용하지 않았습니다. PC를 재부팅하세요.",
                    "Setup is done, but Windows hasn't applied it yet. Restart your PC.",
                ),
            );
        }
        None
    }

    fn apo_notice(&self) -> Option<Notice> {
        let (reason, _) = self.apo_error.as_ref()?;
        notice(
            Remedy::Retry,
            tr!(
                "일부 설정을 적용하지 못했습니다: {reason}",
                "Some settings couldn't be applied: {reason}"
            ),
        )
    }
}
