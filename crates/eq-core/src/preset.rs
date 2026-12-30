//! Presets, and the library that keeps them.

mod factory;

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use self::factory::factory_presets;
use crate::storage::{LoadError, read_json, write_json};
use crate::{Profile, tr};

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
                let mut repeated = Vec::new();
                for mut preset in user.unwrap_or_default() {
                    if library.get(&preset.id).is_some() {
                        repeated.push(preset);
                        continue;
                    }
                    library.reserve(&preset.id);
                    preset.category = Category::User;
                    preset.profile = preset.profile.sanitized();
                    library.presets.push(preset);
                }
                // Now the numbers of all others are taken.
                for preset in repeated {
                    library.add(&preset.name, preset.profile);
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
    fn presets_with_the_same_id_are_all_kept() {
        let path = temp_file("same-id");
        let mut library = PresetLibrary::default();
        library.add("a", Profile::flat());
        library.add("b", Profile::octaves([1.0; 10]));
        library.add("c", Profile::flat());
        library.save(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replace("user.2", "user.1")).unwrap();

        let (loaded, error) = PresetLibrary::load(&path);
        assert!(error.is_none());
        let user: Vec<_> = loaded.in_category(Category::User).collect();
        let names: Vec<_> = user.iter().map(|p| (&*p.id, &*p.name)).collect();
        assert_eq!(names, [("user.1", "a"), ("user.3", "c"), ("user.4", "b")]);
        assert_eq!(user[2].profile, Profile::octaves([1.0; 10]));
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
