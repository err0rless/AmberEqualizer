//! Application state without any UI, so the rules can be tested directly.

use std::path::{Path, PathBuf};

use eq_audio::{Device, HotKey, Shortcut};
use eq_core::storage::{LoadError, read_json, set_aside, write_json};
use eq_core::{
    Band, Category, FilterKind, Language, MAX_BANDS, Preset, PresetLibrary, Profile, tr,
};
use serde::{Deserialize, Serialize};

use crate::games::{Game, Games, Switch};
use crate::logo::Logo;
use crate::mixer::Mixer;
use crate::outputs::Outputs;
use crate::voice::Microphone;

const PRESETS: &str = "presets.json";
const SESSION: &str = "session.json";
const UNDO_LIMIT: usize = 200;
/// The preset that changes nothing.
pub const NEUTRAL: &str = "factory.flat";

/// What a game has done to the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameSwitch {
    Started,
    Ended {
        /// The preset of the game had changes that were not saved.
        lost_edits: bool,
    },
}

/// How the equalizer reaches the audio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMethod {
    #[default]
    #[serde(alias = "unset")]
    Apo,
    Relay,
}

/// Keys that work in all programs, apart from the one for muting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcuts {
    noise: Option<HotKey>,
    equalizer: Option<HotKey>,
    output: Option<HotKey>,
    /// They also play a sound.
    pub sound: bool,
    /// Guids of the outputs that the key for the output passes over.
    skipped: Vec<String>,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            // Any key may already do something in a game, so the user chooses.
            noise: None,
            equalizer: None,
            output: None,
            sound: true,
            skipped: Vec::new(),
        }
    }
}

impl Shortcuts {
    /// Whether the key for the output switches to this one.
    pub fn has(&self, device: &Device) -> bool {
        !self.skipped.iter().any(|guid| guid == device.guid())
    }

    pub fn set(&mut self, device: &Device, on: bool) {
        if on != self.has(device) {
            self.skipped.retain(|guid| guid != device.guid());
            if !on {
                self.skipped.push(device.guid().into());
            }
        }
    }
}

/// Everything that is restored on the next start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub enabled: bool,
    pub profile: Profile,
    pub preset_id: Option<String>,
    pub method: OutputMethod,
    pub relay_output: Option<String>,
    pub microphone: Microphone,
    pub games: Games,
    pub mixer: Mixer,
    pub outputs: Outputs,
    pub shortcuts: Shortcuts,
    /// Closing the window leaves the app running.
    pub close_to_tray: bool,
    /// The user has been told where the app is then.
    pub tray_explained: bool,
    pub logo: Logo,
    /// Asks once a day whether there is a newer version.
    pub looks_for_updates: bool,
    /// The one of Windows if the user has not chosen any.
    pub language: Option<Language>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            enabled: true,
            profile: Profile::flat(),
            preset_id: Some(NEUTRAL.into()),
            method: OutputMethod::default(),
            relay_output: None,
            microphone: Microphone::default(),
            games: Games::default(),
            mixer: Mixer::default(),
            outputs: Outputs::default(),
            shortcuts: Shortcuts::default(),
            close_to_tray: true,
            tray_explained: false,
            logo: Logo::default(),
            looks_for_updates: true,
            language: None,
        }
    }
}

/// The part of the session that can be undone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub profile: Profile,
    pub preset_id: Option<String>,
}

enum Step {
    /// The state before an edit.
    Edit(Snapshot),
    /// A deleted preset and its position.
    Deleted(usize, Preset),
}

/// From now on. Tests must not change the language of others.
fn speak(language: Language) {
    if cfg!(test) {
        eq_core::set_own_language(language);
    } else {
        eq_core::set_language(language);
    }
}

pub struct Model {
    pub session: Session,
    pub selected_band: Option<usize>,
    library: PresetLibrary,
    dir: PathBuf,
    saved_session: Session,
    /// The last attempt to write the presets failed.
    presets_unsaved: bool,
    /// Files that exist but could not be read. They must not be overwritten.
    unread: Vec<&'static str>,
    committed: Snapshot,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// Changes with every step in the history.
    revision: u64,
    /// When the active game was last running.
    game_seen: f64,
}

