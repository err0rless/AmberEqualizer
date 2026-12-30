//! What the app does without its window: the icon in the notification area and
//! games.

use eq_core::{Preset, tr};

use super::*;
use crate::backend::{TrayCommand, TrayMenu};
use crate::games::Game;
use crate::model::GameSwitch;

/// Time between two looks at the running programs.
const GAMES_INTERVAL: f64 = 2.0;

impl App {
    pub(super) fn poll_tray(&mut self, ctx: &Context) {
        while let Some(command) = self.backend.tray_command() {
            match command {
                TrayCommand::Equalizer => self.model.session.enabled ^= true,
                TrayCommand::Microphone => self.model.session.microphone.enabled ^= true,
                TrayCommand::Preset(id) => self.preset_action(ctx, Action::Select(id)),
                TrayCommand::Quit => self.ask_to_quit(ctx),
                TrayCommand::EndNow => self.quit(ctx),
            }
        }
    }

    pub(super) fn update_tray(&mut self) {
        let session = &self.model.session;
        self.backend.set_logo(session.logo);
        let name = self
            .model
            .preset()
            .map_or(tr("저장하지 않은 설정", "Unsaved settings"), |p| {
                &p.name
            });
        let state = if session.enabled {
            name
        } else {
            tr("이퀄라이저 꺼짐", "Equalizer off")
        };
        let entry = |p: &Preset| (p.id.clone(), p.name.clone());
        let groups = self.model.preset_groups().into_iter();
        let groups = groups.map(|(_, group)| group.into_iter().map(entry).collect());
        let presets = groups.filter(|group: &Vec<_>| !group.is_empty()).collect();
        self.backend.set_tray(TrayMenu {
            title: format!("{} · {state}", crate::logo::NAME),
            equalizer: session.enabled,
            microphone: session.microphone.enabled,
            preset: session.preset_id.clone(),
            presets,
        });
    }

    pub(super) fn handle_close(&mut self, ctx: &Context) {
        if self.closing || !ctx.input(|i| i.viewport().close_requested()) {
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
    fn is_needed(&self) -> bool {
        self.status.state == State::Relaying || self.mic.status.streams > 0
    }

    fn ask_to_quit(&mut self, ctx: &Context) {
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

    pub(super) fn follow_games(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        if now < self.games_at {
            return;
        }
        self.games_at = now + GAMES_INTERVAL;
        let games = &self.model.session.games;
        let running = if games.enabled && !games.list.is_empty() {
            self.backend.running_programs()
        } else {
            Vec::new()
        };
        if let Some(switch) = self.model.follow_games(&running, now) {
            let name = |name: Option<&str>| name.unwrap_or_default().to_string();
            let text = match switch {
                GameSwitch::Started => tr!(
                    "{}에 맞춰 '{}' 프리셋을 적용했습니다",
                    "{0} is running: switched to '{1}'",
                    name(self.model.session.games.active().map(Game::title)),
                    name(self.model.preset().map(|p| &*p.name)),
                ),
                GameSwitch::Ended { lost_edits: false } => tr(
                    "게임이 끝나 원래 소리로 돌아왔습니다",
                    "The game has ended. Your sound is back",
                )
                .into(),
                GameSwitch::Ended { lost_edits: true } => tr(
                    "게임이 끝나 원래 소리로 돌아왔습니다. 저장하지 않은 변경은 취소했습니다",
                    "The game has ended. Your sound is back, and unsaved changes were discarded",
                )
                .into(),
            };
            let undo = ToastUndo::Edit(self.model.revision());
            self.notify(ctx, text, Some(undo));
        }
    }
}
