//! Keys that work in all programs, and the one that mutes the microphone.
//!
//! They are ordinary hot keys of Windows. Nothing here watches the keyboard.

use std::io;
use std::ptr;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    UnregisterHotKey, VK_E, VK_F8, VK_F9, VK_F10, VK_F13, VK_F14, VK_F15, VK_F16, VK_M, VK_N, VK_O,
    VK_PAUSE, VK_SCROLL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer, WM_APP, WM_HOTKEY,
    WM_QUIT, WM_TIMER,
};
use windows::core::Result;

use crate::sync::{Task, lock};
use crate::wasapi::{Com, Enumerator};
use crate::{HotKey, KeySettings, KeyStatus, MuteSounds, Shortcut, play};

const TOGGLE: u32 = WM_APP;
/// There are new settings.
const CHANGED: u32 = WM_APP + 1;
/// Time between two looks at what others have changed.
const LOOK_MS: u32 = 500;

/// The microphone stays muted after this is gone, like after a click in Windows.
pub struct HotKeys {
    thread: Option<JoinHandle<()>>,
    /// For messages.
    id: u32,
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    settings: Mutex<KeySettings>,
    sounds: Mutex<Option<MuteSounds>>,
    status: Mutex<KeyStatus>,
}

impl HotKeys {
    /// `pressed` hears about all keys but the one for muting, on another thread.
    pub fn start(pressed: impl Fn(Shortcut) + Send + 'static) -> io::Result<Self> {
        let shared = Arc::<Shared>::default();
        let (ready, id) = mpsc::channel();
        let thread = thread::Builder::new().name("eq-keys".into()).spawn({
            let shared = shared.clone();
            move || run(&shared, &pressed, &ready)
        })?;
        let id = id.recv().map_err(io::Error::other)?;
        Ok(Self {
            thread: Some(thread),
            id,
            shared,
        })
    }

    pub fn set(&mut self, settings: KeySettings) {
        *lock(&self.shared.settings) = settings;
        self.post(CHANGED);
    }

    pub fn set_mute_sounds(&mut self, sounds: Option<MuteSounds>) {
        *lock(&self.shared.sounds) = sounds;
    }

    /// Mutes the microphone, or stops that.
    pub fn toggle_mute(&mut self) {
        self.post(TOGGLE);
    }

    pub fn status(&self) -> KeyStatus {
        lock(&self.shared.status).clone()
    }