impl Session {
    /// The game that is running, if the sound is the one it has brought.
    pub fn game_of_sound(&self) -> Option<&Game> {
        self.games.before(self.preset_id.as_ref())?;
        self.games.active()
    }

    /// In the order of [`Shortcut::ALL`].
    pub fn keys(&self) -> [Option<HotKey>; 4] {
        let others = &self.shortcuts;
        let mute = self.microphone.mute_key;
        [mute, others.noise, others.equalizer, others.output]
    }

    fn key_mut(&mut self, shortcut: Shortcut) -> &mut Option<HotKey> {
        match shortcut {
            Shortcut::Mute => &mut self.microphone.mute_key,
            Shortcut::Noise => &mut self.shortcuts.noise,
            Shortcut::Equalizer => &mut self.shortcuts.equalizer,
            Shortcut::Output => &mut self.shortcuts.output,
        }
    }

    /// A key can only do one thing. Returns the shortcut that has lost it.
    pub fn set_key(&mut self, shortcut: Shortcut, key: Option<HotKey>) -> Option<Shortcut> {
        let mut others = Shortcut::ALL.into_iter().filter(|s| *s != shortcut);
        let before = others.find(|s| key.is_some() && *self.key_mut(*s) == key);
        if let Some(before) = before {
            *self.key_mut(before) = None;
        }
        *self.key_mut(shortcut) = key;
        before
    }
}

impl Model {
    /// Loads the state from `dir`. Problems are returned as messages.
    pub fn load(dir: &Path) -> (Self, Vec<String>) {
        let mut problems = Vec::new();
        let mut unread = Vec::new();
        // First, as it knows the language for everything else.
        let mut session = match read_json::<Session>(&dir.join(SESSION)) {
            Ok(session) => session.unwrap_or_default(),
            Err(e) => {
                if matches!(e, LoadError::Io(_)) {
                    unread.push(SESSION);
                }
                problems.push(tr!(
                    "이전 설정을 불러오지 못했습니다: {e}",
                    "Couldn't load your settings: {e}"
                ));
                Session::default()
            }
        };
        if let Some(language) = session.language {
            speak(language);
        }
        let (mut library, error) = PresetLibrary::load(&dir.join(PRESETS));
        if let Some(e) = error {
            if matches!(e, LoadError::Io(_)) {
                unread.push(PRESETS);
            }
            problems.push(tr!(
                "프리셋을 불러오지 못했습니다: {e}",
                "Couldn't load your presets: {e}"
            ));
        }
        let elsewhere = session.games.presets().chain(session.outputs.presets());
        for id in elsewhere.chain(session.preset_id.as_deref()) {
            library.reserve(id);
        }
        session.outputs.sanitize();
        session
            .games
            .replace_retired(|id| library.get(id).is_some());
        session.profile = session.profile.sanitized();
        session.microphone.voice = session.microphone.voice.sanitized();
        let mut this = Self {
            saved_session: session.clone(),
            committed: Snapshot {
                profile: session.profile.clone(),
                preset_id: None,
            },
            session,
            presets_unsaved: false,
            unread,
            selected_band: None,
            library,
            dir: dir.into(),
            undo: Vec::new(),
            redo: Vec::new(),
            revision: 0,
            game_seen: f64::NEG_INFINITY,
        };
        this.committed = this.snapshot();
        (this, problems)
    }

    pub fn set_language(&mut self, language: Language) {
        self.session.language = Some(language);
        speak(language);
        self.library.translate();
    }

