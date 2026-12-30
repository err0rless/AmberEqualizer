//! Installs Equalizer APO, and notices when it has been installed.

use eq_audio::InstallStep;

use super::*;
use crate::backend::Installation;

/// Seconds between two looks for Equalizer APO while it is missing.
const LOOK_INTERVAL: f64 = 2.0;

#[derive(Default)]
pub(super) struct Installing {
    pub(super) running: Option<Box<dyn Installation>>,
    /// Why the last one has failed.
    pub(super) error: Option<String>,
    look_at: f64,
}

impl App {
    pub(super) fn start_installation(&mut self) {
        self.installing.error = None;
        match self.backend.install_apo() {
            Ok(running) => self.installing.running = Some(running),
            Err(e) => self.installing.error = Some(e.to_string()),
        }
    }

    /// Nobody should be asked for administrator rights after closing the dialog. An
    /// installer that already runs goes on.
    pub(super) fn cancel_download(&mut self) {
        let is_download = |i: &mut Box<dyn Installation>| i.step() != InstallStep::ChoosingDevices;
        self.installing.running.take_if(is_download);
        self.installing.error = None;
    }

    pub(super) fn update_installation(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        let mut is_done = false;
        if let Some(running) = &self.installing.running {
            // The installer is not done when its first traces appear.
            if !running.is_finished() {
                return;
            }
            let ended = self.installing.running.take().map(|r| r.finish());
            self.installing.error = ended.and_then(Result::err);
            is_done = self.installing.error.is_none();
            self.installing.look_at = now;
        }
        if self.backend.apo_installed() || now < self.installing.look_at {
            return;
        }
        self.installing.look_at = now + LOOK_INTERVAL;
        if self.backend.look_for_apo() {
            self.installing.error = None;
            // It does not know the settings yet.
            self.applied = None;
        } else if is_done {
            let text = tr(
                "설치가 끝나지 않았습니다. 다시 시도하세요.",
                "The installation didn't finish. Try again.",
            );
            self.installing.error = Some(text.into());
        }
    }
}
