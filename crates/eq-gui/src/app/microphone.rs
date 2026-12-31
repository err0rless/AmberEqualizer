//! The microphone: its filter, test recordings and the voice of the user.

use eframe::egui::RectAlign;
use eq_audio::Shortcut;
use eq_core::tr;

use super::*;
use crate::ui::chrome::{self, Alarm, End};
use crate::ui::menus::{choice, menu, separator};
use crate::ui::microphone::{self, Action, View};
use crate::ui::widgets::Icon;
use crate::voice::{Enrollment, Test, VoiceStatus};

#[derive(Default)]
pub(super) struct MicState {
    pub(super) devices: Vec<Device>,
    pub(super) status: MicStatus,
    pub(super) voice: VoiceStatus,
    pub(super) test: Test,
    pub(super) enrollment: Option<Enrollment>,
    pub(super) enroll_error: Option<String>,
    /// The current recording has reached the plugin.
    reached: bool,
    /// Id of the microphone whose last one did not although the plugin is set up.
    pub(super) unreached: Option<String>,
    pub(super) input: LevelMeter,
    pub(super) output: LevelMeter,
}

impl App {
    /// The chosen microphone, or the Windows default.
    pub(super) fn microphone(&self) -> Option<&Device> {
        let id = self.model.session.microphone.device.as_ref();
        self.mic.devices.iter().find(|d| match id {
            Some(id) => d.id == *id,
            None => d.is_default,
        })
    }

    /// Windows has not loaded the plugin for the current microphone yet.
    pub(super) fn needs_reboot(&self) -> bool {
        let device = self.microphone().map(|d| &d.id);
        device.is_some() && device == self.mic.unreached.as_ref()
    }

    /// Continues recordings that run in the background.
    pub(super) fn update_recordings(&mut self, ctx: &Context) {
        let was_recording = self.mic.test.is_recording();
        self.mic.reached |= was_recording && self.mic.status.streams > 0;
        let config = &self.model.session.microphone.voice;
        let problem = self.mic.test.update(&mut *self.backend, config);
        if was_recording && !self.mic.test.is_recording() && problem.is_none() {
            let expected = self.voice.is_some() && !self.mic.reached;
            let device = self.microphone().filter(|d| d.has_apo && expected);
            self.mic.unreached = device.map(|d| d.id.clone());
        }
        if let Some(problem) = problem {
            self.notify(ctx, Toast::problem(problem));
        }

        let Some(result) = self.mic.enrollment.as_mut().and_then(Enrollment::result) else {
            return;
        };
        self.mic.enrollment = None;
        match result {
            Ok(print) => {
                let microphone = &mut self.model.session.microphone;
                microphone.voice.print = Some(print);
                microphone.voice.lock = true;
                // Nobody enrols without wanting to use it.
                microphone.enabled = true;
                self.dialog = None;
                let title = tr("내 목소리를 등록했습니다", "Your voice is enrolled");
                let detail = tr(
                    "이제 다른 사람의 목소리를 막습니다",
                    "Other voices are now blocked",
                );
                self.notify(ctx, Toast::done(title).detail(detail));
            }
            Err(problem) => self.mic.enroll_error = Some(problem),
        }
    }

