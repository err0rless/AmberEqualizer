//! What the app does without its window: the icon in the notification area, games
//! and sounds that confirm a change.

use eq_core::Preset;

use super::*;
use crate::backend::{TrayCommand, TrayMenu};
use crate::cue::{Cue, CueMode};
use crate::model::{GameSwitch, Session};

/// Time between two looks at the running programs.
const GAMES_INTERVAL: f64 = 2.0;

/// The settings that are confirmed with a sound.
pub(super) struct Audible {
    equalizer: bool,
    microphone: bool,
    preset: Option<String>,
    profile: Profile,
}

impl Audible {
    pub(super) fn of(model: &Model) -> Self {
        let session = &model.session;
        Self {
            equalizer: session.enabled,
            microphone: session.microphone.enabled,
            preset: session.preset_id.clone(),
            profile: session.profile.clone(),
        }
    }

    /// The same as with `of`, without a copy.
    fn is_of(&self, session: &Session) -> bool {
        self.equalizer == session.enabled
            && self.microphone == session.microphone.enabled
            && self.preset == session.preset_id
            && self.profile == session.profile
    }

    /// The most important difference to an earlier state.
    fn cue_after(&self, before: &Self) -> Option<Cue> {
        if self.equalizer != before.equalizer {
            Some(Cue::Equalizer(self.equalizer))
        } else if self.microphone != before.microphone {
            Some(Cue::Microphone(self.microphone))
        } else if self.preset != before.preset && self.profile != before.profile {
            Some(Cue::Preset)
        } else {
            None
        }
    }
}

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
        let name = self
            .model
            .preset()
            .map_or("저장하지 않은 설정", |p| &p.name);
        let state = if session.enabled {
            name
        } else {
            "이퀄라이저 꺼짐"
        };
        let entry = |p: &Preset| (p.id.clone(), p.name.clone());
        let groups = self.model.preset_groups().into_iter();
        let groups = groups.map(|(_, group)| group.into_iter().map(entry).collect());
        let presets = groups.filter(|group: &Vec<_>| !group.is_empty()).collect();
        self.backend.set_tray(TrayMenu {
            title: format!("{} · {state}", crate::TITLE),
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
            let name = |name: Option<&String>| name.cloned().unwrap_or_default();
            let text = match switch {
                GameSwitch::Started => format!(
                    "{}에 맞춰 '{}' 프리셋으로 바꿨습니다",
                    name(self.model.session.games.active().map(|g| &g.name)),
                    name(self.model.preset().map(|p| &p.name)),
                ),
                GameSwitch::Ended { lost_edits: false } => {
                    "게임이 끝나 원래 소리로 돌아왔습니다".into()
                }
                GameSwitch::Ended { lost_edits: true } => {
                    "게임이 끝나 저장하지 않은 변경을 닫고 원래 소리로 돌아왔습니다".into()
                }
            };
            let undo = ToastUndo::Edit(self.model.revision());
            self.notify(ctx, text, Some(undo));
        }
    }

    /// Plays a sound when a setting has changed.
    pub(super) fn confirm_changes(&mut self, ctx: &Context, hidden: bool) {
        self.cue.take_if(|job| job.is_finished());
        let session = &self.model.session;
        if self.audible.is_of(session) {
            return;
        }
        let before = std::mem::replace(&mut self.audible, Audible::of(&self.model));
        let wanted = match session.cue {
            CueMode::Off => false,
            CueMode::Background => hidden || !ctx.input(|i| i.focused),
            CueMode::Always => true,
        };
        if wanted
            && let Some(cue) = self.audible.cue_after(&before)
            // Without a device there is nothing to hear anyway.
            && let Ok(job) = self.backend.play(cue.sound().into())
        {
            self.cue = Some(job);
        }
    }
}
