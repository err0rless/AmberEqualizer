//! Volumes of single programs and of the default output, as in the volume mixer of Windows.

use std::path::PathBuf;
use std::ptr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2, ISimpleAudioVolume,
    eCapture,
};
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::core::{HSTRING, Interface, Result};

use crate::programs::{Program, running, sessions, uses};
use crate::sync::lock;
use crate::wasapi::{Com, Enumerator, take_string};
use crate::{Channel, Device, Level, Master, MixerStatus, Pace, SYSTEM_SOUNDS};

/// Time between two looks for new programs.
const REFRESH: Duration = Duration::from_secs(1);

enum Command {
    Pace(Pace),
    Set(String, Level),
    SetMaster(Level),
    LookAgain,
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

    /// Changes the volume of the default output.
    pub fn set_master(&mut self, level: Level) {
        self.sent += 1;
        self.send(Command::SetMaster(level));
    }

    /// Finds the default output again, as another one was chosen.
    pub fn look_again(&mut self) {
        self.sent += 1;
        self.send(Command::LookAgain);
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
    let Ok(com) = Com::init() else { return };
    let mut pace = Pace::Off;
    let mut seen = Seen::default();
    let mut refreshed: Option<Instant> = None;
    let mut is_known = false;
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
                    if seen.sessions.is_empty() {
                        seen = look(&com, ignored).unwrap_or_default();
                    }
                    let own = seen.sessions.iter().filter(|s| s.id == id);
                    own.for_each(|session| session.set(level));
                }
                Command::SetMaster(level) => {
                    done += 1;
                    if seen.output.is_none() {
                        seen = look(&com, ignored).unwrap_or_default();
                    }
                    if let Some(output) = &seen.output {
                        output.set(level);
                    }
                }
                Command::LookAgain => {
                    done += 1;
                    seen = Seen::default();
                    refreshed = None;
                }
            }
        }
        if pace == Pace::Off {
            // Sessions keep parts of the audio service alive.
            seen = Seen::default();
            refreshed = None;
            lock(shared).done = done;
            continue;
        }
        if refreshed.is_none_or(|at| at.elapsed() >= REFRESH) {
            let new = look(&com, ignored);
            is_known = new.is_ok();
            seen = new.unwrap_or_default();
            refreshed = Some(Instant::now());
        }
        let status = MixerStatus {
            channels: merge(seen.sessions.iter().filter_map(Session::read)),
            master: seen.output.as_ref().and_then(Output::read),
            recording: seen.recording.clone(),
            is_settled: is_known,
        };
        *lock(shared) = Shared { status, done };
    }
}

#[derive(Default)]
struct Seen {
    sessions: Vec<Session>,
    /// The default one.
    output: Option<Output>,
    /// Names of the programs that use a microphone.
    recording: Vec<String>,
}

fn look(com: &Com, ignored: &str) -> Result<Seen> {
    // A new one each time, the audio service may have been restarted.
    let enumerator = Enumerator::new(com)?;
    let programs = running();
    let mut found = Vec::new();
    let mut output = None;
    for device in enumerator.outputs()? {
        if device.is_default {
            output = Output::new(&enumerator, &device).ok();
        }
        // A device may vanish at any time.
        let controls = sessions(&enumerator, &device.id).unwrap_or_default();
        let sessions = controls
            .into_iter()
            .filter_map(|control| Session::new(control, &device.id, &programs, ignored));
        found.extend(sessions);
    }
    let mut recording: Vec<_> = uses(&enumerator, eCapture, &programs)?
        .into_iter()
        .map(|found| found.program)
        .collect();
    recording.sort();
    recording.dedup();
    Ok(Seen {
        sessions: found,
        output,
        recording,
    })
}

struct Output {
    name: String,
    volume: IAudioEndpointVolume,
}

impl Output {
    fn new(enumerator: &Enumerator, device: &Device) -> Result<Self> {
        // SAFETY: plain COM call.
        let volume = unsafe { enumerator.device(&device.id)?.Activate(CLSCTX_ALL, None)? };
        Ok(Self {
            name: device.name.clone(),
            volume,
        })
    }

    fn set(&self, level: Level) {
        // SAFETY: plain COM calls. A device that is gone returns an error.
        unsafe {
            let volume = level.volume.clamp(0.0, 1.0);
            let _ = self.volume.SetMasterVolumeLevelScalar(volume, ptr::null());
            let _ = self.volume.SetMute(level.muted, ptr::null());
        }
    }

