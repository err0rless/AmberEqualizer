//! Volumes of programs: which ones belong to a game and when to change them back.

use std::collections::{BTreeMap, BTreeSet};

use eq_audio::{Channel, Level};
use serde::{Deserialize, Serialize};

/// By the name of the file of a program, or by the id of a channel.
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
    /// Usual volumes of the channels that have another one at the moment. It
    /// survives a crash, or they would stay like that.
    held: Volumes,
}

impl Mixer {
    /// Whether volumes may have to change without the user. `volumes` are those of
    /// the running game.
    pub fn is_needed(&self, volumes: Option<&Volumes>) -> bool {
        !self.held.is_empty() || !self.quiet.is_empty() || volumes.is_some_and(|v| !v.is_empty())
    }

    /// Number of volumes that have to be restored some day.
    pub fn held(&self) -> usize {
        self.held.len()
    }

    /// The volume before a call lowers it. `applied` is explained at
    /// [`follow`](Self::follow).
    pub fn chosen(&self, is_calling: bool, channel: &Channel, applied: &Volumes) -> Level {
        let mut level = channel.level;
        if applied.contains_key(&channel.id) && self.is_lowered(&channel.program, is_calling) {
            level.volume = (level.volume / DURING_CALLS).min(1.0);
        }
        level
    }

    pub fn is_lowered(&self, program: &str, is_calling: bool) -> bool {
        is_calling && self.quiet.contains(program) && !is_caller(program)
    }

    /// Stores a choice of the user, for the running game if there is one. Returns
    /// the volume to set.
    pub fn choose(
        &mut self,
        volumes: Option<&mut Volumes>,
        is_calling: bool,
        channel: &Channel,
        level: Level,
        applied: &mut Volumes,
    ) -> Level {
        if let Some(volumes) = volumes {
            self.held.entry(channel.id.clone()).or_insert(channel.level);
            volumes.insert(channel.program.clone(), level);
        } else if let Some(usual) = self.held.get_mut(&channel.id) {
            *usual = level;
        } else {
            // Windows remembers it.
            return level;
        }
        let level = self.during_call(&channel.program, is_calling, level);
        applied.insert(channel.id.clone(), level);
        level
    }

    fn during_call(&self, program: &str, is_calling: bool, mut level: Level) -> Level {
        if self.is_lowered(program, is_calling) {
            level.volume *= DURING_CALLS;
        }
        level
    }

    /// Returns the ids of channels and the volumes to set. `applied` remembers
    /// those of before by id, so that each is set once and changes in Windows
    /// itself are left alone.
    pub fn follow(
        &mut self,
        volumes: Option<&Volumes>,
        is_calling: bool,
        channels: &[Channel],
        applied: &mut Volumes,
    ) -> Vec<(String, Level)> {
        let mut changes = Vec::new();
        for channel in channels {
            let id = &channel.id;
            let of_game = volumes.and_then(|v| v.get(&channel.program));
            if of_game.is_none() && !self.is_lowered(&channel.program, is_calling) {
                applied.remove(id);
                if let Some(usual) = self.held.remove(id) {
                    changes.push((id.clone(), usual));
                }
                continue;
            }
            let usual = *self.held.entry(id.clone()).or_insert(channel.level);
            let wanted = *of_game.unwrap_or(&usual);
            let wanted = self.during_call(&channel.program, is_calling, wanted);
            let before = applied.insert(id.clone(), wanted);
            if before.unwrap_or(channel.level) != wanted {
                changes.push((id.clone(), wanted));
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

    fn channel(program: &str, device: &str, volume: f32) -> Channel {
        Channel {
            id: format!("{program}|{device}"),
            program: program.into(),
            path: None,
            level: level(volume),
            peak: 0.0,
            is_active: true,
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
            Self {
                mixer: Mixer::default(),
                channels: vec![
                    channel("game.exe", "a", 1.0),
                    channel("Discord.exe", "a", 0.8),
                    channel("music.exe", "a", 0.5),
                ],
                applied: Volumes::new(),
            }
        }

        fn follow(&mut self, volumes: Option<&Volumes>, is_calling: bool) -> usize {
            let (channels, applied) = (&self.channels, &mut self.applied);
            let changes = self.mixer.follow(volumes, is_calling, channels, applied);
            for (id, level) in &changes {
                let channel = self.channels.iter_mut().find(|c| c.id == *id);
                channel.unwrap().level = *level;
            }
            changes.len()
        }

        /// Moves the slider of the music.
        fn choose(&mut self, volumes: Option<&mut Volumes>, is_calling: bool, volume: f32) {
            let (music, applied) = (&mut self.channels[2], &mut self.applied);
            music.level = self
                .mixer
                .choose(volumes, is_calling, music, level(volume), applied);
        }

        fn shown(&self, is_calling: bool) -> f32 {
            let music = &self.channels[2];
            let chosen = self.mixer.chosen(is_calling, music, &self.applied);
            (chosen.volume * 100.0).round() / 100.0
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
        desk.choose(Some(&mut game), false, 0.2);
        assert_eq!(desk.follow(Some(&game), false), 0);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.2]);

        // The game ends while the music is closed. It comes back later.
        let music = desk.channels.pop().unwrap();
        desk.applied.retain(|id, _| *id != music.id);
        desk.follow(None, false);
        assert!(desk.mixer.is_needed(None));
        desk.channels.push(music);
        assert_eq!(desk.follow(None, false), 1);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.5]);
        assert_eq!(desk.mixer, Mixer::default());

        // And the next time.
        assert_eq!(desk.follow(Some(&game), false), 1);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.2]);
        // Changes in Windows are shown and stay until the end.
        desk.channels[2].level = level(0.3);
        assert_eq!(desk.follow(Some(&game), false), 0);
        assert_eq!(desk.shown(false), 0.3);
        desk.choose(Some(&mut game), false, 0.2);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.2]);
        desk.follow(None, false);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.5]);
    }

    #[test]
    fn every_device_has_its_own_usual_volume() {
        let mut desk = Desk::new();
        let game = Volumes::from([("music.exe".into(), level(0.2))]);
        desk.follow(Some(&game), false);
        // The user changes to the speakers.
        desk.channels.push(channel("music.exe", "b", 1.0));
        assert_eq!(desk.follow(Some(&game), false), 1);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.2, 0.2]);
        desk.follow(None, false);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.5, 1.0]);
    }

    #[test]
    fn calls_lower_what_was_chosen() {
        let mut desk = Desk::new();
        desk.mixer.quiet = ["music.exe".into(), "Discord.exe".into()].into();
        // Nothing is lowered yet when the call has just begun.
        assert_eq!(desk.shown(true), 0.5);
        desk.follow(None, true);
        assert_eq!(desk.volumes(), [1.0, 0.8, 0.2]);
        // The slider keeps its place and can be moved.
        assert_eq!(desk.shown(true), 0.5);
        desk.choose(None, true, 1.0);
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
        desk.choose(None, false, 0.1);
        assert_eq!(desk.mixer.held(), 0);
    }

    #[test]
    fn only_callers_make_a_call() {
        assert!(is_calling(&["game.exe".into(), "discord.exe".into()]));
        assert!(!is_calling(&["game.exe".into()]));
    }
}
