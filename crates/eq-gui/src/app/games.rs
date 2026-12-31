//! Games: switching to their presets, their page and measuring one.

use super::toast::{Toast, ToastUndo};
use super::*;
use crate::games::{FOOTSTEPS, Game};
use crate::model::GameSwitch;
use crate::ui::games;
use crate::ui::widgets::Icon;

/// Time between two looks at the running programs.
const GAMES_INTERVAL: f64 = 2.0;

impl App {
    pub(super) fn games_view(&mut self, ui: &mut Ui) {
        let presets = self.model.library().iter();
        let presets: Vec<_> = presets.map(|p| (p.id.clone(), p.name.clone())).collect();
        let view = games::View {
            presets: presets.iter().map(|(i, n)| (&**i, &**n)).collect(),
            programs: &self.programs,
            is_bypassed: !self.model.session.enabled,
            measuring: self.measuring.as_ref().map(|m| (&*m.program, m.view())),
            profile: &|id| self.model.library().get(id).map(|p| p.profile.clone()),
        };
        let mut games = self.model.session.games.clone();
        let action = games::show(ui, &mut games, &view);
        self.model.session.games = games;
        match action {
            None => {}
            Some(games::Action::ListPrograms) => self.programs = self.backend.open_programs(),
            Some(games::Action::Add(program)) => {
                self.add_game(ui.ctx(), program.title, program.name);
            }
            Some(games::Action::OpenMeasuring(program)) => {
                self.measuring = Some(Measuring::new(program));
            }
            Some(games::Action::CloseMeasuring) => self.measuring = None,
            Some(games::Action::Measure) => {
                if let Some(measuring) = &mut self.measuring {
                    let result = measuring.start(&mut *self.backend);
                    self.report(
                        ui.ctx(),
                        tr("측정을 시작하지 못했습니다", "Couldn't start measuring"),
                        result,
                    );
                }
            }
            Some(games::Action::ChangeStrength(strength)) => {
                if let Some(measuring) = &mut self.measuring {
                    measuring.strength = strength;
                }
            }
            Some(games::Action::UseSuggestion(profile)) => self.use_suggestion(ui.ctx(), profile),
            Some(games::Action::Browse) => {
                if let Some(path) = self.backend.pick_program() {
                    let part = |part: Option<&std::ffi::OsStr>| {
                        part.unwrap_or_default().to_string_lossy().into_owned()
                    };
                    self.add_game(ui.ctx(), part(path.file_stem()), part(path.file_name()));
                }
            }
        }
    }

    fn add_game(&mut self, ctx: &Context, name: String, program: String) {
        let games = &mut self.model.session.games;
        if let Some(game) = games.find(&program) {
            let toast = Toast::new(Icon::Game, game.title())
                .detail(tr("이미 목록에 있습니다", "Already in the list"));
            self.notify(ctx, toast);
        } else {
            let game = Game::new(name, program, FOOTSTEPS.into());
            games.list.insert(0, game);
        }
    }

    pub(super) fn follow_games(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        if now < self.games_at {
            return;
        }
        self.games_at = now + GAMES_INTERVAL;
        let games = &self.model.session.games;
        // An update has to wait for a game, even if the sound does not follow it.
        let is_needed = games.enabled || self.update().is_some();
        let running = if is_needed && !games.list.is_empty() {
            self.backend.running_programs()
        } else {
            Vec::new()
        };
        self.is_game_open = games.is_any_running(&running);
        let is_left_out = games.active().is_some_and(|g| !games.follows(g));
        if let Some(switch) = self.model.follow_games(&running, now) {
            let undo = ToastUndo::Edit(self.model.revision());
            let toast = self.describe_switch(&switch, is_left_out);
            self.notify(ctx, toast.undo(undo));
        }
    }

    /// `is_left_out` says that the user turned it off while the game goes on.
    fn describe_switch(&self, switch: &GameSwitch, is_left_out: bool) -> Toast {
        match switch {
            GameSwitch::Started => {
                let game = self.model.session.games.active();
                let game = game.map(Game::title).unwrap_or_default();
                let preset = self.model.preset().map(|p| &*p.name).unwrap_or_default();
                Toast::new(Icon::Game, tr!("{game} 실행 중", "{game} is running"))
                    .lit()
                    .detail(tr!("'{preset}' 프리셋 적용", "Switched to '{preset}'"))
            }
            GameSwitch::Ended { lost_edits } => {
                let title = if is_left_out {
                    tr("자동 전환을 껐습니다", "Automatic switching is off")
                } else {
                    tr("게임 종료", "The game has ended")
                };
                let detail = if *lost_edits {
                    tr(
                        "게임 전 소리로 돌아왔고, 저장하지 않은 변경은 취소했습니다",
                        "Your sound is back, and unsaved changes were discarded",
                    )
                } else {
                    tr("게임 전 소리로 돌아왔습니다", "Your sound is back")
                };
                Toast::new(Icon::Game, title).detail(detail)
            }
        }
    }

    /// Whether a restart would interrupt a game. One that is gone for a moment counts too.
    pub(super) fn is_playing(&self) -> bool {
        self.is_game_open || self.model.session.games.active().is_some()
    }

    /// Makes a measured profile the preset of its game.
    fn use_suggestion(&mut self, ctx: &Context, profile: Profile) {
        let Some(program) = self.measuring.take().map(|m| m.program) else {
            return;
        };
        let games = &self.model.session.games;
        let Some(index) = games.list.iter().position(|g| g.program == program) else {
            return;
        };
        let game = &games.list[index];
        let (name, enabled) = (game.title().to_string(), games.follows(game));
        let (id, result) =
            self.model
                .store_preset(&tr!("{name} 측정", "{name} measured"), profile, false);
        let preset = self.model.library().get(&id).map(|p| p.name.clone());
        let preset = preset.unwrap_or_default();
        self.model.session.games.list[index].preset = id;
        let failed = tr(
            "추가한 프리셋을 아직 파일에 저장하지 못했습니다",
            "The new preset isn't on disk yet",
        );
        if self.report(ctx, failed, result) {
            let detail = if enabled {
                tr(
                    "이 게임을 켜면 자동으로 적용합니다",
                    "Used whenever this game runs",
                )
            } else {
                tr(
                    "소리 화면에서 고를 수 있습니다",
                    "You can pick it on the Sound page",
                )
            };
            let title = tr!("'{preset}' 저장됨", "Saved '{preset}'");
            self.notify(ctx, Toast::done(title).detail(detail));
        }
    }

    pub(super) fn is_measuring(&self) -> bool {
        self.measuring.as_ref().is_some_and(Measuring::is_running)
    }

    pub(super) fn update_measuring(&mut self, ctx: &Context) {
        let games = &self.model.session.games;
        self.measuring.take_if(|m| !games.has(&m.program));
        if self.measuring.as_mut().is_some_and(Measuring::update) {
            // The player comes back later, so a message would be gone.
            self.page = Page::Games;
            let title = tr("게임 소리 측정 완료", "Finished measuring the game");
            self.notify(ctx, Toast::done(title));
        }
    }
}
