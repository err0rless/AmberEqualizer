//! The dialog that is open, and what follows from it.

use super::*;
use crate::ui::dialogs;
use crate::ui::headphones::Search;

impl App {
    pub(super) fn choose_headphones(&mut self) {
        let device = self.output().map_or("", |d| &d.name);
        self.open(Dialog::Headphones(Search::new(device)));
    }

    pub(super) fn open(&mut self, dialog: Dialog) {
        // It would go on behind another dialog.
        self.mic.enrollment = None;
        self.cancel_download();
        self.dialog = Some(dialog);
        self.dialog_is_new = true;
    }

    pub(super) fn show_dialog(&mut self, ctx: &Context) {
        dialogs::dim(ctx, self.dialog.is_some());
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let is_new = std::mem::take(&mut self.dialog_is_new);
        if is_new {
            let clicked = ctx.interaction_snapshot(|i| i.clicked);
            let button = clicked.and_then(|id| ctx.read_response(id));
            self.dialog_from = button.map(|response| response.rect);
        }
        let system = System {
            devices: &self.devices,
            output: self.output(),
            status: &self.status,
            apo_installed: self.backend.apo_installed(),
            installing: self.installing.running.as_ref().map(|i| i.step()),
            install_error: self.installing.error.as_deref(),
            microphone: self.microphone(),
            needs_reboot: self.needs_reboot(),
            newly_set_up: &self.newly_set_up,
            enrollment: self.mic.enrollment.as_ref(),
            enroll_error: self.mic.enroll_error.as_deref(),
        };
        // The system borrows the app, so the settings are edited on the side.
        let mut session = self.model.session.clone();
        let from = self.dialog_from;
        let outcome = dialogs::show(ctx, &mut dialog, &mut session, &system, is_new, from);
        self.model.session = session;
        if outcome.keeps_open() {
            self.dialog = Some(dialog);
        }
        self.outcome(ctx, outcome);
    }

    fn outcome(&mut self, ctx: &Context, outcome: Outcome) {
        match outcome {
            Outcome::Open => {}
            Outcome::Close => {
                self.mic.enrollment = None;
                self.cancel_download();
            }
            Outcome::InstallApo => self.start_installation(),
            Outcome::StartEnrollment => {
                self.mic.test.stop();
                self.mic.enroll_error = None;
                let device = self.microphone().map(|d| d.id.clone()).unwrap_or_default();
                match Enrollment::start(&mut *self.backend, &device) {
                    Ok(enrollment) => self.mic.enrollment = Some(enrollment),
                    Err(e) => self.mic.enroll_error = Some(e),
                }
            }
            Outcome::SetOwnSound(on) => self.set_own_sound(ctx, on),
            Outcome::Hide => self.hide(),
            Outcome::SaveAs(new) => self.save_new(ctx, new),
            Outcome::Rename { id, name } => {
                let result = self.model.rename_preset(&id, &name);
                self.report(
                    ctx,
                    tr("이름을 바꾸지 못했습니다", "Couldn't rename"),
                    result,
                );
            }
            Outcome::Quit => self.quit(ctx),
            Outcome::OpenDeviceSelector => {
                let result = self.backend.open_apo_device_selector();
                self.report(
                    ctx,
                    tr(
                        "장치 선택 도구를 열지 못했습니다",
                        "Couldn't open the device selector",
                    ),
                    result,
                );
            }
            Outcome::OpenApoWebsite => {
                let result = self.backend.open_apo_website();
                self.report(
                    ctx,
                    tr("브라우저를 열지 못했습니다", "Couldn't open the browser"),
                    result,
                );
            }
            Outcome::OpenSoundSettings => self.open_sound_settings(ctx),
        }
    }
}
