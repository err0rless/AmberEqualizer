//! Volumes of programs: which ones belong to a game and when to change them back.

use std::collections::{BTreeMap, BTreeSet};

use eq_audio::{Channel, Level};
use serde::{Deserialize, Serialize};

/// By the name of the file of the program.
pub type Volumes = BTreeMap<String, Level>;

/// What is left of the volume during a call.
pub const DURING_CALLS: f32 = 0.4;

/// Programs that use the microphone only while someone calls. Games are not among
/// them, as many keep it open all the time.
const CALLERS: [&str; 13] = [
    "Discord.exe",
    "DiscordPTB.exe",
    "DiscordCanary.exe",
    "KakaoTalk.exe",
    "LINE.exe",
    "Skype.exe",
    "slack.exe",
    "Teams.exe",
    "ms-teams.exe",
    "TeamSpeak.exe",
    "ts3client_win64.exe",
    "WhatsApp.exe",
    "Zoom.exe",
];

pub fn is_caller(program: &str) -> bool {
    CALLERS
        .iter()
        .any(|name| name.eq_ignore_ascii_case(program))
}

pub fn is_calling(recording: &[String]) -> bool {
    recording.iter().any(|program| is_caller(program))
}

/// Windows remembers the usual volumes itself. This only holds what deviates.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mixer {
    /// Programs that get quieter during calls.
    pub quiet: BTreeSet<String>,
    /// Usual volumes of the programs that have another one at the moment. It
    /// survives a crash, or they would stay like that.
    held: Volumes,
}

impl Mixer {
    /// Whether volumes may have to change without the user. `volumes` are those of
    /// the running game.
    pub fn is_needed(&self, volumes: Option<&Volumes>) -> bool {
        !self.held.is_empty() || !self.quiet.is_empty() || volumes.is_some_and(|v| !v.is_empty())
    }

    /// The volume that the user has chosen, which a call may lower.
    pub fn chosen(&self, volumes: Option<&Volumes>, channel: &Channel) -> Level {
        let of_game = volumes.and_then(|v| v.get(&channel.program));
        let level = of_game.or_else(|| self.held.get(&channel.program));
        *level.unwrap_or(&channel.level)
    }

    pub fn is_lowered(&self, program: &str, is_calling: bool) -> bool {
        is_calling && self.quiet.contains(program) && !is_caller(program)
    }

    /// Stores a choice of the user, for the running game if there is one. Returns
    /// whether the usual volume itself has to change, which is not stored here.
    pub fn choose(
        &mut self,
        volumes: Option<&mut Volumes>,
        channel: &Channel,
        level: Level,
    ) -> bool {
        let program = channel.program.clone();
        if let Some(volumes) = volumes {
            self.held.entry(program.clone()).or_insert(channel.level);
            volumes.insert(program, level);
        } else if let Some(usual) = self.held.get_mut(&program) {
            *usual = level;
        } else {
            return true;
        }
        false
    }

