//! Keys that work in all programs, and the sounds they make.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use eq_audio::{HotKey, KeySettings, KeyStatus, RATE, Shortcut};
use eq_core::tr;

use super::*;
use crate::backend::Job;
use crate::lock;
use crate::sounds::{self, Clip, LONGEST, MuteSound};
use crate::ui::widgets::Icon;

#[derive(Default)]
pub(super) struct Keys {
    pub(super) status: KeyStatus,
    /// Whether the microphone will be muted, and since when that is so.
    expected: Option<(bool, Instant)>,
    /// What the backend knows.
    settings: Option<KeySettings>,
    mute_sound: Option<MuteSound>,
    /// Made by the user, for muting and for the end of it.
    own: [Option<Clip>; 2],
    recording: Option<Recording>,
    playing: Option<Playing>,
}

struct Recording {
    /// Which of the two.
    which: usize,
    job: Box<dyn Job>,
    audio: Arc<Mutex<Vec<f32>>>,
}

struct Playing {
    job: Box<dyn Job>,
    /// The one of the two that the user listens to.
    which: Option<usize>,
    next: Option<Clip>,
}

const ENOUGH: usize = (LONGEST * RATE as f32) as usize;

impl Keys {
    pub(super) fn load(dir: &Path) -> Self {
        Self {
            own: sounds::load(dir),
            ..Self::default()
        }
    }

    /// To be called when the backend was asked for it. Its thread needs a moment, and a
    /// hidden window is not drawn again soon. Nothing may flicker until then.
    pub(super) fn expect_mute(&mut self, is_muted: bool) {
        self.status.is_muted = is_muted;
        self.expected = Some((is_muted, Instant::now()));
    }

    fn set_status(&mut self, status: KeyStatus) {
        const PATIENCE: Duration = Duration::from_millis(300);
        self.status = status;
        self.expected = self.expected.filter(|(is_muted, since)| {
            self.status.is_muted != *is_muted && since.elapsed() < PATIENCE
        });
        if let Some((is_muted, _)) = self.expected {
            self.status.is_muted = is_muted;
        }
    }

    pub(super) fn has_own(&self) -> [bool; 2] {
        [0, 1].map(|i| self.own[i].is_some())
    }

    /// Which sound is being recorded, and the finished part.
    pub(super) fn recording(&self) -> Option<(usize, f32)> {
        let recording = self.recording.as_ref()?;
        let done = lock(&recording.audio).len() as f32 / ENOUGH as f32;
        Some((recording.which, done))
    }

    pub(super) fn playing(&self) -> Option<usize> {
        self.playing.as_ref().and_then(|p| p.which)
    }

    pub(super) fn stop(&mut self) {
        self.recording = None;
        self.playing = None;
    }

    /// Where the user has made none, there is one of ours.
    fn sounds(&self, sound: MuteSound) -> Option<eq_audio::MuteSounds> {
        let mut sounds = sounds::of_mute(sound)?;
        if sound == MuteSound::Own {
            for (sound, own) in sounds.iter_mut().zip(&self.own) {
                if let Some(own) = own {
                    sound.clone_from(own);
                }
            }
        }
        Some(sounds)
    }
}

impl App {
    /// Tells the backend about new settings, and does what the keys ask for.
    pub(super) fn update_keys(&mut self, ctx: &Context) {
        let settings = KeySettings {
            microphone: self.microphone().map(|d| d.id.clone()),
            keys: self.model.session.keys(),
        };
        if self.keys.settings.as_ref() != Some(&settings) {
            self.backend.set_keys(settings.clone());
            self.keys.settings = Some(settings);
        }
        let sound = self.model.session.microphone.mute_signal;
        if self.keys.mute_sound != Some(sound) {
            self.backend.set_mute_sounds(self.keys.sounds(sound));
            self.keys.mute_sound = Some(sound);
        }
        let status = self.backend.key_status();
        self.keys.set_status(status);
        while let Some(shortcut) = self.backend.pressed_key() {
            self.use_shortcut(ctx, shortcut);
        }
        self.update_sounds(ctx);
    }

    fn use_shortcut(&mut self, ctx: &Context, shortcut: Shortcut) {
        let session = &mut self.model.session;
        let on = match shortcut {
            // It works without the app.
            Shortcut::Mute => return,
            Shortcut::Noise => {
                session.microphone.enabled ^= true;
                session.microphone.enabled
            }
            Shortcut::Equalizer => {
                session.enabled ^= true;
                session.enabled
            }
            Shortcut::Output => {
                if !self.next_output(ctx) {
                    return;
                }
                true
            }
        };
        if self.model.session.shortcuts.sound {
            // Nobody can do anything about a failure while playing.
            let _ = self.start_sound(sounds::of_switch(on), None, None);
        }
    }