    fn post(&self, message: u32) {
        // SAFETY: plain call, a thread that is gone is an error.
        let _ = unsafe { PostThreadMessageW(self.id, message, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for HotKeys {
    fn drop(&mut self) {
        self.post(WM_QUIT);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(shared: &Shared, pressed: &dyn Fn(Shortcut), ready: &mpsc::Sender<u32>) {
    let com = Com::init();
    let mut message = MSG::default();
    // SAFETY: plain calls. The first one makes the queue, before anyone posts to it.
    unsafe {
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        SetTimer(None, 0, LOOK_MS, None);
        let _ = ready.send(GetCurrentThreadId());
    }
    let Ok(com) = com else { return };
    let mut worker = Worker {
        com: &com,
        shared,
        settings: KeySettings::default(),
        registered: Vec::new(),
        volume: None,
        sound: None,
    };
    // SAFETY: the message is valid during the call.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        match message.message {
            WM_HOTKEY => match worker.registered.get(message.wParam.0) {
                Some(Shortcut::Mute) => worker.toggle(true),
                Some(&shortcut) => pressed(shortcut),
                // Pressed just before the keys have changed.
                None => {}
            },
            TOGGLE => worker.toggle(false),
            CHANGED => worker.load(),
            WM_TIMER => worker.look(),
            _ => {}
        }
    }
    worker.release_keys();
}

struct Worker<'a> {
    com: &'a Com,
    shared: &'a Shared,
    settings: KeySettings,
    /// What each hot key does. Their ids are the positions here.
    registered: Vec<Shortcut>,
    volume: Option<IAudioEndpointVolume>,
    sound: Option<Task>,
}

impl Worker<'_> {
    fn load(&mut self) {
        let new = lock(&self.shared.settings).clone();
        let old = std::mem::replace(&mut self.settings, new);
        if old.keys != self.settings.keys {
            // All of them first, as one shortcut may get the key of another.
            self.release_keys();
            let keys = Shortcut::ALL.into_iter().zip(self.settings.keys);
            let wanted = keys.filter_map(|(shortcut, key)| Some((shortcut, key?)));
            let taken = wanted.filter(|&(shortcut, key)| !self.register(shortcut, key));
            let taken = taken.map(|(shortcut, _)| shortcut).collect();
            lock(&self.shared.status).taken = taken;
        }
        if old.microphone != self.settings.microphone {
            self.volume = None;
        }
        self.look();
    }

    /// Returns whether the key works.
    fn register(&mut self, shortcut: Shortcut, key: HotKey) -> bool {
        let (code, combinations) = combinations(key);
        for (i, modifiers) in combinations.iter().enumerate() {
            let id = self.registered.len() as i32;
            // SAFETY: plain call, the messages go to this thread.
            let result =
                unsafe { RegisterHotKey(None, id, *modifiers | MOD_NOREPEAT, u32::from(code)) };
            match result {
                Ok(()) => self.registered.push(shortcut),
                Err(_) if i == 0 => return false,
                // The others only help in games.
                Err(_) => {}
            }
        }
        true
    }

    fn release_keys(&mut self) {
        for (id, _) in std::mem::take(&mut self.registered).iter().enumerate() {
            // SAFETY: plain call, this thread has registered it.
            let _ = unsafe { UnregisterHotKey(None, id as i32) };
        }
    }

    fn toggle(&mut self, by_key: bool) {
        // The first try may use a device that Windows has set up anew.
        let result = self.switch().or_else(|_| {
            self.volume = None;
            self.switch()
        });
        self.look();
        let sounds = lock(&self.shared.sounds).clone().filter(|_| by_key);
        if let (Ok(is_muted), Some([off, on])) = (result, sounds) {
            let sound = if is_muted { off } else { on };
            let old = std::mem::replace(&mut self.sound, play(sound).ok());
            old.into_iter().for_each(Task::abandon);
        }
    }

    /// Returns whether it is muted now.
    fn switch(&mut self) -> Result<bool> {
        let volume = self.volume()?;
        // SAFETY: plain COM calls.
        unsafe {
            let is_muted = !volume.GetMute()?.as_bool();
            volume.SetMute(is_muted, ptr::null())?;
            Ok(is_muted)
        }
    }

    fn volume(&mut self) -> Result<&IAudioEndpointVolume> {
        if self.volume.is_none() {
            let device = self.settings.microphone.as_deref().unwrap_or_default();
            // SAFETY: plain COM call. Without a device the id is not valid.
            let volume = unsafe {
                let device = Enumerator::new(self.com)?.device(device)?;
                device.Activate(CLSCTX_ALL, None)?
            };
            self.volume = Some(volume);
        }
        Ok(self.volume.as_ref().expect("it was just set"))
    }

    /// Others can mute the microphone, too.
    fn look(&mut self) {
        // SAFETY: plain COM call.
        let is_muted = self.volume().and_then(|v| unsafe { v.GetMute() });
        if is_muted.is_err() {
            self.volume = None;
        }
        lock(&self.shared.status).is_muted = is_muted.is_ok_and(|muted| muted.as_bool());
    }
}

/// The code of a key and what may be held with it, the usual one first. Players hold
/// other keys all the time, so those that nobody combines work with them, too. Ctrl+Pause
/// is Break, which stops programs.
fn combinations(key: HotKey) -> (u16, Vec<HOT_KEY_MODIFIERS>) {
    const NONE: HOT_KEY_MODIFIERS = HOT_KEY_MODIFIERS(0);
    let (code, modifiers) = match key {
        HotKey::Pause => (VK_PAUSE, vec![NONE, MOD_SHIFT, MOD_ALT]),
        HotKey::ScrollLock => (VK_SCROLL, vec![NONE, MOD_SHIFT, MOD_ALT, MOD_CONTROL]),
        HotKey::F13 => (VK_F13, vec![NONE, MOD_SHIFT, MOD_ALT, MOD_CONTROL]),
        HotKey::F14 => (VK_F14, vec![NONE, MOD_SHIFT, MOD_ALT, MOD_CONTROL]),
        HotKey::F15 => (VK_F15, vec![NONE, MOD_SHIFT, MOD_ALT, MOD_CONTROL]),
        HotKey::F16 => (VK_F16, vec![NONE, MOD_SHIFT, MOD_ALT, MOD_CONTROL]),
        HotKey::F8 => (VK_F8, vec![NONE]),
        HotKey::F9 => (VK_F9, vec![NONE]),
        HotKey::F10 => (VK_F10, vec![NONE]),
        HotKey::CtrlAltM => (VK_M, vec![MOD_CONTROL | MOD_ALT]),
        HotKey::CtrlAltN => (VK_N, vec![MOD_CONTROL | MOD_ALT]),
        HotKey::CtrlAltE => (VK_E, vec![MOD_CONTROL | MOD_ALT]),
        HotKey::CtrlAltO => (VK_O, vec![MOD_CONTROL | MOD_ALT]),
    };
    (code.0, modifiers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::eCapture;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VIRTUAL_KEY, keybd_event,
    };

    fn wait(keys: &HotKeys, what: &str, done: impl Fn(&KeyStatus) -> bool) {
        let start = Instant::now();
        while !done(&keys.status()) {
            assert!(start.elapsed() < Duration::from_secs(3), "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn with(keys: [Option<HotKey>; 4]) -> KeySettings {
        KeySettings {
            keys,
            ..Default::default()
        }
    }

    /// Uses F16, which keyboards do not have, and no microphone.
    #[test]
    fn a_key_belongs_to_one_program_until_it_is_released() {
        let start = || HotKeys::start(|_| {}).unwrap();
        let mute = |key| with([key, None, None, None]);
        let (mut first, mut second) = (start(), start());
        first.set(mute(Some(HotKey::F16)));
        thread::sleep(Duration::from_millis(200));
        assert_eq!(first.status().taken, []);
        second.set(mute(Some(HotKey::F16)));
        wait(&second, "taken", |s| s.taken == [Shortcut::Mute]);
        second.set(mute(None));
        wait(&second, "not wanted", |s| s.taken.is_empty());
        drop(first);
        second.set(mute(Some(HotKey::F16)));
        thread::sleep(Duration::from_millis(200));
        assert_eq!(second.status(), KeyStatus::default());
    }

    /// As if the user had pressed it. These keys go to no other program.
    fn press(key: VIRTUAL_KEY) {
        for flags in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
            // SAFETY: plain call.
            unsafe { keybd_event(key.0 as u8, 0, flags, 0) };
        }
    }

    #[test]
    fn a_key_can_move_to_another_shortcut() {
        let (sender, pressed) = mpsc::channel();
        let mut keys = HotKeys::start(move |shortcut| {
            let _ = sender.send(shortcut);
        })
        .unwrap();
        let next = || pressed.recv_timeout(Duration::from_secs(3)).unwrap();
        keys.set(with([None, Some(HotKey::F14), None, Some(HotKey::F15)]));
        thread::sleep(Duration::from_millis(200));
        press(VK_F14);
        assert_eq!(next(), Shortcut::Noise);
        press(VK_F15);
        assert_eq!(next(), Shortcut::Output);
        keys.set(with([None, None, Some(HotKey::F14), Some(HotKey::F15)]));
        thread::sleep(Duration::from_millis(200));
        assert_eq!(keys.status().taken, []);
        press(VK_F14);
        assert_eq!(next(), Shortcut::Equalizer);
    }

    /// Mutes the default microphone for a moment and brings back how it was.
    #[test]
    #[ignore = "mutes the microphone"]
    fn the_microphone_is_muted_and_back() {
        let com = Com::init().unwrap();
        let devices = Enumerator::new(&com).unwrap().devices(eCapture).unwrap();
        let device = devices.into_iter().find(|d| d.is_default).unwrap();
        let mut keys = HotKeys::start(|_| {}).unwrap();
        keys.set(KeySettings {
            microphone: Some(device.id),
            keys: [Some(HotKey::F13), None, None, None],
        });
        thread::sleep(Duration::from_millis(300));
        let KeyStatus { is_muted, taken } = keys.status();
        assert_eq!(taken, []);
        keys.toggle_mute();
        wait(&keys, "changed", |s| s.is_muted != is_muted);
        keys.toggle_mute();
        wait(&keys, "back", |s| s.is_muted == is_muted);
        press(VK_F13);
        wait(&keys, "changed by the key", |s| s.is_muted != is_muted);
        press(VK_F13);
        wait(&keys, "back by the key", |s| s.is_muted == is_muted);
    }
}
