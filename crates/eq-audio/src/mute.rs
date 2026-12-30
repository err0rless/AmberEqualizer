//! Mutes the microphone for all programs, also with a key that works everywhere.
//!
//! The key is an ordinary hot key of Windows. Nothing here watches the keyboard.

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
    UnregisterHotKey, VK_F8, VK_F9, VK_F10, VK_F13, VK_M, VK_PAUSE, VK_SCROLL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer, WM_APP, WM_HOTKEY,
    WM_QUIT, WM_TIMER,
};
use windows::core::Result;

use crate::sync::{Task, lock};
use crate::wasapi::{Com, Enumerator};
use crate::{MuteKey, MuteSettings, MuteStatus, play};

const TOGGLE: u32 = WM_APP;
/// There are new settings.
const CHANGED: u32 = WM_APP + 1;
/// Time between two looks at what others have changed.
const LOOK_MS: u32 = 500;

/// The microphone stays muted after this is gone, like after a click in Windows.
pub struct MuteSwitch {
    thread: Option<JoinHandle<()>>,
    /// For messages.
    id: u32,
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    settings: Mutex<MuteSettings>,
    status: Mutex<MuteStatus>,
}

impl MuteSwitch {
    /// The sounds tell that the key has muted the microphone, and that it is on again.
    pub fn start(sounds: [Arc<Vec<f32>>; 2]) -> io::Result<Self> {
        let shared = Arc::<Shared>::default();
        let (ready, id) = mpsc::channel();
        let thread = thread::Builder::new().name("eq-mute".into()).spawn({
            let shared = shared.clone();
            move || run(&shared, sounds, &ready)
        })?;
        let id = id.recv().map_err(io::Error::other)?;
        Ok(Self {
            thread: Some(thread),
            id,
            shared,
        })
    }

    pub fn set(&mut self, settings: MuteSettings) {
        *lock(&self.shared.settings) = settings;
        self.post(CHANGED);
    }

    pub fn toggle(&mut self) {
        self.post(TOGGLE);
    }

    pub fn status(&self) -> MuteStatus {
        lock(&self.shared.status).clone()
    }