    fn read(&self) -> Option<Master> {
        // SAFETY: plain COM calls.
        let level = unsafe {
            Level {
                volume: self.volume.GetMasterVolumeLevelScalar().ok()?,
                muted: self.volume.GetMute().ok()?.as_bool(),
            }
        };
        Some(Master {
            device: self.name.clone(),
            level,
        })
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
    /// Returns `None` for programs that are not shown and for a session that Windows
    /// cannot describe.
    fn new(
        control: IAudioSessionControl2,
        device: &str,
        programs: &[Program],
        ignored: &str,
    ) -> Option<Self> {
        // SAFETY: plain COM calls. The string is new and only used here.
        let (program, path) = unsafe {
            if control.IsSystemSoundsSession() == S_OK {
                (SYSTEM_SOUNDS.to_string(), None)
            } else {
                let id = control.GetProcessId().ok()?;
                let program = programs.iter().find(|p| p.id == id && p.name != ignored)?;
                let identifier = control.GetSessionIdentifier().and_then(|s| take_string(s));
                let path = identifier.ok().and_then(|text| dos_path(file_in(&text)?));
                (program.name.clone(), path)
            }
        };
        Some(Self {
            // File names cannot contain the separator.
            id: format!("{program}|{device}"),
            program,
            path,
            volume: control.cast().ok()?,
            meter: control.cast().ok()?,
            control,
        })
    }

    fn set(&self, level: Level) {
        // SAFETY: plain COM calls. A session that has ended returns an error.
        unsafe {
            let volume = level.volume.clamp(0.0, 1.0);
            let _ = self.volume.SetMasterVolume(volume, ptr::null());
            let _ = self.volume.SetMute(level.muted, ptr::null());
        }
    }

    /// The current state, unless the session has ended.
    fn read(&self) -> Option<Channel> {
        // SAFETY: plain COM calls.
        unsafe {
            let state = self.control.GetState().ok()?;
            if state == AudioSessionStateExpired {
                return None;
            }
            Some(Channel {
                id: self.id.clone(),
                program: self.program.clone(),
                path: self.path.clone(),
                level: Level {
                    volume: self.volume.GetMasterVolume().ok()?,
                    muted: self.volume.GetMute().ok()?.as_bool(),
                },
                peak: self.meter.GetPeakValue().unwrap_or(0.0),
                is_active: state == AudioSessionStateActive,
            })
        }
    }
}

/// One channel for each program and device, in the order of their names. A program
/// can have several sessions.
fn merge(sessions: impl Iterator<Item = Channel>) -> Vec<Channel> {
    let mut channels: Vec<Channel> = Vec::new();
    for session in sessions {
        let Some(channel) = channels.iter_mut().find(|c| c.id == session.id) else {
            channels.push(session);
            continue;
        };
        // The volume of what plays counts, if they differ.
        if session.is_active && !channel.is_active {
            channel.level = session.level;
        }
        channel.is_active |= session.is_active;
        channel.peak = channel.peak.max(session.peak);
    }
    channels.sort_by_key(|c| c.program.to_lowercase());
    channels
}

/// The file of the program in the identifier of a session, which looks like
/// `{device}|\Device\HarddiskVolume3\Games\game.exe%b{guid}`. So the program does
/// not have to be asked.
fn file_in(identifier: &str) -> Option<&str> {
    Some(identifier.split_once('|')?.1.rsplit_once("%b")?.0)
}

/// Replaces the name of the volume by its drive letter.
fn dos_path(path: &str) -> Option<PathBuf> {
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

    #[test]
    fn sessions_of_a_program_are_one_channel() {
        let session = |program: &str, volume, peak, is_active| Channel {
            id: format!("{program}|speaker"),
            program: program.into(),
            path: None,
            level: Level {
                volume,
                muted: false,
            },
            peak,
            is_active,
        };
        let merged = merge(
            [
                session("game.exe", 1.0, 0.0, false),
                session("Browser.exe", 0.5, 0.1, true),
                session("game.exe", 0.3, 0.2, true),
                session("game.exe", 0.9, 0.4, true),
            ]
            .into_iter(),
        );
        let game = session("game.exe", 0.3, 0.4, true);
        assert_eq!(merged, [session("Browser.exe", 0.5, 0.1, true), game]);
    }

    #[test]
    fn the_file_is_found_in_the_identifier() {
        let text = r"{0.0.0.00000000}.{guid}|\Device\HarddiskVolume3\100%b\game.exe%b{00-00}";
        let path = r"\Device\HarddiskVolume3\100%b\game.exe";
        assert_eq!(file_in(text), Some(path));
        assert_eq!(file_in("#"), None);
    }

    /// Writes what is there already, so nothing can be heard of it.
    #[test]
    #[ignore = "needs an output"]
    fn the_volume_of_the_output_is_read_and_written() {
        let mut mixer = Mixer::with(String::new()).unwrap();
        mixer.set_pace(Pace::Fast);
        let wait = |mixer: &Mixer| {
            let start = Instant::now();
            loop {
                thread::sleep(Duration::from_millis(50));
                let status = mixer.status();
                if let Some(master) = status.master.filter(|_| status.is_settled) {
                    return master;
                }
                assert!(start.elapsed() < Duration::from_secs(4));
            }
        };
        let before = wait(&mixer);
        println!("{before:?}");
        assert!((0.0..=1.0).contains(&before.level.volume) && !before.device.is_empty());
        mixer.set_master(before.level);
        let after = wait(&mixer);
        assert!((after.level.volume - before.level.volume).abs() < 0.005);
        assert_eq!(after.level.muted, before.level.muted);
        // Without a look before, too.
        mixer.set_pace(Pace::Off);
        mixer.set_master(before.level);
        mixer.set_pace(Pace::Fast);
        assert_eq!(wait(&mixer).device, before.device);
    }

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
