//! Games: switching to their presets, their page and measuring one.

use super::toast::ToastUndo;
use super::*;
use crate::games::{FOOTSTEPS, Game};
use crate::model::GameSwitch;
use crate::ui::games;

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
            let text = tr!(
                "이미 목록에 있습니다: {}",
                "Already in the list: {}",
                game.title()
            );
            self.notify(ctx, text, None);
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

    /// Makes a measured profile the preset of its game.
    fn use_suggestion(&mut self, ctx: &Context, profile: Profile) {
        let Some(program) = self.measuring.take().map(|m| m.program) else {
            return;
        };
        let games = &self.model.session.games;
        let Some(index) = games.list.iter().position(|g| g.program == program) else {
            return;
        };
        let (name, enabled) = (games.list[index].title().to_string(), games.enabled);
        let (id, result) =
            self.model
                .store_preset(&tr!("{name} 측정", "{name} measured"), profile, false);
        let preset = self.model.library().get(&id).map(|p| p.name.clone());
        let preset = preset.unwrap_or_default();
        self.model.session.games.list[index].preset = id;
        let failed = tr(
            "프리셋을 추가했지만 아직 파일에 저장하지 못했습니다. 다시 시도합니다",
            "The preset was added but isn't on disk yet. Trying again",
        );
        if self.report(ctx, failed, result) {
            let text = if enabled {
                tr!(
                    "'{preset}' 프리셋을 저장했습니다. 이 게임을 켜면 자동으로 적용합니다.",
                    "Saved '{preset}'. It will be used whenever this game runs."
                )
            } else {
                tr!(
                    "'{preset}' 프리셋을 저장했습니다. 소리 화면에서 고를 수 있습니다.",
                    "Saved '{preset}'. You can pick it on the Sound page."
                )
            };
            self.notify(ctx, text, None);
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
            self.notify(
                ctx,
                tr("게임 소리 측정이 끝났습니다", "Finished measuring the game"),
                None,
            );
        }
    }
}
