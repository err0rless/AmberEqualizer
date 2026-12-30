use crate::tr;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::storage::{LoadError, read_json, write_json};
use crate::{Band, FilterKind, Profile};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Game,
    Music,
    User,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub category: Category,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub profile: Profile,
}

impl Preset {
    pub fn is_user(&self) -> bool {
        self.category == Category::User
    }
}

/// Built-in presets. Their ids are stable because the app stores them.
///
/// None of the values are our own: see `docs/features/equalizer.md` for the sources.
fn factory_presets() -> Vec<Preset> {
    use FilterKind::{HighPass, HighShelf, LowShelf, Peak};

    let preset = |id: &str, name: &str, category, description: &str, bands| Preset {
        id: format!("factory.{id}"),
        name: name.into(),
        category,
        description: description.into(),
        profile: Profile {
            preamp_db: 0.0,
            auto_preamp: true,
            leveling: 0.0,
            bands,
        },
    };
    let bands = |list: &[(FilterKind, f32, f32, f32)]| -> Vec<Band> {
        let band = |&(kind, freq, gain, q)| Band::new(kind, freq, gain, q);
        list.iter().map(band).collect()
    };
    // Winamp gives points of a curve at 60 Hz to 16 kHz, not filters. These follow the
    // curve within about 1 dB.
    let winamp = |[low, a, b, c, d, e, f, high]: [f32; 8]| {
        bands(&[
            (LowShelf, 100.0, low, 0.71),
            (Peak, 170.0, a, 1.0),
            (Peak, 310.0, b, 1.2),
            (Peak, 600.0, c, 1.2),
            (Peak, 1000.0, d, 1.2),
            (Peak, 3000.0, e, 0.8),
            (Peak, 6000.0, f, 1.0),
            (HighShelf, 9000.0, high, 0.71),
        ])
    };
    let game = Category::Game;
    let music = Category::Music;

    vec![
        preset(
            "fps",
            tr("발소리 강조", "Footsteps"),
            game,
            tr(
                "발소리의 울림과 고음을 올립니다 · SteelSeries Sonar",
                "Lifts the body and treble of footsteps · SteelSeries Sonar",
            ),
            bands(&[]),
        ),
        preset(
            "overwatch",
            tr("오버워치", "Overwatch"),
            game,
            tr(
                "깊은 저음을 줄이고 고음을 올립니다 · SteelSeries Sonar",
                "Less deep bass, more treble · SteelSeries Sonar",
            ),
            bands(&[]),
        ),
        preset(
            "battlegrounds",
            tr("배틀그라운드", "PUBG"),
            game,
            tr(
                "저음을 잘라내고 중음과 고음을 올립니다 · SteelSeries Sonar",
                "Cuts the bass, lifts mids and treble · SteelSeries Sonar",
            ),
            bands(&[]),
        ),
        preset(
            "racing",
            tr("레이싱", "Racing"),
            game,
            tr(
                "엔진음과 노면 소리를 키웁니다 · SteelSeries Sonar",
                "Brings out engine and road noise · SteelSeries Sonar",
            ),
            bands(&[]),
        ),
        preset(
            "voice_chat",
            tr("음성 채팅", "Voice chat"),
            game,
            tr(
                "저음을 줄여 목소리를 또렷하게 합니다 · SteelSeries Sonar",
                "Less bass for clearer voices · SteelSeries Sonar",
            ),
            bands(&[]),
        ),
        preset(
            "flat",
            tr("원래 소리", "Original"),
            music,
            tr(
                "보정하지 않은 원래 소리입니다",
                "The sound as it is, unchanged",
            ),
            Profile::flat().bands,
        ),
        preset(
            "perfect",
            tr("퍼펙트 EQ", "Perfect EQ"),
            music,
            tr(
                "저음과 고음을 고르게 올립니다 · Ziyad Nazem",
                "Lifts bass and treble evenly · Ziyad Nazem",
            ),
            bands(&[
                (Peak, 32.0, 4.0, 1.5),
                (Peak, 64.0, 2.0, 1.5),
                (Peak, 125.0, 1.0, 1.5),
                (Peak, 250.0, 0.0, 1.5),
                (Peak, 500.0, -1.0, 1.5),
                (Peak, 1000.0, -2.0, 1.5),
                (Peak, 2000.0, 0.0, 1.5),
                (Peak, 4000.0, 2.0, 1.5),
                (Peak, 8000.0, 3.0, 1.5),
                (Peak, 16_000.0, 3.0, 1.5),
            ]),
        ),
        preset(
            "bass",
            tr("베이스 부스트", "Bass boost"),
            music,
            tr(
                "저음을 크게 올립니다 · SteelSeries Sonar",
                "A lot more bass · SteelSeries Sonar",
            ),
            bands(&[]),
        ),
        preset(
            "vocal",
            tr("보컬", "Vocals"),
            music,
            tr(
                "목소리를 앞으로 끌어냅니다 · SteelSeries Sonar",
                "Brings voices forward · SteelSeries Sonar",
            ),
            bands(&[]),
        ),
        preset(
            "pop",
            tr("팝", "Pop"),
            music,
            tr("중음을 도톰하게 올립니다 · Winamp", "Fuller mids · Winamp"),
            winamp([-1.5, 2.0, 2.5, 3.0, 2.0, -0.5, -1.5, -1.5]),
        ),
        preset(
            "kpop",
            tr("케이팝", "K-pop"),
            music,
            tr(
                "저음과 목소리를 살짝 올립니다 · SteelSeries Sonar",
                "A little more bass and vocals · SteelSeries Sonar",
            ),
            bands(&[]),
        ),
        preset(
            "rock",
            tr("록", "Rock"),
            music,
            tr(
                "중음을 줄이고 저음과 고음을 강조합니다 · Winamp",
                "Fewer mids, more bass and treble · Winamp",
            ),
            winamp([4.5, 3.5, -3.5, -4.0, -1.5, 1.0, 4.5, 6.5]),
        ),
        preset(
            "electronic",
            tr("일렉트로닉", "Electronic"),
            music,
            tr(
                "킥과 고음을 강조합니다 · Winamp의 Techno",
                "Stronger kick and treble · Techno from Winamp",
            ),
            winamp([4.5, 3.5, -0.5, -2.5, -2.5, -1.0, 4.5, 5.5]),
        ),
        preset(
            "dance",
            tr("댄스", "Dance"),
            music,
            tr(
                "저음을 올리고 고음을 줄입니다 · Winamp",
                "More bass, less treble · Winamp",
            ),
            winamp([6.0, 3.5, 0.0, -0.5, 0.0, -3.0, -4.0, -2.0]),
        ),
        preset(
            "hiphop",
            tr("힙합", "Hip-hop"),
            music,
            tr(
                "킥과 베이스에 무게를 싣습니다 · SteelSeries Sonar",
                "Adds weight to kick and bass · SteelSeries Sonar",
            ),
            bands(&[]),
        ),
        preset(
            "acoustic",
            tr("재즈", "Jazz"),
            music,
            tr(
                "저음을 살짝 올려 따뜻하게 합니다 · SteelSeries Sonar",
                "A little more bass for warmth · SteelSeries Sonar",
            ),
            bands(&[]),
        ),
        preset(
            "classical",
            tr("클래식", "Classical"),
            music,
            tr(
                "고음을 부드럽게 줄입니다 · Winamp",
                "Softens the treble · Winamp",
            ),
            winamp([0.0, 0.0, 0.0, 0.0, 0.0, 0.5, -4.5, -5.0]),
        ),
        preset(
            "live",
            tr("라이브", "Live"),
            music,
            tr(
                "깊은 저음을 줄이고 중음을 올립니다 · Winamp",
                "Less deep bass, more mids · Winamp",
            ),
            winamp([-3.5, -0.5, 2.0, 1.5, 2.5, 3.0, 1.0, 1.5]),
        ),
    ]
}