    /// Shows the microphone in use and lets the user choose another one.
    pub(super) fn microphone_end(&mut self, ui: &mut Ui, rect: Rect) {
        let name = self
            .microphone()
            .map_or(tr("마이크 없음", "No microphone").into(), |d| {
                d.name.clone()
            });
        let is_broken = self.microphone_notice().is_some();
        let is_muted = self.keys.status.is_muted;
        let end = End {
            icon: if is_muted { Icon::MicMuted } else { Icon::Mic },
            name: &name,
            label: &name,
            state: match (self.model.session.microphone.enabled, is_broken) {
                _ if is_muted => tr("마이크 음소거됨", "Microphone muted"),
                (false, _) => tr("소음 제거 꺼짐", "Noise removal off"),
                (true, true) => tr("적용되지 않음", "Not working yet"),
                (true, false) => tr("소음 제거 켜짐", "Noise removal on"),
            },
            hint: tr("마이크 선택", "Choose a microphone"),
            is_broken,
            alarm: is_muted.then(|| Alarm {
                button: tr("음소거 해제", "Unmute"),
                name: tr("마이크 음소거 해제", "Unmute the microphone"),
            }),
            switch: tr("마이크 소음 제거", "Microphone noise removal"),
            switch_hint: if self.page == Page::Microphone {
                tr(
                    "마이크 소음 제거 켜기/끄기 (Space)",
                    "Turn microphone noise removal on or off (Space)",
                )
            } else {
                tr(
                    "마이크 소음 제거 켜기/끄기",
                    "Turn microphone noise removal on or off",
                )
            },
        };
        let microphone = &mut self.model.session.microphone;
        let (response, is_ended) = chrome::end(ui, rect, &end, &mut microphone.enabled);
        menu(&response, RectAlign::TOP_START, |ui| {
            let device = &mut microphone.device;
            if choice(
                ui,
                tr("Windows 기본 마이크 사용", "Follow the Windows default"),
                device.is_none(),
            )
            .clicked()
            {
                *device = None;
            }
            separator(ui);
            for microphone in &self.mic.devices {
                let is_chosen = device.as_ref() == Some(&microphone.id);
                if choice(ui, &microphone.name, is_chosen).clicked() {
                    *device = Some(microphone.id.clone());
                }
            }
        });
        if is_ended {
            self.toggle_mute();
        }
    }

    /// Mutes the microphone in Windows, or ends that.
    pub(super) fn toggle_mute(&mut self) {
        if self.microphone().is_some() {
            self.backend.toggle_mute();
            self.keys.expect_mute(!self.keys.status.is_muted);
        }
    }

    pub(super) fn microphone_view(&mut self, ui: &mut Ui) {
        let notice = self.microphone_notice();
        let view = View {
            notice: notice.as_ref().map(|n| (&*n.text, n.remedy)),
            in_use: self.mic.status.streams > 0,
            key_status: &self.keys.status,
            keys: self.model.session.keys(),
            own_sounds: self.keys.has_own(),
            recording: self.keys.recording(),
            playing: self.keys.playing(),
            lock: self.mic.voice.lock,
            device: self.microphone().map(|d| d.name.clone()),
            input: self.mic.input.level(),
            output: self.mic.output.level(),
            test: self.mic.test.state(),
            findings: self.mic.test.findings(&self.model.session.microphone),
            autostart: self.autostart,
        };
        let settings = &mut self.model.session.microphone;
        let Some(action) = microphone::show(ui, settings, &view) else {
            return;
        };
        let device = self.microphone().map(|d| d.id.clone()).unwrap_or_default();
        let backend = &mut *self.backend;
        let result = match action {
            Action::Enroll => {
                self.mic.enroll_error = None;
                self.open(Dialog::Enroll);
                Ok(())
            }
            Action::Remedy(remedy) => return self.remedy(ui.ctx(), remedy),
            Action::Autostart(on) => return self.set_autostart(ui.ctx(), on),
            Action::Mute => {
                self.toggle_mute();
                Ok(())
            }
            Action::Key(key) => return self.set_key(ui.ctx(), Shortcut::Mute, key),
            Action::TrySounds(sound) => self.try_mute_sounds(sound),
            Action::PlaySound(which) => self.play_mute_sound(which),
            Action::StopSound => {
                self.keys.stop();
                Ok(())
            }
            Action::RecordSound(which) => self.record_mute_sound(which),
            Action::FinishSound => return self.finish_recording(ui.ctx()),
            Action::PickSound(which) => return self.pick_mute_sound(ui.ctx(), which),
            Action::Record => {
                self.keys.stop();
                self.mic.reached = false;
                self.mic.test.record(backend, &device)
            }
            Action::Stop => {
                self.mic.test.stop();
                Ok(())
            }
            Action::Play(heard) => {
                self.keys.stop();
                let config = &self.model.session.microphone.voice;
                self.mic.test.play(backend, heard, config)
            }
        };
        self.report(
            ui.ctx(),
            tr("녹음하거나 재생하지 못했습니다", "Couldn't record or play"),
            result,
        );
    }
}
