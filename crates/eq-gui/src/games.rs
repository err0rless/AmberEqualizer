//! Presets that belong to games.

use eq_core::tr;
use serde::{Deserialize, Serialize};

use crate::mixer::Volumes;
use crate::model::Snapshot;

/// The preset of a game that has been added.
pub const FOOTSTEPS: &str = "factory.fps";
const BATTLE_ROYALE: &str = "factory.battle_royale";
/// Presets that no longer come with the app, and what the games get instead.
const RETIRED: [[&str; 2]; 4] = [
    ["factory.overwatch", FOOTSTEPS],
    ["factory.battlegrounds", BATTLE_ROYALE],
    ["factory.night", "factory.explosions"],
    ["factory.vocal", "factory.voice_chat"],
];
/// A game may be gone for a moment while it restarts itself.
const GONE_AFTER: f64 = 5.0;

/// The games that have a name in each language: program, Korean, English.
const KNOWN: [[&str; 3]; 2] = [
    ["Overwatch.exe", "오버워치", "Overwatch"],
    ["TslGame.exe", "배틀그라운드", "PUBG"],
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Game {
    /// See [`title`](Self::title).
    name: String,
    /// Name of its file, like `game.exe`.
    pub program: String,
    /// Id of the preset.
    pub preset: String,
    /// The sound changes when it starts.
    #[serde(default = "yes")]
    pub automatic: bool,
    /// Volumes of programs while it runs.
    #[serde(default, skip_serializing_if = "Volumes::is_empty")]
    pub volumes: Volumes,
}

fn yes() -> bool {
    true
}

impl Game {
    pub fn new(name: String, program: String, preset: String) -> Self {
        Self {
            name,
            program,
            preset,
            automatic: true,
            volumes: Volumes::new(),
        }
    }

    /// Its name as shown.
    pub fn title(&self) -> &str {
        let known = KNOWN.iter().find(|[program, ..]| self.is(program));
        match known {
            Some([_, korean, english]) if [korean, english].contains(&&&*self.name) => {
                tr(korean, english)
            }
            _ => &self.name,
        }
    }

    fn is(&self, program: &str) -> bool {
        self.program.to_lowercase() == program.to_lowercase()
    }

    /// Settings inside the game that go with the preset.
    pub fn advice(&self) -> Option<&'static str> {
        if self.is("Overwatch.exe") {
            Some(tr(
                "게임의 사운드 설정에서 오디오 믹스를 '스튜디오 레퍼런스'로 두는 것을 권합니다. 게임의 야간 모드와 이 앱의 '작은 소리 키우기'는 하나만 켜세요. 둘 다 켜면 소리가 두 번 압축됩니다.",
                "In the game's sound options, 'Studio Reference' is a good audio mix. Use either its night mode or 'Boost quiet sounds' here. With both, the sound is compressed twice.",
            ))
        } else if self.is("TslGame.exe") {
            Some(tr(
                "게임의 사운드 설정에서 HRTF를 켜고 Windows의 공간 음향은 끄세요. 둘 다 켜면 소리의 방향이 흐려집니다. 훈련장에서 총소리로 비교해 보세요.",
                "Turn on HRTF in the game's sound options and turn off spatial sound in Windows. With both, directions blur. Compare them with gunshots in training mode.",
            ))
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
        let game = |[program, name, _]: [&str; 3], preset: &str| {
            Game::new(name.into(), program.into(), preset.into())
        };
        Self {
            enabled: true,
            list: vec![game(KNOWN[0], FOOTSTEPS), game(KNOWN[1], BATTLE_ROYALE)],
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
    /// Gives games another preset if theirs no longer comes with the app. Without one
    /// that is like it they get that of a new game.
    pub fn replace_retired(&mut self, exists: impl Fn(&str) -> bool) {
        for game in &mut self.list {
            if game.preset.starts_with("factory.") && !exists(&game.preset) {
                let known = RETIRED.iter().find(|[old, _]| *old == game.preset);
                game.preset = known.map_or(FOOTSTEPS, |[_, new]| new).into();
            }
        }
    }

    /// Whether the sound changes when this game starts.
    pub fn follows(&self, game: &Game) -> bool {
        self.enabled && game.automatic
    }

    /// Whether one of them is running, even if the sound does not follow it.
    pub fn is_any_running(&self, running: &[String]) -> bool {
        running.iter().any(|program| self.has(program))
    }

    /// The game that is running and followed.
    pub fn active(&self) -> Option<&Game> {
        let program = &self.active.as_ref()?.program;
        self.list.iter().find(|g| g.program == *program)
    }

    pub fn active_mut(&mut self) -> Option<&mut Game> {
        let program = &self.active.as_ref()?.program;
        self.list.iter_mut().find(|g| g.program == *program)
    }

    /// Gives a game a new preset, which is already in use if the game is running. Returns
    /// the name of the game if it is still there.
    pub fn assign(&mut self, program: &str, id: &str) -> Option<String> {
        let game = self.list.iter_mut().find(|g| g.program == program)?;
        game.preset = id.into();
        let active = self.active.as_mut();
        if let Some(active) = active.filter(|a| a.program == program) {
            active.preset = id.into();
        }
        Some(game.title().into())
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
            let game = game.filter(|g| self.enabled && g.automatic);
            if let Some(game) = game {
                if is_running(&game) {
                    *seen = now;
                }
                let is_over = now - *seen >= GONE_AFTER;
                if !is_over && game.preset != active.preset && exists(&game.preset) {
                    active.preset.clone_from(&game.preset);
                    if std::mem::take(&mut active.is_over) {
                        active.before.clone_from(current);
                        active.was_preset = !is_modified;
                    }
                    return Some(Switch::Preset(game.preset.clone()));
                }
                if !is_over {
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
        let mut games = self.list.iter().filter(|g| g.automatic && is_running(g));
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
    fn a_game_keeps_a_preset_when_its_own_is_retired() {
        let mut games = Games::default();
        let wanted = games.clone();
        games.list[0].preset = "factory.overwatch".into();
        games.list[1].preset = "factory.battlegrounds".into();
        let library = eq_core::PresetLibrary::default();
        let exists = |id: &str| library.get(id).is_some();
        games.replace_retired(exists);
        assert_eq!(games, wanted);
        games.list[0].preset = "user.3".into();
        games.list[1].preset = "factory.racing".into();
        games.replace_retired(exists);
        assert_eq!(games.list[0].preset, "user.3");
        assert_eq!(games.list[1].preset, FOOTSTEPS);
        assert!(RETIRED.iter().all(|[old, new]| !exists(old) && exists(new)));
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
        assert_eq!(started, Some(Switch::Preset(BATTLE_ROYALE.into())));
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
    fn a_game_can_be_left_out() {
        let mut games = Games::default();
        let music = Snapshot {
            profile: Profile::flat(),
            preset_id: Some("factory.rock".into()),
        };
        let in_game = Snapshot {
            preset_id: Some(FOOTSTEPS.into()),
            ..music.clone()
        };
        let programs = running(&["Overwatch.exe"]);
        let mut seen = 0.0;
        let mut at = |games: &mut Games, current: &Snapshot, programs: &[String], now| {
            games.follow(programs, (current, false), |_| true, &mut seen, now)
        };
        games.list[0].automatic = false;
        assert_eq!(at(&mut games, &music, &programs, 1.0), None);
        assert!(games.active().is_none());
        // The other one still counts.
        let both = running(&["Overwatch.exe", "TslGame.exe"]);
        let switch = at(&mut games.clone(), &music, &both, 2.0);
        assert_eq!(switch, Some(Switch::Preset(BATTLE_ROYALE.into())));
        // Both ways work while it runs.
        games.list[0].automatic = true;
        let switch = at(&mut games, &music, &programs, 3.0);
        assert_eq!(switch, Some(Switch::Preset(FOOTSTEPS.into())));
        games.list[0].automatic = false;
        let switch = at(&mut games, &in_game, &programs, 4.0);
        assert!(matches!(switch, Some(Switch::Back { to, .. }) if to == music));

        let old = r#"{"name": "A", "program": "a.exe", "preset": "factory.fps"}"#;
        assert!(serde_json::from_str::<Game>(old).unwrap().automatic);
    }

    #[test]
    fn a_game_that_ended_with_the_app_brings_nothing_new() {
        let mut games = Games::default();
        let music = Snapshot {
            profile: Profile::flat(),
            preset_id: Some("factory.rock".into()),
        };
        let programs = running(&["TslGame.exe"]);
        games.follow(&programs, (&music, false), |_| true, &mut 0.0, 1.0);
        let in_game = Snapshot {
            preset_id: Some(BATTLE_ROYALE.into()),
            ..music.clone()
        };
        // An update of the app has replaced it.
        games.list[1].preset = FOOTSTEPS.into();
        let mut seen = f64::NEG_INFINITY;
        let switch = games.follow(&[], (&in_game, false), |_| true, &mut seen, 2.0);
        assert!(matches!(switch, Some(Switch::Back { to, .. }) if to == music));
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