/// Factory presets plus the presets created by the user.
pub struct PresetLibrary {
    presets: Vec<Preset>,
    /// Number of the next user preset. Ids are never used twice, as the undo
    /// history and the games may still refer to deleted presets.
    next: u64,
}

impl Default for PresetLibrary {
    fn default() -> Self {
        Self {
            presets: factory_presets(),
            next: 1,
        }
    }
}

impl PresetLibrary {
    /// Names the presets that come with the app in the present language.
    pub fn translate(&mut self) {
        for new in factory_presets() {
            if let Some(preset) = self.presets.iter_mut().find(|p| p.id == new.id) {
                *preset = new;
            }
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &Preset> {
        self.presets.iter()
    }

    pub fn in_category(&self, category: Category) -> impl Iterator<Item = &Preset> {
        self.presets.iter().filter(move |p| p.category == category)
    }

    pub fn get(&self, id: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.id == id)
    }

    /// Adds a user preset and returns its id. Name clashes get a number.
    pub fn add(&mut self, name: &str, profile: Profile) -> String {
        let id = format!("user.{}", self.next);
        self.next = self.next.saturating_add(1);
        self.presets.push(Preset {
            id: id.clone(),
            name: self.unique_name(name, None),
            category: Category::User,
            description: String::new(),
            profile: profile.sanitized(),
        });
        id
    }

    /// Keeps new presets from getting this id. Something still refers to it, maybe
    /// from before the last start.
    pub fn reserve(&mut self, id: &str) {
        if let Some(number) = number(id) {
            self.next = self.next.max(number.saturating_add(1));
        }
    }

    /// Replaces the profile of a user preset.
    pub fn overwrite(&mut self, id: &str, profile: Profile) -> bool {
        self.user_mut(id)
            .map(|p| p.profile = profile.sanitized())
            .is_some()
    }

    pub fn rename(&mut self, id: &str, name: &str) -> bool {
        let name = self.unique_name(name, Some(id));
        self.user_mut(id).map(|p| p.name = name).is_some()
    }

    /// Removes a user preset, returning it with its position for undo.
    pub fn remove(&mut self, id: &str) -> Option<(usize, Preset)> {
        let index = self
            .presets
            .iter()
            .position(|p| p.is_user() && p.id == id)?;
        Some((index, self.presets.remove(index)))
    }

    /// Puts back a preset returned by [`remove`](Self::remove).
    pub fn restore(&mut self, index: usize, mut preset: Preset) {
        if self.get(&preset.id).is_some() {
            self.add(&preset.name, preset.profile);
        } else {
            preset.name = self.unique_name(&preset.name, None);
            self.presets.insert(index.min(self.presets.len()), preset);
        }
    }

    /// `wanted`, or `wanted 2`, `wanted 3`, ... if it is already in use.
    pub fn unique_name(&self, wanted: &str, except: Option<&str>) -> String {
        let wanted = match wanted.trim() {
            "" => tr("새 프리셋", "New preset"),
            name => name,
        };
        let taken = |name: &str| {
            self.presets
                .iter()
                .any(|p| p.name == name && Some(p.id.as_str()) != except)
        };
        if !taken(wanted) {
            return wanted.into();
        }
        (2..)
            .map(|n| format!("{wanted} {n}"))
            .find(|name| !taken(name))
            .expect("the range is endless")
    }

    fn user_mut(&mut self, id: &str) -> Option<&mut Preset> {
        self.presets.iter_mut().find(|p| p.is_user() && p.id == id)
    }

    /// Reads user presets. On error the library still has factory presets.
    pub fn load(path: &Path) -> (Self, Option<LoadError>) {
        let mut library = Self::default();
        let error = match read_json::<Vec<Preset>>(path) {
            Ok(user) => {
                for mut preset in user.unwrap_or_default() {
                    if library.get(&preset.id).is_some() {
                        continue;
                    }
                    library.reserve(&preset.id);
                    preset.category = Category::User;
                    preset.profile = preset.profile.sanitized();
                    library.presets.push(preset);
                }
                None
            }
            Err(e) => Some(e),
        };
        (library, error)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let user: Vec<&Preset> = self.in_category(Category::User).collect();
        write_json(path, &user)
    }
}

/// The number in the id of a user preset.
fn number(id: &str) -> Option<u64> {
    id.strip_prefix("user.")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("eq-core-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("presets.json")
    }

    #[test]
    fn factory_presets_are_valid_and_unique() {
        let presets = factory_presets();
        for (i, p) in presets.iter().enumerate() {
            assert_eq!(p.profile, p.profile.clone().sanitized(), "{}", p.name);
            assert!(
                presets[..i]
                    .iter()
                    .all(|o| o.id != p.id && o.name != p.name)
            );
        }
    }

    #[test]
    fn winamp_presets_follow_the_original_curve() {
        const FREQS: [f32; 10] = [
            60.0, 170.0, 310.0, 600.0, 1000.0, 3000.0, 6000.0, 12_000.0, 14_000.0, 16_000.0,
        ];
        // From 1 to 64 with 0 dB at 33, as in Winamp's files.
        let originals = [
            ("rock", [45, 40, 23, 19, 26, 39, 47, 50, 50, 50]),
            ("pop", [29, 40, 44, 45, 41, 30, 28, 28, 29, 29]),
            ("electronic", [45, 42, 33, 23, 24, 33, 45, 48, 48, 47]),
            ("classical", [33, 33, 33, 33, 33, 33, 20, 20, 20, 16]),
            ("live", [24, 33, 39, 41, 42, 42, 39, 37, 37, 36]),
        ];
        let library = PresetLibrary::default();
        for (id, points) in originals {
            let profile = &library.get(&format!("factory.{id}")).unwrap().profile;
            for (freq, point) in FREQS.into_iter().zip(points) {
                let wanted = (point as f32 - 33.0) / 31.0 * 12.0;
                let curve = profile.response_db(freq, 48_000.0);
                assert!(
                    (curve - wanted).abs() < 1.7,
                    "{id} {freq}: {curve} {wanted}"
                );
            }
        }
    }

    #[test]
    fn user_presets_round_trip() {
        let path = temp_file("round-trip");
        let mut library = PresetLibrary::default();
        let first = library.add("내 헤드폰", Profile::octaves([1.0; 10]));
        let second = library.add(" 내 헤드폰 ", Profile::flat());
        assert_eq!(library.get(&second).unwrap().name, "내 헤드폰 2");
        assert!(library.rename(&second, "게임용"));
        assert!(library.overwrite(&first, Profile::octaves([2.0; 10])));
        library.save(&path).unwrap();

        let (loaded, error) = PresetLibrary::load(&path);
        assert!(error.is_none());
        assert!(loaded.iter().eq(library.iter()));
    }

    #[test]
    fn factory_presets_cannot_be_changed() {
        let mut library = PresetLibrary::default();
        assert!(!library.rename("factory.flat", "x"));
        assert!(!library.overwrite("factory.flat", Profile::octaves([1.0; 10])));
        assert!(library.remove("factory.flat").is_none());
    }

    #[test]
    fn remove_and_restore_keeps_order() {
        let mut library = PresetLibrary::default();
        let a = library.add("a", Profile::flat());
        library.add("b", Profile::flat());
        let before: Vec<Preset> = library.iter().cloned().collect();
        let (index, preset) = library.remove(&a).unwrap();
        library.restore(index, preset);
        assert!(library.iter().eq(before.iter()));
    }

    #[test]
    fn corrupt_file_is_kept_aside() {
        let path = temp_file("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "{ nope").unwrap();
        let (library, error) = PresetLibrary::load(&path);
        assert!(matches!(error, Some(LoadError::Corrupt { .. })));
        assert_eq!(library.in_category(Category::User).count(), 0);
        assert!(!path.exists());
        assert!(path.with_extension("backup1.json").exists());
    }

    #[test]
    fn ids_are_never_used_twice() {
        let mut library = PresetLibrary::default();
        let a = library.add("a", Profile::flat());
        library.remove(&a).unwrap();
        assert_ne!(library.add("b", Profile::flat()), a);

        let path = temp_file("ids");
        library.save(&path).unwrap();
        let (mut loaded, _) = PresetLibrary::load(&path);
        let c = loaded.add("c", Profile::flat());
        assert_eq!(loaded.iter().filter(|p| p.id == c).count(), 1);

        // The file does not know about deleted ones.
        let d = loaded.add("d", Profile::flat());
        loaded.remove(&d).unwrap();
        loaded.save(&path).unwrap();
        let (mut loaded, _) = PresetLibrary::load(&path);
        loaded.reserve(&d);
        loaded.reserve("factory.flat");
        assert_ne!(loaded.add("e", Profile::flat()), d);
    }
}
