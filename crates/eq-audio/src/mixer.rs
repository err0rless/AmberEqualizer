//! Volumes of single programs, as in the volume mixer of Windows.

use std::path::PathBuf;
use std::ptr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2,
    IAudioSessionManager2, ISimpleAudioVolume, eCapture, eRender,
};
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::Com::{CLSCTX_ALL, CoTaskMemFree};
use windows::core::{HSTRING, Interface, PWSTR, Result};

use crate::programs::{Program, running, sessions};
use crate::sync::lock;
use crate::wasapi::{Com, Enumerator};
use crate::{Channel, Level, MixerStatus, Pace, SYSTEM_SOUNDS};

/// Time between two looks for new programs.
const REFRESH: Duration = Duration::from_secs(1);

enum Command {
    Pace(Pace),
    Set(String, Level),
}

/// Watches and changes the volumes. It only talks to the audio service of Windows
/// and never opens a program itself. Dropping it waits until all changes are done.
pub struct Mixer {
    commands: Option<Sender<Command>>,
    thread: Option<JoinHandle<()>>,
    shared: Arc<Mutex<Shared>>,
    pace: Pace,
    sent: u64,
}

#[derive(Default)]
struct Shared {
    status: MixerStatus,
    /// Number of changes that `status` contains.
    done: u64,
}

impl Mixer {
    pub fn start() -> std::io::Result<Self> {
        let own = std::env::current_exe().ok();
        let own = own.as_deref().and_then(|path| path.file_name());
        Self::with(own.unwrap_or_default().to_string_lossy().into())
    }

    /// `ignored` is the name of a program that is not shown. A name, because this
    /// app may also run for another user.
    fn with(ignored: String) -> std::io::Result<Self> {
        let (commands, received) = mpsc::channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let thread = thread::Builder::new().name("eq-mixer".into()).spawn({
            let shared = shared.clone();
            move || run(&received, &shared, &ignored)
        })?;
        Ok(Self {
            commands: Some(commands),
            thread: Some(thread),
            shared,
            pace: Pace::Off,
            sent: 0,
        })
    }

    pub fn status(&self) -> MixerStatus {
        let shared = lock(&self.shared);
        MixerStatus {
            is_settled: shared.status.is_settled && shared.done == self.sent,
            ..shared.status.clone()
        }
    }

    pub fn set_pace(&mut self, pace: Pace) {
        if self.pace != pace {
            self.pace = pace;
            // What was seen before a break says nothing about now.
            lock(&self.shared).status.is_settled = false;
            self.send(Command::Pace(pace));
        }
    }

    /// Changes the volume of the channel with this id.
    pub fn set(&mut self, id: &str, level: Level) {
        self.sent += 1;
        self.send(Command::Set(id.into(), level));
    }

    fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        self.commands = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(commands: &Receiver<Command>, shared: &Mutex<Shared>, ignored: &str) {
    let com = Com::init();
    let enumerator = com.as_ref().ok().and_then(|com| Enumerator::new(com).ok());
    let mut pace = Pace::Off;
    let mut found = Vec::new();
    let mut recording = Vec::new();
    let mut refreshed: Option<Instant> = None;
    let mut done = 0;
    loop {
        let first = match pace {
            Pace::Off => commands.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Pace::Slow => commands.recv_timeout(Duration::from_secs(2)),
            Pace::Fast => commands.recv_timeout(Duration::from_millis(33)),
        };
        if matches!(first, Err(RecvTimeoutError::Disconnected)) {
            return;
        }
        for command in first.into_iter().chain(commands.try_iter()) {
            match command {
                Command::Pace(new) => {
                    pace = new;
                    refreshed = None;
                }
                Command::Set(id, level) => {
                    done += 1;
                    if found.is_empty()
                        && let Some(enumerator) = &enumerator
                    {
                        found = find(enumerator, &running(), ignored);
                    }
                    let own = found.iter().filter(|s: &&Session| s.id == id);
                    own.for_each(|session| session.set(level));
                }
            }
        }
        if pace == Pace::Off {
            // Sessions keep parts of the audio service alive.
            found.clear();
            refreshed = None;
            lock(shared).done = done;
            continue;
        }
        if refreshed.is_none_or(|at| at.elapsed() >= REFRESH)
            && let Some(enumerator) = &enumerator
        {
            let programs = running();
            found = find(enumerator, &programs, ignored);
            recording = recorders(enumerator, &programs);
            refreshed = Some(Instant::now());
        }
        let status = MixerStatus {
            channels: channels(&found),
            recording: recording.clone(),
            is_settled: true,
        };
        *lock(shared) = Shared { status, done };
    }
}

/// What one program plays on one device.
struct Session {
    /// See [`Channel::id`].
    id: String,
    program: String,
    path: Option<PathBuf>,
    control: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
    meter: IAudioMeterInformation,
}

impl Session {
    fn set(&self, level: Level) {
        // SAFETY: plain COM calls. A session that has ended returns an error.
        unsafe {
            let volume = level.volume.clamp(0.0, 1.0);
            let _ = self.volume.SetMasterVolume(volume, ptr::null());
            let _ = self.volume.SetMute(level.muted, ptr::null());
        }
    }

