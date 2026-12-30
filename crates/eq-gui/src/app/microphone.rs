//! The microphone: its filter, test recordings and the voice of the user.

use super::*;
use crate::ui::microphone::{self, Action, View};
use crate::ui::widgets::{Icon, device_button};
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
            self.notify(ctx, problem, None);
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
                self.notify(
                    ctx,
                    "내 목소리를 등록했습니다. 이제 다른 사람 목소리를 막습니다.",
                    None,
                );
            }
            Err(problem) => self.mic.enroll_error = Some(problem),
        }
    }

    pub(super) fn microphone_menu(&mut self, ui: &mut Ui) {
        let name = self
            .microphone()
            .map_or("마이크 없음".into(), |d| d.name.clone());
        let ok = self.notice().is_none();
        let color = if ok { theme::ACCENT } else { theme::WARNING };
        let response = device_button(ui, &name, Icon::Mic, color, "마이크 선택");
        let device = &mut self.model.session.microphone.device;
        egui::Popup::menu(&response).show(|ui| {
            ui.set_min_width(220.0);
            ui.selectable_value(device, None, "Windows 기본 마이크 따르기");
            ui.separator();
            for microphone in &self.mic.devices {
                let id = Some(microphone.id.clone());
                ui.selectable_value(device, id, &microphone.name);
            }
        });
    }

    pub(super) fn microphone_view(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 12.0;
        self.banner(ui);
        let view = View {
            notice: self.notice().is_some(),
            in_use: self.mic.status.streams > 0,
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
            Action::Record => {
                self.mic.reached = false;
                self.mic.test.record(backend, &device)
            }
            Action::Stop => {
                self.mic.test.stop();
                Ok(())
            }
            Action::Play(heard) => {
                let config = &self.model.session.microphone.voice;
                self.mic.test.play(backend, heard, config)
            }
        };
        self.report(ui.ctx(), "녹음하거나 재생하지 못했습니다", result);
    }
}