    fn post(&self, message: u32) {
        // SAFETY: plain call, a thread that is gone is an error.
        let _ = unsafe { PostThreadMessageW(self.id, message, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for MuteSwitch {
    fn drop(&mut self) {
        self.post(WM_QUIT);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(shared: &Shared, sounds: [Arc<Vec<f32>>; 2], ready: &mpsc::Sender<u32>) {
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
        sounds,
        settings: MuteSettings::default(),
        registered: 0,
        volume: None,
        sound: None,
    };
    // SAFETY: the message is valid during the call.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        match message.message {
            WM_HOTKEY => worker.toggle(true),
            TOGGLE => worker.toggle(false),
            CHANGED => worker.load(),
            WM_TIMER => worker.look(),
            _ => {}
        }
    }
    worker.release_key();
}

struct Worker<'a> {
    com: &'a Com,
    shared: &'a Shared,
    sounds: [Arc<Vec<f32>>; 2],
    settings: MuteSettings,
    /// Number of hot keys, their ids start at 0.
    registered: i32,
    volume: Option<IAudioEndpointVolume>,
    sound: Option<Task>,
}

impl Worker<'_> {
    fn load(&mut self) {
        let new = lock(&self.shared.settings).clone();
        let old = std::mem::replace(&mut self.settings, new);
        if old.key != self.settings.key {
            self.release_key();
            let is_taken = !self.register_key();
            lock(&self.shared.status).key_is_taken = is_taken;
        }
        if old.device != self.settings.device {
            self.volume = None;
        }
        self.look();
    }

    /// Returns whether the key works, or is not wanted.
    fn register_key(&mut self) -> bool {
        let Some(key) = self.settings.key else {
            return true;
        };
        let (code, combinations) = combinations(key);
        for (i, modifiers) in combinations.iter().enumerate() {
            let id = self.registered;
            // SAFETY: plain call, the messages go to this thread.
            let result =
                unsafe { RegisterHotKey(None, id, *modifiers | MOD_NOREPEAT, u32::from(code)) };
            match result {
                Ok(()) => self.registered += 1,
                Err(_) if i == 0 => return false,
                // The others only help in games.
                Err(_) => {}
            }
        }
        true
    }

    fn release_key(&mut self) {
        for id in 0..std::mem::take(&mut self.registered) {
            // SAFETY: plain call, this thread has registered it.
            let _ = unsafe { UnregisterHotKey(None, id) };
        }
    }

    fn toggle(&mut self, by_key: bool) {
        // The first try may use a device that Windows has set up anew.
        let result = self.switch().or_else(|_| {
            self.volume = None;
            self.switch()
        });
        self.look();
        if let (Ok(is_muted), true) = (result, by_key && self.settings.sound) {
            let sound = self.sounds[usize::from(!is_muted)].clone();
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
            let device = self.settings.device.as_deref().unwrap_or_default();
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
fn combinations(key: MuteKey) -> (u16, Vec<HOT_KEY_MODIFIERS>) {
    const NONE: HOT_KEY_MODIFIERS = HOT_KEY_MODIFIERS(0);
    let (code, modifiers) = match key {
        MuteKey::Pause => (VK_PAUSE, vec![NONE, MOD_SHIFT, MOD_ALT]),
        MuteKey::ScrollLock => (VK_SCROLL, vec![NONE, MOD_SHIFT, MOD_ALT, MOD_CONTROL]),
        MuteKey::F13 => (VK_F13, vec![NONE, MOD_SHIFT, MOD_ALT, MOD_CONTROL]),
        MuteKey::F8 => (VK_F8, vec![NONE]),
        MuteKey::F9 => (VK_F9, vec![NONE]),
        MuteKey::F10 => (VK_F10, vec![NONE]),
        MuteKey::CtrlAltM => (VK_M, vec![MOD_CONTROL | MOD_ALT]),
    };
    (code.0, modifiers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::eCapture;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, keybd_event,
    };

    fn wait(switch: &MuteSwitch, what: &str, done: impl Fn(&MuteStatus) -> bool) {
        let start = Instant::now();
        while !done(&switch.status()) {
            assert!(start.elapsed() < Duration::from_secs(3), "{what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Uses F13, which keyboards do not have, and no microphone.
    #[test]
    fn a_key_belongs_to_one_program_until_it_is_released() {
        let start = || MuteSwitch::start([Arc::default(), Arc::default()]).unwrap();
        let with = |key| MuteSettings {
            key,
            ..Default::default()
        };
        let (mut first, mut second) = (start(), start());
        first.set(with(Some(MuteKey::F13)));
        thread::sleep(Duration::from_millis(200));
        assert!(!first.status().key_is_taken);
        second.set(with(Some(MuteKey::F13)));
        wait(&second, "taken", |s| s.key_is_taken);
        second.set(with(None));
        wait(&second, "not wanted", |s| !s.key_is_taken);
        drop(first);
        second.set(with(Some(MuteKey::F13)));
        thread::sleep(Duration::from_millis(200));
        assert!(!second.status().key_is_taken);
        assert!(!second.status().is_muted);
    }

    /// As if the user had pressed F13, which goes to no other program.
    fn press() {
        for flags in [KEYBD_EVENT_FLAGS(0), KEYEVENTF_KEYUP] {
            // SAFETY: plain call.
            unsafe { keybd_event(VK_F13.0 as u8, 0, flags, 0) };
        }
    }

    /// Mutes the default microphone for a moment and brings back how it was.
    #[test]
    #[ignore = "mutes the microphone"]
    fn the_microphone_is_muted_and_back() {
        let com = Com::init().unwrap();
        let devices = Enumerator::new(&com).unwrap().devices(eCapture).unwrap();
        let device = devices.into_iter().find(|d| d.is_default).unwrap();
        let mut switch = MuteSwitch::start([Arc::default(), Arc::default()]).unwrap();
        switch.set(MuteSettings {
            device: Some(device.id),
            ..Default::default()
        });
        thread::sleep(Duration::from_millis(300));
        let before = switch.status().is_muted;
        switch.toggle();
        wait(&switch, "changed", |s| s.is_muted != before);
        switch.toggle();
        wait(&switch, "back", |s| s.is_muted == before);
        let settings = lock(&switch.shared.settings).clone();
        switch.set(MuteSettings {
            key: Some(MuteKey::F13),
            ..settings
        });
        thread::sleep(Duration::from_millis(300));
        assert!(!switch.status().key_is_taken);
        press();
        wait(&switch, "changed by the key", |s| s.is_muted != before);
        press();
        wait(&switch, "back by the key", |s| s.is_muted == before);
    }
}
