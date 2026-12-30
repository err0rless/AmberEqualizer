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
fn factory_presets() -> Vec<Preset> {
    use FilterKind::{HighPass, HighShelf, LowShelf, Peak};

    let preset = |id: &str, name: &str, category, description: &str, profile| Preset {
        id: format!("factory.{id}"),
        name: name.into(),
        category,
        description: description.into(),
        profile,
    };
    let bands = |list: &[(FilterKind, f32, f32, f32)]| Profile {
        preamp_db: 0.0,
        auto_preamp: true,
        leveling: 0.0,
        bands: list
            .iter()
            .map(|&(kind, freq, gain, q)| Band::new(kind, freq, gain, q))
            .collect(),
    };
    let leveled = |leveling, profile| Profile {
        leveling,
        ..profile
    };
    // Lowers the first bands only while they are loud, as in an explosion. The
    // threshold suits games at a usual volume.
    let dynamic = |loud: &[_], always: &[_]| {
        let mut profile = bands(loud);
        for band in &mut profile.bands {
            *band = band.with_threshold(-34.0);
        }
        profile.bands.extend(bands(always).bands);
        profile.bands.sort_by(|a, b| a.freq.total_cmp(&b.freq));
        profile
    };
    let game = Category::Game;
    let music = Category::Music;

    vec![
        preset(
            "fps",
            "발소리 강조",
            game,
            "폭발음이 클 때만 줄이고 작은 소리를 키웁니다",
            leveled(
                0.35,
                dynamic(
                    &[(LowShelf, 110.0, -8.0, 0.71)],
                    &[
                        (HighPass, 30.0, 0.0, 0.71),
                        (Peak, 250.0, -2.0, 1.0),
                        (Peak, 1800.0, 2.5, 1.2),
                        (Peak, 3200.0, 4.5, 1.1),
                        (Peak, 6500.0, 2.0, 1.8),
                        (HighShelf, 12_000.0, -1.5, 0.71),
                    ],
                ),
            ),
        ),
        // The studies behind these two are about hearing directions, not about the
        // games: nobody has published measurements of their sounds. So they stay
        // gentle and leave everything above 5 kHz alone, where the ear finds out
        // what is in front, behind and above.
        preset(
            "overwatch",
            "오버워치",
            game,
            "폭발음이 클 때만 줄이고 발소리와 대사를 살립니다",
            leveled(
                0.2,
                dynamic(
                    &[(LowShelf, 120.0, -7.0, 0.71), (Peak, 300.0, -3.0, 1.0)],
                    &[
                        (HighPass, 30.0, 0.0, 0.71),
                        (Peak, 2200.0, 2.0, 0.9),
                        (Peak, 3500.0, 1.5, 1.2),
                    ],
                ),
            ),
        ),
        preset(
            "battlegrounds",
            "배틀그라운드",
            game,
            "차량과 폭격이 클 때만 줄이고 발소리를 키웁니다",
            leveled(
                0.15,
                dynamic(
                    &[(LowShelf, 90.0, -8.0, 0.71)],
                    &[
                        (HighPass, 35.0, 0.0, 0.71),
                        (Peak, 250.0, 1.0, 0.8),
                        (Peak, 1200.0, 1.5, 0.8),
                        (Peak, 2800.0, 2.5, 0.8),
                    ],
                ),
            ),
        ),
        preset(
            "immersive",
            "몰입형 어드벤처",
            game,
            "저역의 무게감과 공간감을 더합니다",
            bands(&[
                (LowShelf, 80.0, 4.0, 0.71),
                (Peak, 320.0, -2.0, 0.9),
                (Peak, 2500.0, 1.5, 1.0),
                (Peak, 5000.0, -1.0, 2.0),
                (HighShelf, 10_000.0, 3.0, 0.71),
            ]),
        ),
        preset(
            "racing",
            "레이싱·액션",
            game,
            "엔진음과 타격감을 강조합니다",
            bands(&[
                (LowShelf, 65.0, 5.0, 0.71),
                (Peak, 130.0, 2.5, 1.0),
                (Peak, 450.0, -2.5, 1.0),
                (Peak, 3500.0, 2.0, 1.0),
                (HighShelf, 9000.0, 1.0, 0.71),
            ]),
        ),
        preset(
            "voice_chat",
            "음성 채팅",
            game,
            "팀원 목소리가 잘 들리도록 중역을 앞으로 냅니다",
            bands(&[
                (HighPass, 80.0, 0.0, 0.71),
                (Peak, 200.0, -3.0, 0.9),
                (Peak, 1500.0, 2.5, 0.8),
                (Peak, 3000.0, 3.5, 1.0),
                (HighShelf, 9000.0, -3.0, 0.71),
            ]),
        ),
        preset(
            "night",
            "야간 게임",
            game,
            "저음을 줄이고 작은 소리는 잘 들리게 합니다",
            leveled(
                0.5,
                bands(&[
                    (HighPass, 45.0, 0.0, 0.71),
                    (LowShelf, 150.0, -6.0, 0.71),
                    (Peak, 2500.0, 1.5, 0.8),
                    (Peak, 7000.0, -2.5, 1.2),
                ]),
            ),
        ),
        preset(
            "flat",
            "원래 소리",
            music,
            "보정 없는 원음입니다",
            Profile::flat(),
        ),
        preset(
            "bass",
            "베이스 부스트",
            music,
            "중역을 흐리지 않고 저역만 올립니다",
            Profile::octaves([6.0, 5.0, 3.0, -0.5, -1.0, 0.0, 0.0, 0.0, 0.5, 1.0]),
        ),
        preset(
            "vocal",
            "보컬",
            music,
            "목소리의 존재감을 살립니다",
            Profile::octaves([-2.0, -1.5, -1.0, -1.0, 0.5, 2.0, 3.0, 2.5, 0.5, 0.5]),
        ),
        preset(
            "rock",
            "록",
            music,
            "드럼과 기타의 양 끝을 강조합니다",
            Profile::octaves([3.5, 3.0, 1.5, -0.5, -1.5, -0.5, 1.5, 2.5, 3.0, 2.5]),
        ),
        preset(
            "electronic",
            "일렉트로닉",
            music,
            "서브 베이스와 고역의 선명도를 올립니다",
            Profile::octaves([5.0, 4.5, 1.5, -1.0, -2.0, 0.0, 0.5, 1.5, 3.0, 4.0]),
        ),
        preset(
            "hiphop",
            "힙합",
            music,
            "킥과 베이스에 무게를 싣습니다",
            Profile::octaves([5.0, 5.0, 3.0, 1.0, -1.0, -0.5, 1.0, 0.5, 1.5, 2.0]),
        ),
        preset(
            "acoustic",
            "어쿠스틱·재즈",
            music,
            "악기의 질감과 공기감을 살립니다",
            Profile::octaves([1.5, 1.5, 2.0, 1.0, 0.0, 0.5, 1.0, 1.5, 2.0, 1.5]),
        ),
        preset(
            "classical",
            "클래식",
            music,
            "과장 없이 홀의 저역과 고역을 보탭니다",
            Profile::octaves([2.0, 1.5, 0.5, 0.0, 0.0, 0.0, -0.5, -0.5, 1.0, 2.0]),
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
            "" => "새 프리셋",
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
