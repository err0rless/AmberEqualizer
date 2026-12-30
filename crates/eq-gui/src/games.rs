//! Presets that belong to games.

use serde::{Deserialize, Serialize};

use crate::mixer::Volumes;
use crate::model::Snapshot;

/// Presets for the two games that are listed from the start.
const OVERWATCH: &str = "factory.overwatch";
const BATTLEGROUNDS: &str = "factory.battlegrounds";
/// A game may be gone for a moment while it restarts itself.
const GONE_AFTER: f64 = 5.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Game {
    pub name: String,
    /// Name of its file, like `game.exe`.
    pub program: String,
    /// Id of the preset.
    pub preset: String,
    /// Volumes of programs while it runs.
    #[serde(default, skip_serializing_if = "Volumes::is_empty")]
    pub volumes: Volumes,
}

impl Game {
    fn is(&self, program: &str) -> bool {
        self.program.to_lowercase() == program.to_lowercase()
    }

    /// Settings inside the game that go with the preset.
    pub fn advice(&self) -> Option<&'static str> {
        if self.is("Overwatch.exe") {
            Some(
                "게임의 사운드 설정에서 오디오 믹스는 '스튜디오 레퍼런스'를 권합니다. 야간 모드를 쓴다면 이 프리셋의 '작은 소리 키우기'를 끄세요. 둘 다 켜면 소리가 두 번 눌립니다.",
            )
        } else if self.is("TslGame.exe") {
            Some(
                "게임의 사운드 설정에서 HRTF를 켜고, Windows의 공간 음향은 끄세요. 둘 다 켜면 방향이 흐려집니다. 훈련장에서 총성으로 비교해 보세요.",
            )
        } else {
            None
        }
    }
}

/// The game that has changed the sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Active {
    program: String,
    preset: String,
    /// What to return to.
    before: Snapshot,
    /// It was a preset without changes, which may have been saved anew since.
    #[serde(default)]
    was_preset: bool,
    /// The user had chosen something else when the output changed. The sound of the
    /// new one is not from the game, even if it has the same preset.
    #[serde(default)]
    is_over: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Games {
    pub enabled: bool,
    pub list: Vec<Game>,
    active: Option<Active>,
}

impl Default for Games {
    fn default() -> Self {
        let game = |name: &str, program: &str, preset: &str| Game {
            name: name.into(),
            program: program.into(),
            preset: preset.into(),
            volumes: Volumes::new(),
        };
        Self {
            enabled: true,
            list: vec![
                game("오버워치", "Overwatch.exe", OVERWATCH),
                game("배틀그라운드", "TslGame.exe", BATTLEGROUNDS),
            ],
            active: None,
        }
    }
}

/// What the sound has to change to.
#[derive(Clone, Debug, PartialEq)]
pub enum Switch {
    Preset(String),
    Back { to: Snapshot, was_preset: bool },
}

impl Games {
    /// The game that is running.
    pub fn active(&self) -> Option<&Game> {
        let program = &self.active.as_ref()?.program;
        self.list.iter().find(|g| g.program == *program)
    }

    pub fn active_mut(&mut self) -> Option<&mut Game> {
        let program = &self.active.as_ref()?.program;
        self.list.iter_mut().find(|g| g.program == *program)
    }

    /// Gives the running game the preset that is already in use.
    pub fn set_active_preset(&mut self, id: &str) {
        if let Some(game) = self.active_mut() {
            game.preset = id.into();
        }
        if let Some(active) = &mut self.active {
            active.preset = id.into();
        }
    }

    /// What the sound returns to after the game and whether it was a preset without
    /// changes. Nothing if the user has chosen something else since.
    pub fn before(&self, current: Option<&String>) -> Option<(&Snapshot, bool)> {
        let active = self.active.as_ref();
        let active = active.filter(|a| !a.is_over && current == Some(&a.preset));
        active.map(|a| (&a.before, a.was_preset))
    }

    /// Replaces that, because the user listens to another output now.
    pub fn set_before(&mut self, before: &Snapshot, was_preset: bool) {
        if let Some(active) = &mut self.active {
            active.before.clone_from(before);
            active.was_preset = was_preset;
        }
    }

    /// The sound is not that of the game any more.
    pub fn leave_sound(&mut self) {
        if let Some(active) = &mut self.active {
            active.is_over = true;
        }
    }

    pub fn find(&self, program: &str) -> Option<&Game> {
        self.list.iter().find(|g| g.is(program))
    }

    pub fn has(&self, program: &str) -> bool {
        self.find(program).is_some()
    }