    /// Goes on to the next output that the user wants to switch between. Returns whether
    /// there is one.
    fn next_output(&mut self, ctx: &Context) -> bool {
        let session = &self.model.session;
        let is_relay = session.method == OutputMethod::Relay;
        // Windows may not have reported the last change yet.
        let chosen = self.chosen_output.as_ref().filter(|_| !is_relay);
        let chosen = chosen.map(|(id, _)| id.clone());
        let current = chosen.or_else(|| self.output().map(|d| d.id.clone()));
        // Relaying takes the sound from the default output, so it can't play there.
        let fits = |d: &&Device| !(is_relay && d.is_default) && session.shortcuts.has(d);
        let devices: Vec<&Device> = self.devices.iter().filter(fits).collect();
        let position = devices.iter().position(|d| Some(&d.id) == current.as_ref());
        let next = position.map_or(0, |i| (i + 1) % devices.len());
        let Some(next) = devices
            .get(next)
            .filter(|d| Some(&d.id) != current.as_ref())
        else {
            return false;
        };
        let (id, name) = (next.id.clone(), next.name.clone());
        self.use_output(ctx, id.clone());
        if !is_relay && self.chosen_output.as_ref().is_none_or(|(c, _)| *c != id) {
            return false;
        }
        // Later it would be no news any more.
        if self.visible {
            let detail = tr("출력 장치를 바꿨습니다", "Now the output");
            self.notify(ctx, Toast::new(Icon::Output, name).detail(detail));
        }
        true
    }

    fn start_sound(
        &mut self,
        clip: Clip,
        which: Option<usize>,
        next: Option<Clip>,
    ) -> io::Result<()> {
        self.keys.playing = None;
        let job = self.backend.play(clip)?;
        self.keys.playing = Some(Playing { job, which, next });
        Ok(())
    }

    /// Lets the user hear both sounds, one after the other.
    pub(super) fn try_mute_sounds(&mut self, sound: MuteSound) -> io::Result<()> {
        self.keys.stop();
        match self.keys.sounds(sound) {
            Some([off, on]) => self.start_sound(off, None, Some(on)),
            None => Ok(()),
        }
    }

    pub(super) fn play_mute_sound(&mut self, which: usize) -> io::Result<()> {
        self.keys.recording = None;
        let sounds = self.keys.sounds(self.model.session.microphone.mute_signal);
        match sounds {
            Some(sounds) => self.start_sound(sounds[which].clone(), Some(which), None),
            None => Ok(()),
        }
    }

    pub(super) fn record_mute_sound(&mut self, which: usize) -> io::Result<()> {
        self.mic.test.stop();
        self.keys.stop();
        let device = self.microphone().map(|d| d.id.clone()).unwrap_or_default();
        let audio = Arc::new(Mutex::new(Vec::with_capacity(ENOUGH)));
        let sink = audio.clone();
        let job = self.backend.record(
            &device,
            Box::new(move |samples| {
                let mut audio = lock(&sink);
                let missing = ENOUGH - audio.len();
                audio.extend_from_slice(&samples[..samples.len().min(missing)]);
                audio.len() < ENOUGH
            }),
        )?;
        self.keys.recording = Some(Recording { which, job, audio });
        Ok(())
    }

    /// Ends the recording early and uses what there is.
    pub(super) fn finish_recording(&mut self, ctx: &Context) {
        if let Some(Recording { which, job, audio }) = self.keys.recording.take() {
            // The microphone is free again, and nobody writes any more.
            drop(job);
            let audio = std::mem::take(&mut *lock(&audio));
            self.keep_sound(ctx, which, &audio);
        }
    }

    pub(super) fn pick_mute_sound(&mut self, ctx: &Context, which: usize) {
        self.keys.stop();
        let Some(path) = self.backend.pick_sound() else {
            return;
        };
        match self.backend.read_sound(&path) {
            Ok(audio) => self.keep_sound(ctx, which, &audio),
            Err(problem) => self.notify(ctx, Toast::problem(problem)),
        }
    }

    fn keep_sound(&mut self, ctx: &Context, which: usize, audio: &[f32]) {
        let Some(clip) = sounds::prepared(audio) else {
            let title = tr("소리가 들리지 않습니다", "There is nothing to hear");
            let detail = tr(
                "마이크가 음소거되어 있지 않은지 확인하세요",
                "Check that your microphone isn't muted",
            );
            return self.notify(ctx, Toast::problem(title).detail(detail));
        };
        let result = sounds::save(self.model.dir(), which, &clip);
        let what = tr("소리를 저장하지 못했습니다", "Couldn't save the sound");
        self.report(ctx, what, result);
        self.keys.own[which] = Some(Arc::new(clip));
        // The backend has the one from before.
        self.keys.mute_sound = None;
        let result = self.play_mute_sound(which);
        self.report(ctx, tr("재생하지 못했습니다", "Couldn't play it"), result);
    }

    fn update_sounds(&mut self, ctx: &Context) {
        if let Some(playing) = self.keys.playing.take_if(|p| p.job.is_finished())
            && playing.job.finish().is_ok()
            && let Some(next) = playing.next
        {
            let _ = self.start_sound(next, None, None);
        }
        let recording = self.keys.recording.take_if(|r| r.job.is_finished());
        if let Some(Recording { which, job, audio }) = recording {
            match job.finish() {
                Ok(()) => {
                    let audio = std::mem::take(&mut *lock(&audio));
                    self.keep_sound(ctx, which, &audio);
                }
                Err(problem) => self.notify(ctx, Toast::problem(problem)),
            }
        }
    }

    /// Gives a key to a shortcut, and says where it was before.
    pub(super) fn set_key(&mut self, ctx: &Context, shortcut: Shortcut, key: Option<HotKey>) {
        let before = self.model.session.set_key(shortcut, key);
        if let (Some(before), Some(key)) = (before, key) {
            let (key, before) = (key.name(), crate::ui::shortcuts::name(before));
            let title = tr!("{key} 키를 옮겼습니다", "Moved the {key} key");
            let detail = tr!(
                "'{before}'에는 이제 단축키가 없습니다",
                "'{before}' has no shortcut now"
            );
            self.notify(ctx, Toast::done(title).detail(detail));
        }
    }
}
