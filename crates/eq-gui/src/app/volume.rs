//! Volumes of single programs.

use std::collections::BTreeMap;

use eframe::egui::{TextureHandle, TextureOptions};
use eq_audio::{Level, MixerStatus, Pace};

use super::*;
use crate::mixer::{Volumes, is_caller, is_calling};
use crate::ui::volume::{self, Row};

/// How a program looks like.
struct Face {
    name: String,
    icon: Option<TextureHandle>,
}

#[derive(Default)]
pub(super) struct Mixing {
    pub(super) status: MixerStatus,
    applied: Volumes,
    /// Moved by the user, but Windows has not confirmed it yet.
    moved: Volumes,
    faces: BTreeMap<String, Face>,
    /// Peaks that fall slowly, for the display.
    peaks: BTreeMap<String, f32>,
}

impl Mixing {
    pub(super) fn is_silent(&self) -> bool {
        self.peaks.values().all(|peak| *peak < 1e-3)
    }
}

impl App {
    fn game_volumes(&self) -> Option<&Volumes> {
        self.model.session.games.active().map(|g| &g.volumes)
    }

    pub(super) fn update_mixer(&mut self, ctx: &Context) {
        let is_shown = self.visible && self.page == Page::Volume;
        let pace = if is_shown {
            Pace::Fast
        } else if self.model.session.mixer.is_needed(self.game_volumes()) {
            Pace::Slow
        } else {
            Pace::Off
        };
        self.backend.set_mixer_pace(pace);
        if pace == Pace::Off {
            return;
        }
        let status = self.backend.mixer();
        if !status.is_settled {
            return;
        }
        let mixing = &mut self.mixing;
        mixing.status = status;
        let rest = 0.05f32.powf(ctx.input(|i| i.stable_dt).min(0.25));
        for channel in &mixing.status.channels {
            let shown = mixing.peaks.entry(channel.program.clone()).or_default();
            *shown = channel.peak.max(*shown * rest);
        }
        mixing.moved.clear();
        let channels = &mixing.status.channels;
        // A program that starts again gets its volume again.
        mixing
            .applied
            .retain(|program, _| channels.iter().any(|c| c.program == *program));
        self.apply_volumes(None);
    }

    /// Sets what has to change, for all programs or one.
    fn apply_volumes(&mut self, only: Option<&str>) {
        let status = &self.mixing.status;
        let mut channels = status.channels.clone();
        channels.retain(|c| only.is_none_or(|program| c.program == program));
        let session = &mut self.model.session;
        let changes = session.mixer.follow(
            session.games.active().map(|g| &g.volumes),
            is_calling(&status.recording),
            &channels,
            &mut self.mixing.applied,
        );
        for (program, level) in changes {
            self.backend.set_volume(&program, level);
        }
    }

    fn choose_volume(&mut self, program: &str, level: Level) {
        let channels = &self.mixing.status.channels;
        let Some(channel) = channels.iter().find(|c| c.program == program) else {
            return;
        };
        let session = &mut self.model.session;
        let volumes = session.games.active_mut().map(|g| &mut g.volumes);
        if session.mixer.choose(volumes, channel, level) {
            self.backend.set_volume(program, level);
        }
        self.mixing.moved.insert(program.into(), level);
        self.apply_volumes(Some(program));
    }

    /// Without this app nobody would change them back.
    pub(super) fn restore_volumes(&mut self) {
        let mixer = &mut self.model.session.mixer;
        let channels = &self.mixing.status.channels;
        for (program, level) in mixer.follow(None, false, channels, &mut Volumes::new()) {
            self.backend.set_volume(&program, level);
        }
    }

    /// Reads names and pictures of programs, one in each frame.
    fn look_at_programs(&mut self, ctx: &Context) {
        let mixing = &mut self.mixing;
        let mut channels = mixing.status.channels.iter();
        let Some(channel) = channels.find(|c| !mixing.faces.contains_key(&c.program)) else {
            return;
        };
        let look = channel.path.as_ref().map(|path| self.backend.look_at(path));
        let look = look.unwrap_or_default();
        let load = |image| ctx.load_texture(&channel.program, image, TextureOptions::LINEAR);
        let face = Face {
            name: look
                .name
                .unwrap_or_else(|| volume::plain_name(&channel.program)),
            icon: look.icon.map(load),
        };
        mixing.faces.insert(channel.program.clone(), face);
    }

    pub(super) fn volume_view(&mut self, ui: &mut Ui) {
        self.look_at_programs(ui.ctx());
        let session = &self.model.session;
        let status = &self.mixing.status;
        let active = session.games.active();
        let volumes = self.game_volumes();
        let calling = is_calling(&status.recording);
        let name_of = |program: &str| {
            let game = session.games.find(program).map(|g| g.name.clone());
            let face = self.mixing.faces.get(program).map(|f| f.name.clone());
            game.or(face).unwrap_or_else(|| volume::plain_name(program))
        };
        let mut rows: Vec<Row> = status
            .channels
            .iter()
            .map(|channel| {
                let program = &*channel.program;
                let moved = self.mixing.moved.get(program).copied();
                Row {
                    program,
                    name: name_of(program),
                    icon: self.mixing.faces.get(program).and_then(|f| f.icon.as_ref()),
                    level: moved.unwrap_or_else(|| session.mixer.chosen(volumes, channel)),
                    peak: self.mixing.peaks.get(program).copied().unwrap_or(0.0),
                    is_active: channel.is_active,
                    state: if session.mixer.is_lowered(program, calling) {
                        "통화 중이라 줄였습니다"
                    } else if is_caller(program) && status.recording.iter().any(|p| p == program) {
                        "통화 중"
                    } else if volumes.is_some_and(|v| v.contains_key(program)) {
                        "이 게임에만 적용"
                    } else if channel.is_active {
                        "재생 중"
                    } else {
                        "쉬는 중"
                    },
                    is_game: session.games.has(program),
                    is_caller: is_caller(program),
                }
            })
            .collect();
        // Nothing here depends on what plays, so the rows stay where they are.
        rows.sort_by_key(|r| {
            let is_system = r.program == eq_audio::SYSTEM_SOUNDS;
            (is_system, !r.is_game, !r.is_caller, r.name.to_lowercase())
        });
        let mut quiet: Vec<(String, String, bool)> = rows
            .iter()
            .filter(|r| !r.is_caller && r.program != eq_audio::SYSTEM_SOUNDS)
            .map(|r| {
                (
                    r.program.to_string(),
                    r.name.clone(),
                    session.mixer.quiet.contains(r.program),
                )
            })
            .collect();
        for program in &session.mixer.quiet {
            if quiet.iter().all(|(p, ..)| p != program) {
                quiet.push((program.clone(), name_of(program), true));
            }
        }
        let view = volume::View {
            rows,
            quiet,
            game: active.map(|g| &*g.name),
            has_own: volumes.is_some_and(|v| !v.is_empty()),
            follows_games: session.games.enabled,
        };
        match volume::show(ui, &view) {
            None => {}
            Some(volume::Action::Set(program, level)) => self.choose_volume(&program, level),
            Some(volume::Action::Quiet(program, on)) => {
                let quiet = &mut self.model.session.mixer.quiet;
                if on {
                    quiet.insert(program);
                } else {
                    quiet.remove(&program);
                }
            }
            Some(volume::Action::Forget) => {
                if let Some(game) = self.model.session.games.active_mut() {
                    game.volumes.clear();
                }
            }
        }
    }
}