    /// Returns the volumes to set. `applied` remembers those of before, so that
    /// each is set once and changes in Windows itself are left alone.
    pub fn follow(
        &mut self,
        volumes: Option<&Volumes>,
        is_calling: bool,
        channels: &[Channel],
        applied: &mut Volumes,
    ) -> Vec<(String, Level)> {
        let mut changes = Vec::new();
        for channel in channels {
            let program = &channel.program;
            let of_game = volumes.and_then(|v| v.get(program));
            let is_lowered = self.is_lowered(program, is_calling);
            if of_game.is_none() && !is_lowered {
                applied.remove(program);
                if let Some(usual) = self.held.remove(program) {
                    changes.push((program.clone(), usual));
                }
                continue;
            }
            let usual = self.held.entry(program.clone()).or_insert(channel.level);
            let mut wanted = *of_game.unwrap_or(usual);
            if is_lowered {
                wanted.volume *= DURING_CALLS;
            }
            let before = applied.insert(program.clone(), wanted);
            if before.unwrap_or(channel.level) != wanted {
                changes.push((program.clone(), wanted));
            }
        }
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(volume: f32) -> Level {
        Level {
            volume,
            muted: false,
        }
    }

    /// Windows with a game, a caller and music.
    struct Desk {
        mixer: Mixer,
        channels: Vec<Channel>,
        applied: Volumes,
    }

    impl Desk {
        fn new() -> Self {
            let channel = |program: &str, volume| Channel {
                program: program.into(),
                path: None,
                level: level(volume),
                peak: 0.0,
                is_active: true,
            };
            Self {
                mixer: Mixer::default(),
                channels: vec![
                    channel("game.exe", 1.0),
                    channel("Discord.exe", 0.8),
                    channel("music.exe", 0.5),
                ],
                applied: Volumes::new(),
            }
        }

        fn follow(&mut self, volumes: Option<&Volumes>, is_calling: bool) -> usize {
            let (channels, applied) = (&self.channels, &mut self.applied);
            let changes = self.mixer.follow(volumes, is_calling, channels, applied);
            for (program, level) in &changes {
                let channel = self.channels.iter_mut().find(|c| c.program == *program);
                channel.unwrap().level = *level;
            }
            changes.len()
        }

        fn volumes(&self) -> Vec<f32> {
            self.channels.iter().map(|c| c.level.volume).collect()
        }
    }

    #[test]
    fn a_game_has_volumes_of_its_own() {
        let mut desk = Desk::new();
        let mut game = Volumes::new();
        assert_eq!(desk.follow(Some(&game), false), 0);
        assert!(!desk.mixer.is_needed(Some(&game)));
        let music = desk.channels[2].clone();
        assert!(!desk.mixer.choose(Some(&mut game), &music, level(0.2)));
        assert_eq!(desk.follow(Some(&game), false), 1);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.2]);
        assert_eq!(desk.follow(Some(&game), false), 0);

        // The game ends while the music is closed. It comes back later.
        let music = desk.channels.pop().unwrap();
        desk.applied.retain(|program, _| program != "music.exe");
        desk.follow(None, false);
        assert!(desk.mixer.is_needed(None));
        desk.channels.push(music);
        assert_eq!(desk.follow(None, false), 1);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.5]);
        assert_eq!(desk.mixer, Mixer::default());

        // And the next time.
        assert_eq!(desk.follow(Some(&game), false), 1);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.2]);
        // Changes in Windows stay until the end.
        desk.channels[2].level = level(0.3);
        assert_eq!(desk.follow(Some(&game), false), 0);
        desk.follow(None, false);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.5]);
    }

    #[test]
    fn calls_lower_what_was_chosen() {
        let mut desk = Desk::new();
        desk.mixer.quiet = ["music.exe".into(), "Discord.exe".into()].into();
        desk.follow(None, true);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.2]);
        // The slider keeps its place and can be moved.
        let music = desk.channels[2].clone();
        assert_eq!(desk.mixer.chosen(None, &music), level(0.5));
        assert!(!desk.mixer.choose(None, &music, level(1.0)));
        desk.follow(None, true);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.4]);

        // A game starts and ends during the call.
        let game = Volumes::from([("music.exe".into(), level(0.5))]);
        desk.follow(Some(&game), true);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.2]);
        desk.follow(None, true);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.4]);
        desk.follow(None, false);
        assert_eq!(desk.volumes(), [1.0, 0.8, 1.0]);
        let music = desk.channels[2].clone();
        assert!(desk.mixer.choose(None, &music, level(0.1)));
    }

    #[test]
    fn a_fast_change_there_and_back_arrives() {
        let mut desk = Desk::new();
        let mut game = Volumes::new();
        // The channel still tells the old volume.
        let old = desk.channels.clone();
        for volume in [0.6, 0.5] {
            desk.mixer.choose(Some(&mut game), &old[2], level(volume));
            let applied = &mut desk.applied;
            let changes = desk.mixer.follow(Some(&game), false, &old, applied);
            assert_eq!(changes, [("music.exe".to_string(), level(volume))]);
        }
    }

    #[test]
    fn only_callers_make_a_call() {
        assert!(is_calling(&["game.exe".into(), "discord.exe".into()]));
        assert!(!is_calling(&["game.exe".into()]));
    }
}