    /// Level, peak and whether something plays, unless the session has ended.
    fn read(&self) -> Option<(Level, f32, bool)> {
        // SAFETY: plain COM calls.
        unsafe {
            let state = self.control.GetState().ok()?;
            if state == AudioSessionStateExpired {
                return None;
            }
            let level = Level {
                volume: self.volume.GetMasterVolume().ok()?,
                muted: self.volume.GetMute().ok()?.as_bool(),
            };
            let peak = self.meter.GetPeakValue().unwrap_or(0.0);
            Some((level, peak, state == AudioSessionStateActive))
        }
    }
}

/// One channel for each program and device, in the order of their names.
fn channels(sessions: &[Session]) -> Vec<Channel> {
    let mut channels: Vec<Channel> = Vec::new();
    for session in sessions {
        let Some((level, peak, is_active)) = session.read() else {
            continue;
        };
        // The volume of what plays counts, if they differ.
        match channels.iter_mut().find(|c| c.id == session.id) {
            Some(channel) => {
                if is_active && !channel.is_active {
                    channel.level = level;
                }
                channel.is_active |= is_active;
                channel.peak = channel.peak.max(peak);
            }
            None => channels.push(Channel {
                id: session.id.clone(),
                program: session.program.clone(),
                path: session.path.clone(),
                level,
                peak,
                is_active,
            }),
        }
    }
    channels.sort_by_key(|c| c.program.to_lowercase());
    channels
}

fn find(enumerator: &Enumerator, programs: &[Program], ignored: &str) -> Vec<Session> {
    let devices = enumerator.devices(eRender).unwrap_or_default();
    // A device may vanish at any time.
    let found = devices
        .iter()
        .filter_map(|d| on_device(enumerator, &d.id, programs, ignored).ok());
    found.flatten().collect()
}

fn on_device(
    enumerator: &Enumerator,
    device: &str,
    programs: &[Program],
    ignored: &str,
) -> Result<Vec<Session>> {
    let mut found = Vec::new();
    // SAFETY: plain COM calls, indices stay below `GetCount`.
    unsafe {
        let manager: IAudioSessionManager2 =
            enumerator.device(device)?.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        for i in 0..sessions.GetCount()? {
            let control: IAudioSessionControl2 = sessions.GetSession(i)?.cast()?;
            let (program, path) = if control.IsSystemSoundsSession() == S_OK {
                (SYSTEM_SOUNDS.to_string(), None)
            } else {
                let id = control.GetProcessId().unwrap_or(0);
                let program = programs.iter().find(|p| p.id == id && p.name != ignored);
                let Some(program) = program else {
                    continue;
                };
                let path = control.GetSessionIdentifier().ok().and_then(path_in);
                (program.name.clone(), path)
            };
            found.push(Session {
                // File names cannot contain the separator.
                id: format!("{program}|{device}"),
                program,
                path,
                volume: control.cast()?,
                meter: control.cast()?,
                control,
            });
        }
    }
    Ok(found)
}

/// Names of the programs that use a microphone.
fn recorders(enumerator: &Enumerator, programs: &[Program]) -> Vec<String> {
    let mut names = Vec::new();
    for device in enumerator.devices(eCapture).unwrap_or_default() {
        let ids = sessions(enumerator, &device.id, |s| s == AudioSessionStateActive);
        for id in ids.unwrap_or_default() {
            if let Some(program) = programs.iter().find(|p| p.id == id)
                && !names.contains(&program.name)
            {
                names.push(program.name.clone());
            }
        }
    }
    names
}

/// Finds the file of the program in the identifier of a session, which looks like
/// `{device}|\Device\HarddiskVolume3\Games\game.exe%b{guid}`. So the program does
/// not have to be asked. Takes over the string.
fn path_in(identifier: PWSTR) -> Option<PathBuf> {
    // SAFETY: the string is valid until it is freed here, nobody else has it.
    let text = unsafe {
        let text = identifier.to_string();
        CoTaskMemFree(Some(identifier.0.cast()));
        text.ok()?
    };
    let path = text.split_once('|')?.1.rsplit_once("%b")?.0;
    ('A'..='Z').find_map(|letter| {
        let drive = format!("{letter}:");
        let mut target = [0u16; 512];
        // SAFETY: plain call with a buffer of the given size.
        let length = unsafe { QueryDosDeviceW(&HSTRING::from(&drive), Some(&mut target)) };
        let target = &target[..length as usize];
        let end = target.iter().position(|c| *c == 0)?;
        let rest = path.strip_prefix(&String::from_utf16_lossy(&target[..end]))?;
        rest.starts_with('\\')
            .then(|| PathBuf::from(format!("{drive}{rest}")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only changes the volume of the test itself.
    #[test]
    #[ignore = "plays a quiet tone on the default output"]
    fn the_volume_of_a_program_can_be_changed() {
        let own = std::env::current_exe().unwrap();
        let name = own.file_name().unwrap().to_string_lossy().into_owned();
        let tone = (0..48_000 * 6).map(|i| (i as f32 * 0.06).sin() * 0.01);
        let playing = crate::play(Arc::new(tone.collect())).unwrap();
        let mut mixer = Mixer::with(String::new()).unwrap();
        mixer.set_pace(Pace::Fast);
        let wait = |mixer: &Mixer| {
            let start = Instant::now();
            loop {
                thread::sleep(Duration::from_millis(150));
                let status = mixer.status();
                let found = status.channels.iter().find(|c| c.program == name);
                if let Some(channel) = found.filter(|_| status.is_settled) {
                    return channel.clone();
                }
                assert!(start.elapsed() < Duration::from_secs(4), "{status:?}");
            }
        };
        let before = wait(&mixer);
        println!("{before:?}");
        assert!(before.is_active && before.peak > 0.0);
        let path = before.path.clone().unwrap();
        assert_eq!(path.canonicalize().unwrap(), own.canonicalize().unwrap());

        let changed = Level {
            volume: 0.25,
            muted: true,
        };
        mixer.set(&before.id, changed);
        assert!(!mixer.status().is_settled);
        assert_eq!(wait(&mixer).level, changed);
        // The peak is the one before the volume.
        let quieter = Level {
            muted: false,
            ..changed
        };
        mixer.set(&before.id, quieter);
        wait(&mixer);
        thread::sleep(Duration::from_millis(200));
        let peak = wait(&mixer).peak;
        assert!((peak / before.peak - 1.0).abs() < 0.2, "{peak}");
        // A change right before the end still happens.
        mixer.set_pace(Pace::Off);
        mixer.set(&before.id, before.level);
        drop(mixer);
        let mut mixer = Mixer::with(String::new()).unwrap();
        mixer.set_pace(Pace::Slow);
        assert_eq!(wait(&mixer).level, before.level);
        drop(playing);

        // The app does not show itself.
        let mut mixer = Mixer::start().unwrap();
        mixer.set_pace(Pace::Fast);
        thread::sleep(Duration::from_millis(400));
        let status = mixer.status();
        assert!(status.is_settled && status.channels.iter().all(|c| c.program != name));
    }
}
