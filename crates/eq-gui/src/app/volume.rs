//! Volumes of Windows and of single programs.

use std::collections::{BTreeMap, BTreeSet};

use eq_audio::{Channel, Level, MixerStatus, Pace};
use eq_core::tr;

use super::*;
use crate::games::Game;
use crate::mixer::{Volumes, is_caller, is_calling};
use crate::ui::volume::{self, Devices, Row};

/// How a program looks like.
struct Face {
    name: String,
    icon: Option<TextureHandle>,
}

#[derive(Default)]
pub(super) struct Mixing {
    pub(super) status: MixerStatus,
    /// Volumes that were set, by the id of the channel.
    applied: Volumes,
    /// Channels of the last look.
    known: BTreeSet<String>,
    /// Moved by the user, but Windows has not confirmed it yet.
    moved: Volumes,
    moved_master: Option<Level>,
    faces: BTreeMap<String, Face>,
    /// Peaks that fall slowly, for the display.
    peaks: BTreeMap<String, f32>,
}

impl Mixing {
    pub(super) fn is_silent(&self) -> bool {
        self.peaks.values().all(|peak| *peak < 1e-3)
    }

    fn is_calling(&self) -> bool {
        is_calling(&self.status.recording)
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
        mixing.peaks.values_mut().for_each(|peak| *peak *= rest);
        for channel in &mixing.status.channels {
            let shown = mixing.peaks.entry(channel.program.clone()).or_default();
            *shown = channel.peak.max(*shown);
        }
        let channels = &mixing.status.channels;
        mixing
            .peaks
            .retain(|program, _| channels.iter().any(|c| c.program == *program));
        mixing.moved.clear();
        mixing.moved_master = None;
        // A program that starts again gets its volume again.
        mixing
            .applied
            .retain(|id, _| channels.iter().any(|c| c.id == *id));
        let ids: BTreeSet<String> = channels.iter().map(|c| c.id.clone()).collect();
        if !ids.is_subset(&mixing.known) {
            // It may be a game. Its volume would jump if that was noticed later.
            self.games_at = 0.0;
            self.follow_games(ctx);
        }
        self.mixing.known = ids;

        let held = self.model.session.mixer.held();
        let status = &self.mixing.status;
        let session = &mut self.model.session;
        let changes = session.mixer.follow(
            session.games.active().map(|g| &g.volumes),
            self.mixing.is_calling(),
            &status.channels,
            &mut self.mixing.applied,
        );
        self.set_volumes(changes, held);
    }

    /// `held` is the number of volumes that had to be restored before.
    fn set_volumes(&mut self, changes: Vec<(String, Level)>, held: usize) {
        if self.model.session.mixer.held() > held {
            // After a crash nobody would know the usual volumes any more. If it
            // fails, the regular attempts will tell.
            let _ = self.model.save_session();
        }
        for (channel, level) in changes {
            self.backend.set_volume(&channel, level);
        }
    }

    fn choose_volume(&mut self, program: &str, level: Level) {
        let session = &mut self.model.session;
        let held = session.mixer.held();
        let calling = self.mixing.is_calling();
        let mut changes = Vec::new();
        let channels = self.mixing.status.channels.iter();
        for channel in channels.filter(|c| c.program == program) {
            let volumes = session.games.active_mut().map(|g| &mut g.volumes);
            let applied = &mut self.mixing.applied;
            let level = session
                .mixer
                .choose(volumes, calling, channel, level, applied);
            changes.push((channel.id.clone(), level));
        }
        self.mixing.moved.insert(program.into(), level);
        self.set_volumes(changes, held);
    }

    /// Without this app nobody would change them back.
    pub(super) fn restore_volumes(&mut self) {
        let mixer = &mut self.model.session.mixer;
        let channels = &self.mixing.status.channels;
        for (channel, level) in mixer.follow(None, false, channels, &mut Volumes::new()) {
            self.backend.set_volume(&channel, level);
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

    fn describe_volumes(&self) -> volume::View<'_> {
        let session = &self.model.session;
        let status = &self.mixing.status;
        let active = session.games.active();
        let volumes = self.game_volumes();
        let calling = self.mixing.is_calling();
        let name_of = |program: &str| {
            let game = session.games.find(program).map(|g| g.title().to_string());
            let face = self.mixing.faces.get(program).map(|f| f.name.clone());
            game.or(face).unwrap_or_else(|| volume::plain_name(program))
        };
        // A program may have channels on several devices. The one that plays counts.
        let mut channels: Vec<&Channel> = Vec::new();
        for channel in &status.channels {
            match channels.iter_mut().find(|c| c.program == channel.program) {
                Some(known) if channel.is_active && !known.is_active => *known = channel,
                Some(_) => {}
                None => channels.push(channel),
            }
        }
        let mut rows: Vec<Row> = channels
            .into_iter()
            .map(|channel| {
                let program = &*channel.program;
                let moved = self.mixing.moved.get(program).copied();
                let is_lowered = session.mixer.is_lowered(program, calling);
                let calls = is_caller(program) && status.recording.iter().any(|p| p == program);
                Row {
                    program,
                    name: name_of(program),
                    icon: self.mixing.faces.get(program).and_then(|f| f.icon.as_ref()),
                    level: moved.unwrap_or_else(|| {
                        session.mixer.chosen(calling, channel, &self.mixing.applied)
                    }),
                    peak: self.mixing.peaks.get(program).copied().unwrap_or(0.0),
                    is_active: channel.is_active,
                    in_call: is_lowered || calls,
                    state: if is_lowered {
                        tr("통화 중이라 줄였습니다", "Lowered during the call")
                    } else if calls {
                        tr("통화 중", "In a call")
                    } else if volumes.is_some_and(|v| v.contains_key(program)) {
                        tr("이 게임에만 적용", "This game only")
                    } else if channel.is_active {
                        tr("재생 중", "Playing")
                    } else {
                        tr("쉬는 중", "Silent")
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
        let mut master = status.master.clone();
        if let (Some(master), Some(level)) = (&mut master, self.mixing.moved_master) {
            master.level = level;
        }
        // The relay plays on another one than Windows does.
        let outputs = match session.method {
            OutputMethod::Apo => &*self.devices,
            OutputMethod::Relay => &[],
        };
        volume::View {
            master,
            outputs: Devices::new(outputs, self.chosen_output.as_ref()),
            inputs: Devices::new(&self.mic.devices, self.chosen_input.as_ref()),
            rows,
            quiet,
            game: active.map(Game::title),
            has_own: volumes.is_some_and(|v| !v.is_empty()),
            follows_games: session.games.enabled,
        }
    }

    pub(super) fn volume_view(&mut self, ui: &mut Ui) {
        self.look_at_programs(ui.ctx());
        match volume::show(ui, &self.describe_volumes()) {
            None => {}
            // Windows remembers it for each device, so games have no part in it.
            Some(volume::Action::Master(level)) => {
                self.mixing.moved_master = Some(level);
                self.backend.set_master(level);
            }
            Some(volume::Action::Output(id)) => self.choose_output(ui.ctx(), id),
            Some(volume::Action::Input(id)) => self.choose_input(ui.ctx(), id),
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