    /// Where everything is saved.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn library(&self) -> &PresetLibrary {
        &self.library
    }

    /// The path for writing a file, after a version that could not be read at
    /// the start has been moved out of the way.
    fn target(&mut self, name: &'static str) -> std::io::Result<PathBuf> {
        let path = self.dir.join(name);
        if self.unread.contains(&name) {
            if path.exists() {
                set_aside(&path)?;
            }
            self.unread.retain(|n| *n != name);
        }
        Ok(path)
    }

    /// Saves the session and presets that could not be saved before.
    pub fn save_session(&mut self) -> std::io::Result<()> {
        let presets = if self.presets_unsaved {
            self.save_library()
        } else {
            Ok(())
        };
        // One file that cannot be written is no reason to lose the other.
        if self.session != self.saved_session {
            let path = self.target(SESSION)?;
            write_json(&path, &self.session)?;
            self.saved_session = self.session.clone();
        }
        presets
    }

    fn save_library(&mut self) -> std::io::Result<()> {
        self.presets_unsaved = true;
        let path = self.target(PRESETS)?;
        self.library.save(&path)?;
        self.presets_unsaved = false;
        Ok(())
    }

    // --- Presets ---------------------------------------------------------

    /// The presets in the order in which they are listed: the neutral one on its
    /// own, then each category.
    pub fn preset_groups(&self) -> Vec<(Option<Category>, Vec<&Preset>)> {
        let neutral = self.library.get(NEUTRAL).into_iter().collect();
        let mut groups = vec![(None, neutral)];
        for category in [Category::User, Category::Game, Category::Music] {
            let presets = self.library.in_category(category);
            groups.push((
                Some(category),
                presets.filter(|p| p.id != NEUTRAL).collect(),
            ));
        }
        groups
    }

    pub fn preset(&self) -> Option<&Preset> {
        self.library.get(self.session.preset_id.as_ref()?)
    }

    /// The current settings differ from the selected preset.
    pub fn is_modified(&self) -> bool {
        self.preset()
            .is_none_or(|p| p.profile != self.session.profile)
    }

    /// Whether [`save`](Self::save) can overwrite the selected preset.
    pub fn can_overwrite(&self) -> bool {
        self.preset().is_some_and(Preset::is_user) && self.is_modified()
    }

    pub fn select_preset(&mut self, id: &str) {
        if let Some(preset) = self.library.get(id) {
            self.session.profile = preset.profile.clone();
            self.session.preset_id = Some(id.into());
            self.selected_band = None;
        }
    }

    /// Switches between presets for games as one undo step. Returns how the sound
    /// has changed because of that.
    pub fn follow_games(&mut self, running: &[String], now: f64) -> Option<GameSwitch> {
        let current = self.snapshot();
        let is_modified = self.is_modified();
        let library = &self.library;
        let exists = |id: &str| library.get(id).is_some();
        let games = &mut self.session.games;
        let state = (&current, is_modified);
        let switch = games.follow(running, state, exists, &mut self.game_seen, now)?;
        self.commit();
        let switched = match switch {
            Switch::Preset(id) => {
                self.select_preset(&id);
                GameSwitch::Started
            }
            Switch::Back { to, was_preset } => {
                self.session.profile = to.profile.sanitized();
                self.session.preset_id = to.preset_id;
                self.selected_band = None;
                if let Some(preset) = self.preset().filter(|_| was_preset) {
                    self.session.profile = preset.profile.clone();
                }
                GameSwitch::Ended {
                    lost_edits: is_modified,
                }
            }
        };
        self.commit();
        (self.snapshot() != current).then_some(switched)
    }

    /// The sound without the game that is running, if it is the game's.
    fn before_game(&self) -> Option<Snapshot> {
        let session = &self.session;
        let (before, was_preset) = session.games.before(session.preset_id.as_ref())?;
        let mut before = before.clone();
        // It may have been saved anew during the game.
        let preset = before.preset_id.as_ref().filter(|_| was_preset);
        if let Some(preset) = preset.and_then(|id| self.library.get(id)) {
            before.profile.clone_from(&preset.profile);
        }
        Some(before)
    }

    /// Brings the sound of the output in use into the session. Returns whether it is
    /// different from before.
    pub fn follow_output(&mut self, device: &Device, present: &[Device]) -> bool {
        let outputs = &mut self.session.outputs;
        outputs.recognise(present);
        if !outputs.is_other(device) {
            return false;
        }
        let before = self.session.profile.clone();
        // A game keeps its sound, only what comes after it is another one.
        let game = self.before_game();
        let in_game = game.is_some();
        let current = game.unwrap_or_else(|| self.snapshot());
        let next = self.session.outputs.switch(device, current);
        let preset = next.preset_id.as_ref();
        let preset = preset.and_then(|id| self.library.get(id));
        let was_preset = preset.is_some_and(|p| p.profile == next.profile);
        if in_game {
            self.session.games.set_before(&next, was_preset);
        } else {
            self.session.games.leave_sound();
            self.session.profile = next.profile;
            self.session.preset_id = next.preset_id;
            self.selected_band = None;
        }
        // Undoing would bring back the sound of the other output.
        self.undo.retain(|step| matches!(step, Step::Deleted(..)));
        self.redo.clear();
        self.committed = self.snapshot();
        self.revision += 1;
        self.session.profile != before
    }

    /// Whether this output, which is in use, has a sound of its own. It starts with
    /// the current one, or with the one from the last time.
    pub fn set_own_sound(&mut self, device: &Device, present: &[Device], on: bool) -> bool {
        let sound = self.before_game().unwrap_or_else(|| self.snapshot());
        self.session.outputs.set_own(device, on, &sound);
        self.follow_output(device, present)
    }

    pub fn save(&mut self) -> std::io::Result<()> {
        let old = self.preset().map(|p| p.profile.clone());
        if let Some(id) = self.session.preset_id.clone()
            && self.library.overwrite(&id, self.session.profile.clone())
        {
            if let (Some(old), Some(new)) = (old, self.library.get(&id).map(|p| &p.profile)) {
                self.session.outputs.update_preset(&id, &old, new);
            }
            self.save_library()?;
        }
        Ok(())
    }

    /// Suggested name for a new preset based on the current one.
    pub fn suggested_name(&self) -> String {
        let base = match self.preset() {
            Some(p) if p.category == Category::User => p.name.clone(),
            Some(p) if p.id != NEUTRAL => tr!("내 {}", "My {}", p.name),
            _ => tr("내 프리셋", "My preset").into(),
        };
        self.library.unique_name(&base, None)
    }

    #[cfg(test)]
    pub fn save_as(&mut self, name: &str) -> std::io::Result<()> {
        self.add_preset(name, self.session.profile.clone()).1
    }

    /// Stores a new preset without selecting it. Returns its id, which is valid even
    /// if the file could not be written yet. `is_from_before` tells that the sound is one
    /// from before the game, which then returns to the preset.
    pub fn store_preset(
        &mut self,
        name: &str,
        profile: Profile,
        is_from_before: bool,
    ) -> (String, std::io::Result<()>) {
        let id = self.library.add(name, profile.clone());
        if is_from_before && self.before_game().is_some_and(|b| b.profile == profile) {
            let preset_id = Some(id.clone());
            let before = Snapshot { profile, preset_id };
            self.session.games.set_before(&before, true);
        }
        (id, self.save_library())
    }

    /// Stores a new preset and selects it. Returns its id like the others.
    pub fn add_preset(&mut self, name: &str, profile: Profile) -> (String, std::io::Result<()>) {
        let id = self.library.add(name, profile);
        self.select_preset(&id);
        (id, self.save_library())
    }

    pub fn duplicate_preset(&mut self, id: &str) -> std::io::Result<()> {
        match self.library.get(id).cloned() {
            Some(preset) => self.add_preset(&preset.name, preset.profile).1,
            None => Ok(()),
        }
    }

    pub fn rename_preset(&mut self, id: &str, name: &str) -> std::io::Result<()> {
        self.library.rename(id, name);
        self.save_library()
    }

    /// Deletes a user preset as one undo step. The sound stays as it is.
    pub fn delete_preset(&mut self, id: &str) -> std::io::Result<()> {
        self.commit();
        if let Some((index, preset)) = self.library.remove(id) {
            self.push_undo(Step::Deleted(index, preset));
            self.save_library()?;
        }
        Ok(())
    }

    /// Brings back a deleted preset, no matter what happened since.
    pub fn restore_deleted(&mut self, id: &str) -> std::io::Result<()> {
        let is_it = |step: &Step| matches!(step, Step::Deleted(_, p) if p.id == id);
        if let Some(at) = self.undo.iter().rposition(is_it)
            && let Step::Deleted(index, preset) = self.undo.remove(at)
        {
            self.library.restore(index, preset);
            self.save_library()?;
        }
        Ok(())
    }

    // --- Bands -----------------------------------------------------------

    pub fn can_add_band(&self) -> bool {
        self.session.profile.bands.len() < MAX_BANDS
    }

    /// Adds a band next to its neighbours in frequency and selects it.
    pub fn add_band(&mut self, freq: f32, gain_db: f32) {
        if !self.can_add_band() {
            return;
        }
        let bands = &mut self.session.profile.bands;
        let index = bands
            .iter()
            .position(|b| b.freq > freq)
            .unwrap_or(bands.len());
        bands.insert(index, Band::peak(freq, gain_db, Band::DEFAULT_Q));
        self.selected_band = Some(index);
    }

    /// Adds a band in the widest gap between existing ones.
    pub fn add_band_in_gap(&mut self) {
        let mut freqs: Vec<f32> = self.session.profile.bands.iter().map(|b| b.freq).collect();
        freqs.extend([20.0, 20_000.0]);
        freqs.sort_by(f32::total_cmp);
        let widest = freqs
            .windows(2)
            .max_by(|a, b| (a[1] / a[0]).total_cmp(&(b[1] / b[0])))
            .map_or(1000.0, |w| (w[0] * w[1]).sqrt());
        self.add_band(widest.round(), 0.0);
    }

    pub fn remove_band(&mut self, index: usize) {
        if index < self.session.profile.bands.len() {
            self.session.profile.bands.remove(index);
            self.selected_band = None;
        }
    }

    pub fn set_kind(&mut self, index: usize, kind: FilterKind) {
        if let Some(band) = self.session.profile.bands.get_mut(index)
            && band.kind != kind
        {
            // Narrow peaks make resonant shelves and pass filters.
            let was_peak = matches!(band.kind, FilterKind::Peak | FilterKind::Notch);
            let is_peak = matches!(kind, FilterKind::Peak | FilterKind::Notch);
            if was_peak != is_peak {
                band.q = if is_peak {
                    Band::DEFAULT_Q
                } else {
                    Band::SHELF_Q
                };
            }
            band.kind = kind;
        }
    }

    pub fn reset_gains(&mut self) {
        for band in &mut self.session.profile.bands {
            band.gain_db = 0.0;
        }
    }

    // --- History ---------------------------------------------------------

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            profile: self.session.profile.clone(),
            preset_id: self.session.preset_id.clone(),
        }
    }

    /// Whether there are changes that [`commit`](Self::commit) would record.
    pub fn has_uncommitted(&self) -> bool {
        self.committed.profile != self.session.profile
            || self.committed.preset_id != self.session.preset_id
    }

    /// Ends an edit: everything since the last commit becomes one undo step.
    pub fn commit(&mut self) {
        if self.has_uncommitted() {
            let current = self.snapshot();
            let previous = std::mem::replace(&mut self.committed, current);
            self.push_undo(Step::Edit(previous));
        }
    }

    fn push_undo(&mut self, step: Step) {
        self.undo.push(step);
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.revision += 1;
    }

    /// Identifies the current state in the history, or nothing in the middle of an
    /// edit.
    pub fn revision(&self) -> Option<u64> {
        (!self.has_uncommitted()).then_some(self.revision)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || self.has_uncommitted()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty() && !self.has_uncommitted()
    }

    pub fn undo(&mut self) -> std::io::Result<()> {
        self.commit();
        self.revision += 1;
        match self.undo.pop() {
            Some(Step::Edit(previous)) => {
                self.redo.push(Step::Edit(self.committed.clone()));
                self.restore(previous);
            }
            Some(Step::Deleted(index, preset)) => {
                self.redo.push(Step::Deleted(index, preset.clone()));
                self.library.restore(index, preset);
                self.save_library()?;
            }
            None => {}
        }
        Ok(())
    }

    pub fn redo(&mut self) -> std::io::Result<()> {
        self.commit();
        self.revision += 1;
        match self.redo.pop() {
            Some(Step::Edit(next)) => {
                self.undo.push(Step::Edit(self.committed.clone()));
                self.restore(next);
            }
            Some(Step::Deleted(index, preset)) => {
                self.library.remove(&preset.id);
                self.undo.push(Step::Deleted(index, preset));
                self.save_library()?;
            }
            None => {}
        }
        Ok(())
    }

    /// The preset may be gone, but undoing further can bring it back.
    fn restore(&mut self, snapshot: Snapshot) {
        self.session.profile = snapshot.profile.clone();
        self.session.preset_id = snapshot.preset_id.clone();
        self.committed = snapshot;
        let bands = self.session.profile.bands.len();
        self.selected_band = self.selected_band.filter(|i| *i < bands);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(name: &str) -> (Model, PathBuf) {
        let dir = std::env::temp_dir().join(format!("eq-gui-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (Model::load(&dir).0, dir)
    }

    #[test]
    fn edits_and_presets_can_be_undone() {
        let (mut m, _) = model("undo");
        m.session.profile.bands[3].gain_db = 1.0;
        m.session.profile.bands[3].gain_db = 4.0;
        m.commit();
        m.select_preset("factory.rock");
        m.commit();
        assert!(!m.is_modified());

        m.undo().unwrap();
        assert_eq!(m.session.profile.bands[3].gain_db, 4.0);
        assert_eq!(m.session.preset_id.as_deref(), Some("factory.flat"));
        assert!(m.is_modified());
        m.undo().unwrap();
        assert!(!m.is_modified());
        assert!(!m.can_undo());
        m.redo().unwrap();
        m.redo().unwrap();
        assert_eq!(m.session.preset_id.as_deref(), Some("factory.rock"));
        assert!(!m.can_redo());
    }

    #[test]
    fn save_overwrites_only_user_presets() {
        let (mut m, _) = model("save");
        m.session.profile.bands[0].gain_db = 5.0;
        assert!(!m.can_overwrite());
        assert_eq!(m.suggested_name(), "내 프리셋");
        m.save_as("내 프리셋").unwrap();
        assert!(!m.is_modified());
        m.session.profile.bands[0].gain_db = 6.0;
        assert!(m.can_overwrite());
        m.save().unwrap();
        assert!(!m.is_modified());
        let factory = m.library().get("factory.flat").unwrap();
        assert_eq!(factory.profile, Profile::flat());
    }

    #[test]
    fn deleting_the_current_preset_keeps_the_sound() {
        let (mut m, _) = model("delete");
        m.save_as("x").unwrap();
        m.commit();
        let id = m.session.preset_id.clone().unwrap();
        m.delete_preset(&id).unwrap();
        assert!(m.preset().is_none());
        assert!(m.is_modified());
        m.undo().unwrap();
        assert!(!m.is_modified());
        m.redo().unwrap();
        assert!(m.preset().is_none());
    }

    #[test]
    fn a_game_ends_after_a_restart_even_if_its_preset_is_gone() {
        let (mut m, dir) = model("game-gone");
        m.save_as("x").unwrap();
        let id = m.session.preset_id.clone().unwrap();
        m.session.games.list[0].preset.clone_from(&id);
        m.select_preset("factory.rock");
        let running = [m.session.games.list[0].program.clone()];
        m.follow_games(&running, 1.0).unwrap();
        m.save_session().unwrap();
        std::fs::remove_file(dir.join(PRESETS)).unwrap();

        let mut m = Model::load(&dir).0;
        assert!(m.preset().is_none());
        m.follow_games(&[], 1.0).unwrap();
        assert_eq!(m.session.preset_id.as_deref(), Some("factory.rock"));
    }

    #[test]
    fn deleted_presets_come_back_after_further_steps() {
        let (mut m, dir) = model("delete-more");
        m.save_as("x").unwrap();
        m.commit();
        let id = m.session.preset_id.clone().unwrap();
        m.delete_preset(&id).unwrap();
        m.select_preset("factory.rock");
        m.commit();
        m.undo().unwrap();
        m.undo().unwrap();
        assert_eq!(m.preset().unwrap().name, "x");

        m.delete_preset(&id).unwrap();
        m.select_preset("factory.rock");
        m.commit();
        m.restore_deleted(&id).unwrap();
        assert_eq!(m.session.preset_id.as_deref(), Some("factory.rock"));
        assert!(m.library().get(&id).is_some());
        assert!(Model::load(&dir).0.library().get(&id).is_some());
    }

    fn output(id: &str) -> Device {
        Device {
            id: id.into(),
            name: id.into(),
            is_default: true,
            has_apo: true,
        }
    }

    #[test]
    fn outputs_have_their_own_sound() {
        let (mut m, dir) = model("outputs");
        let (phones, speakers) = (output("phones"), output("speakers"));
        let all = [phones.clone(), speakers.clone()];
        assert!(!m.follow_output(&phones, &all));
        m.save_as("x").unwrap();
        m.commit();
        let id = m.session.preset_id.clone().unwrap();
        // Nothing changes at first.
        assert!(!m.set_own_sound(&speakers, &all, true));
        m.select_preset("factory.rock");
        m.commit();
        assert!(m.follow_output(&phones, &all));
        assert_eq!(m.session.preset_id.as_ref(), Some(&id));
        assert!(!m.can_undo());

        // The speakers use a preset that is changed on the headphones.
        m.follow_output(&speakers, &all);
        m.select_preset(&id);
        m.follow_output(&phones, &all);
        m.session.profile.bands[0].gain_db = 5.0;
        m.save().unwrap();
        m.save_session().unwrap();
        let (mut m, _) = Model::load(&dir);
        assert!(!m.follow_output(&speakers, &all));
        assert_eq!(m.session.profile.bands[0].gain_db, 5.0);
        assert!(!m.is_modified());
    }

    #[test]
    fn a_game_stays_when_the_output_changes() {
        let (mut m, _) = model("outputs-game");
        let (phones, speakers) = (output("phones"), output("speakers"));
        let all = [phones.clone(), speakers.clone()];
        m.set_own_sound(&speakers, &all, true);
        m.select_preset("factory.rock");
        m.follow_output(&phones, &all);

        let running = ["Overwatch.exe".to_string()];
        assert!(m.follow_games(&running, 1.0).is_some());
        assert!(!m.follow_output(&speakers, &all));
        assert_eq!(m.session.preset_id.as_deref(), Some("factory.fps"));
        assert!(!m.can_undo());
        // The headphones are back to normal.
        let sounds = m.session.outputs.sounds(&m.session.profile);
        assert_eq!(sounds.shared, Profile::flat());
        assert_eq!(sounds.own[0].1, m.session.profile);

        assert!(m.follow_games(&[], 9.0).is_some());
        assert_eq!(m.session.preset_id.as_deref(), Some("factory.rock"));
        m.follow_output(&phones, &all);
        assert_eq!(m.session.preset_id.as_deref(), Some(NEUTRAL));
    }

    #[test]
    fn a_preset_saved_during_a_game_stays_saved() {
        for change in 0..2 {
            let (mut m, _) = model("outputs-saved");
            let (phones, speakers) = (output("phones"), output("speakers"));
            let all = [phones.clone(), speakers.clone()];
            m.set_own_sound(&speakers, &all, true);
            m.follow_output(&phones, &all);
            m.save_as("x").unwrap();
            m.commit();
            m.session.games.list[0].preset = m.session.preset_id.clone().unwrap();
            m.follow_games(&["Overwatch.exe".into()], 1.0);
            m.session.profile.bands[0].gain_db = 5.0;
            m.save().unwrap();
            if change == 0 {
                m.set_own_sound(&phones, &all, true);
            } else {
                m.follow_output(&speakers, &all);
                m.follow_output(&phones, &all);
            }
            m.follow_games(&[], 9.0);
            assert_eq!(m.session.profile.bands[0].gain_db, 5.0);
            assert!(!m.is_modified());
        }
    }

    #[test]
    fn an_own_sound_with_the_preset_of_the_game_is_not_mixed_up() {
        let (mut m, _) = model("outputs-same");
        let (phones, speakers) = (output("phones"), output("speakers"));
        let all = [phones.clone(), speakers.clone()];
        m.set_own_sound(&speakers, &all, true);
        m.select_preset("factory.fps");
        m.follow_output(&phones, &all);
        m.follow_games(&["Overwatch.exe".into()], 1.0);
        m.select_preset("factory.rock");
        m.commit();
        m.follow_output(&speakers, &all);
        m.session.profile.bands[0].freq = 40.0;
        m.commit();
        m.follow_output(&phones, &all);
        assert_eq!(m.session.preset_id.as_deref(), Some("factory.rock"));
        m.follow_output(&speakers, &all);
        assert_eq!(m.follow_games(&[], 9.0), None);
        assert_eq!(m.session.profile.bands[0].freq, 40.0);
    }

    #[test]
    fn session_survives_a_restart() {
        let (mut m, dir) = model("restart");
        m.save_as("게임").unwrap();
        m.session.profile.bands[2].gain_db = -3.3;
        m.session.method = OutputMethod::Relay;
        m.session.relay_output = Some("id".into());
        m.save_session().unwrap();
        let (again, problems) = Model::load(&dir);
        assert!(problems.is_empty());
        assert_eq!(again.session, m.session);
        assert_eq!(again.preset().unwrap().name, "게임");
        assert!(!again.can_undo());
    }

    #[test]
    fn new_bands_are_sorted_in() {
        let (mut m, _) = model("bands");
        m.add_band(700.0, 3.0);
        assert_eq!(m.selected_band, Some(5));
        while m.can_add_band() {
            m.add_band_in_gap();
        }
        let bands = &m.session.profile.bands;
        assert_eq!(bands.len(), MAX_BANDS);
        assert!(bands.is_sorted_by(|a, b| a.freq <= b.freq));
    }

    #[test]
    fn redo_after_a_deletion_never_hits_a_newer_preset() {
        let (mut m, _) = model("ids");
        m.save_as("old").unwrap();
        m.commit();
        let old = m.session.preset_id.clone().unwrap();
        m.delete_preset(&old).unwrap();
        m.save_as("new").unwrap();
        m.commit();
        let new = m.session.preset_id.clone().unwrap();
        m.undo().unwrap();
        m.undo().unwrap();
        m.redo().unwrap();
        assert!(m.library().get(&old).is_none());
        assert_eq!(m.library().get(&new).unwrap().name, "new");
    }

    #[test]
    fn failed_saves_are_made_up_for() {
        let (mut m, dir) = model("retry");
        // A file in place of the directory makes every write fail.
        std::fs::write(&dir, "").unwrap();
        assert!(m.save_as("x").is_err());
        assert!(m.save_session().is_err());
        std::fs::remove_file(&dir).unwrap();
        m.save_session().unwrap();
        assert_eq!(
            Model::load(&dir)
                .0
                .library()
                .in_category(Category::User)
                .count(),
            1
        );
    }

    #[test]
    fn unwritable_presets_do_not_keep_the_session_from_being_saved() {
        let (mut m, dir) = model("half");
        // A directory with content cannot be replaced by a file.
        std::fs::create_dir_all(dir.join(PRESETS).join("x")).unwrap();
        assert!(m.save_as("x").is_err());
        m.session.enabled = false;
        assert!(m.save_session().is_err());
        assert!(!Model::load(&dir).0.session.enabled);
    }

    #[test]
    fn sessions_of_the_first_version_can_be_read() {
        let (_, dir) = model("old");
        std::fs::create_dir_all(&dir).unwrap();
        let old = r#"{"method":"unset","enabled":false}"#;
        std::fs::write(dir.join(SESSION), old).unwrap();
        let (m, problems) = Model::load(&dir);
        assert!(problems.is_empty());
        assert_eq!(m.session.method, OutputMethod::Apo);
        assert!(!m.session.enabled);
    }

    #[test]
    fn unreadable_files_are_not_overwritten() {
        let (mut m, dir) = model("unread");
        m.session.preset_id = Some("user.7".into());
        m.save_session().unwrap();
        // Reading a directory fails like reading a locked file.
        std::fs::create_dir_all(dir.join(PRESETS)).unwrap();
        let (mut m, problems) = Model::load(&dir);
        assert_eq!(problems.len(), 1);
        // Its preset is only missing for now.
        assert_eq!(m.session.preset_id.as_deref(), Some("user.7"));
        m.save_as("x").unwrap();
        assert_eq!(m.session.preset_id.as_deref(), Some("user.8"));
        assert!(dir.join("presets.backup1.json").is_dir());
        assert!(dir.join(PRESETS).is_file());
    }
}
