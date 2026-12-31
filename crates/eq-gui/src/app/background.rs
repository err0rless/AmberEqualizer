//! What the app does without its window: closing it, quitting and games.

use super::*;

impl App {
    pub(super) fn handle_close(&mut self, ctx: &Context) {
        if self.closing {
            return;
        }
        if !ctx.input(|i| i.viewport().close_requested()) {
            // Does the same as the button of the window.
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::W)) {
                if self.model.session.close_to_tray {
                    self.hide();
                } else {
                    self.ask_to_quit(ctx);
                }
            }
            return;
        }
        if self.model.session.close_to_tray {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide();
        } else if self.is_needed() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.ask_to_quit(ctx);
        }
    }

    /// Closing a running relay silences the listening device, and others would
    /// suddenly hear the unfiltered microphone.
    pub(super) fn is_needed(&self) -> bool {
        self.status.state == State::Relaying || self.mic.status.streams > 0
    }

    pub(super) fn ask_to_quit(&mut self, ctx: &Context) {
        if !self.is_needed() {
            return self.quit(ctx);
        }
        // Nobody would see the question otherwise.
        self.backend.reveal();
        self.open(Dialog::ConfirmClose {
            relaying: self.status.state == State::Relaying,
            microphone: self.mic.status.streams > 0,
        });
    }

    /// Leaves only the icon in the notification area.
    pub(super) fn hide(&mut self) {
        self.mic.enrollment = None;
        self.mic.test.stop();
        self.dialog
            .take_if(|d| matches!(d, Dialog::ConfirmClose { .. }));
        self.backend.hide();
        if !std::mem::replace(&mut self.model.session.tray_explained, true) {
            self.backend.explain_tray();
        }
    }
}