    /// Reacts to the programs that are running now. `seen` remembers when the
    /// active game last was among them. After the game the sound only goes back if
    /// the user has not chosen something else meanwhile.
    pub fn follow(
        &mut self,
        running: &[String],
        (current, is_modified): (&Snapshot, bool),
        exists: impl Fn(&str) -> bool,
        seen: &mut f64,
        now: f64,
    ) -> Option<Switch> {
        let is_running = |game: &&Game| running.iter().any(|program| game.is(program));
        if let Some(active) = &mut self.active {
            let game = self.list.iter().find(|g| g.program == active.program);
            let game = game.filter(|_| self.enabled);
            if let Some(game) = game {
                if game.preset != active.preset && exists(&game.preset) {
                    active.preset.clone_from(&game.preset);
                    if std::mem::take(&mut active.is_over) {
                        active.before.clone_from(current);
                        active.was_preset = !is_modified;
                    }
                    *seen = now;
                    return Some(Switch::Preset(game.preset.clone()));
                }
                if is_running(&game) {
                    *seen = now;
                }
                if now - *seen < GONE_AFTER {
                    return None;
                }
            }
            let ended = self.active.take()?;
            let is_kept = current.preset_id.as_ref() == Some(&ended.preset);
            let is_kept = is_kept && !ended.is_over;
            return is_kept.then_some(Switch::Back {
                to: ended.before,
                was_preset: ended.was_preset,
            });
        }
        if !self.enabled {
            return None;
        }
        // One that has lost its preset must not stand in the way of another.
        let mut games = self.list.iter().filter(is_running);
        let game = games.clone().find(|g| exists(&g.preset));
        let game = game.or_else(|| games.next())?;
        *seen = now;
        self.active = Some(Active {
            program: game.program.clone(),
            preset: game.preset.clone(),
            before: current.clone(),
            was_preset: !is_modified,
            is_over: false,
        });
        // The volumes of a game count even if its preset was deleted.
        exists(&game.preset).then(|| Switch::Preset(game.preset.clone()))
    }

    /// Ids of all presets that are mentioned here, whether they still exist or not.
    pub fn presets(&self) -> impl Iterator<Item = &str> {
        let before = self
            .active
            .iter()
            .filter_map(|a| a.before.preset_id.as_ref());
        let listed = self.list.iter().map(|g| &g.preset);
        listed.chain(before).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eq_core::Profile;

    fn running(programs: &[&str]) -> Vec<String> {
        programs.iter().map(|p| p.to_string()).collect()
    }

    #[test]
    fn a_game_brings_its_preset_and_takes_it_away() {
        let mut games = Games::default();
        let music = Snapshot {
            profile: Profile::flat(),
            preset_id: Some("factory.rock".into()),
        };
        let back = Some(Switch::Back {
            to: music.clone(),
            was_preset: true,
        });
        let mut current = music.clone();
        let mut seen = 0.0;
        let mut at = |games: &mut Games, programs: &[&str], now| {
            let programs = running(programs);
            let switch = games.follow(&programs, (&current, false), |_| true, &mut seen, now);
            match &switch {
                Some(Switch::Preset(id)) => current.preset_id = Some(id.clone()),
                Some(Switch::Back { to, .. }) => current = to.clone(),
                None => {}
            }
            switch
        };
        assert_eq!(at(&mut games, &["discord.exe"], 100.0), None);
        let started = at(&mut games, &["discord.exe", "tslgame.exe"], 102.0);
        assert_eq!(started, Some(Switch::Preset(BATTLEGROUNDS.into())));
        assert_eq!(games.active().unwrap().name, "배틀그라운드");
        // Another game next to it changes nothing.
        assert_eq!(
            at(&mut games, &["Overwatch.exe", "TslGame.exe"], 104.0),
            None
        );
        // It restarts itself.
        assert_eq!(at(&mut games, &[], 106.0), None);
        assert_eq!(at(&mut games, &["TslGame.exe"], 108.0), None);
        // A new choice for the running game counts at once.
        games.list[1].preset = "factory.fps".into();
        let changed = at(&mut games, &["TslGame.exe"], 110.0);
        assert_eq!(changed, Some(Switch::Preset("factory.fps".into())));

        assert_eq!(at(&mut games, &[], 112.0), None);
        assert_eq!(at(&mut games, &[], 116.0), back);
        assert_eq!(at(&mut games, &[], 118.0), None);

        // Switching the feature off counts like the end of the game.
        at(&mut games, &["Overwatch.exe"], 120.0).unwrap();
        games.enabled = false;
        assert_eq!(at(&mut games, &["Overwatch.exe"], 120.1), back);
        assert_eq!(at(&mut games, &["Overwatch.exe"], 122.0), None);
    }

    #[test]
    fn a_game_without_its_preset_still_counts() {
        let mut games = Games::default();
        let current = Snapshot {
            profile: Profile::flat(),
            preset_id: None,
        };
        let programs = running(&["Overwatch.exe"]);
        let switch = games.follow(&programs, (&current, false), |_| false, &mut 0.0, 1.0);
        assert_eq!(switch, None);
        assert_eq!(games.active().unwrap().program, "Overwatch.exe");

        // Another running game that has one goes first.
        let mut games = Games::default();
        let lost = games.find("Overwatch.exe").unwrap().preset.clone();
        let programs = running(&["Overwatch.exe", "TslGame.exe"]);
        let switch = games.follow(&programs, (&current, false), |p| p != lost, &mut 0.0, 1.0);
        assert!(matches!(switch, Some(Switch::Preset(_))), "{switch:?}");
        assert_eq!(games.active().unwrap().program, "TslGame.exe");
    }
}
