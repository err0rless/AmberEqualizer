//! Plays nothing and shows synthetic audio. Used by tests and for UI work on
//! other platforms.

use super::*;
use crate::measuring::Stage;
use eq_audio::{Channel, State};
use eq_core::tr;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;

/// What the UI asked for, visible to tests.
#[derive(Default)]
pub struct Log {
    pub mode: Mode,
    pub profile: Option<(Profile, bool)>,
    pub apo: Option<Option<Profile>>,
    /// Another default output than at the start.
    pub default_output: Option<String>,
    pub default_microphone: Option<String>,
    /// Profiles of single outputs.
    pub own: Vec<(String, Profile)>,
    pub microphone: Option<String>,
    pub voice: Option<VoiceConfig>,
    pub played: usize,
    pub autostart: bool,
    /// Lets writing the Equalizer APO setup fail.
    pub broken: bool,
    pub verified: usize,
    pub opened: Vec<&'static str>,
    pub hidden: bool,
    /// Nothing plays.
    pub quiet: bool,
    /// The user has turned animations off.
    pub still: bool,
    /// What the icon says.
    pub tray: String,
    pub tray_is_marked: bool,
    pub keys: KeySettings,
    pub key_status: KeyStatus,
    /// Keys that the user presses.
    pub pressed: Vec<Shortcut>,
    pub mute_sounds: Option<MuteSounds>,
    pub logo: Logo,
    pub tray_explained: usize,
    /// To be picked from the menu.
    pub commands: Vec<TrayCommand>,
    pub running: Vec<String>,
    pub facts: Facts,
    /// Windows does not tell them.
    pub no_facts: bool,
    /// Commands of others in the setup of Equalizer APO.
    pub foreign: usize,
    /// Output that should prove that it is processed.
    pub check: Option<String>,
    /// Windows has not loaded Equalizer APO yet.
    pub needs_reboot: bool,
    pub mixer: MixerStatus,
    pub pace: Pace,
    /// What the installation of Equalizer APO is doing. It has ended without one.
    pub install_step: Option<InstallStep>,
    /// Why it will fail.
    pub install_error: Option<String>,
    /// Someone has installed Equalizer APO since the start.
    pub apo_appeared: bool,
    /// Of this app, unless there is no internet.
    pub latest_version: Option<Release>,
    pub asked_for_version: usize,
    /// The finished part of the download, which has ended without one.
    pub update_done: Option<f32>,
    /// Why the download will fail.
    pub update_error: Option<String>,
    /// Whether the new version starts in the background, once it is installed.
    pub installed_update: Option<bool>,
    pub discarded_updates: usize,
    /// The version before this one knows that it works.
    pub confirmed_start: bool,
}

pub struct DemoBackend {
    pub log: Rc<RefCell<Log>>,
    pub devices: Vec<Device>,
    pub microphones: Vec<Device>,
    pub apo_installed: bool,
    pub import: Option<PathBuf>,
    pub sound: Option<PathBuf>,
    phase: usize,
}

struct DemoInstallation(Rc<RefCell<Log>>);

impl Job for DemoInstallation {
    fn is_finished(&self) -> bool {
        self.0.borrow().install_step.is_none()
    }

    fn finish(self: Box<Self>) -> Result<(), String> {
        self.0.borrow_mut().install_error.take().map_or(Ok(()), Err)
    }
}

impl Installation for DemoInstallation {
    fn step(&self) -> InstallStep {
        let step = self.0.borrow().install_step;
        step.unwrap_or(InstallStep::ChoosingDevices)
    }
}

struct DemoUpdate(Rc<RefCell<Log>>);

impl Job for DemoUpdate {
    fn is_finished(&self) -> bool {
        self.0.borrow().update_done.is_none()
    }

    fn finish(self: Box<Self>) -> Result<(), String> {
        self.0.borrow_mut().update_error.take().map_or(Ok(()), Err)
    }
}

impl Update for DemoUpdate {
    fn done(&self) -> f32 {
        self.0.borrow().update_done.unwrap_or(1.0)
    }
}

struct DemoJob(std::thread::JoinHandle<Result<(), String>>);

impl Job for DemoJob {
    fn is_finished(&self) -> bool {
        self.0.is_finished()
    }

    fn finish(self: Box<Self>) -> Result<(), String> {
        self.0.join().map_err(|_| "panic".to_string())?
    }
}

impl DemoBackend {
    pub fn new() -> Self {
        let device = |id: &str, name: &str, is_default| Device {
            id: id.into(),
            name: name.into(),
            is_default,
            has_apo: false,
        };
        let channel = |program: &str, volume, peak| Channel {
            id: format!("{program}|a"),
            program: program.into(),
            path: None,
            level: Level {
                volume,
                muted: false,
            },
            peak,
            is_active: peak > 0.0,
        };
        let log = Log {
            mixer: MixerStatus {
                channels: vec![
                    channel(eq_audio::SYSTEM_SOUNDS, 1.0, 0.0),
                    channel("chrome.exe", 0.7, 0.0),
                    channel("Discord.exe", 0.8, 0.1),
                    channel("Overwatch.exe", 1.0, 0.4),
                    channel("Spotify.exe", 0.5, 0.3),
                ],
                master: Some(eq_audio::Master {
                    device: tr("헤드폰(FiiO K11)", "Headphones (FiiO K11)").into(),
                    level: Level {
                        volume: 0.5,
                        muted: false,
                    },
                }),
                recording: Vec::new(),
                is_settled: true,
            },
            ..Log::default()
        };
        Self {
            log: Rc::new(RefCell::new(log)),
            devices: vec![
                device("a", tr("헤드폰(FiiO K11)", "Headphones (FiiO K11)"), true),
                device(
                    "b",
                    tr("스피커(Realtek(R) Audio)", "Speakers (Realtek(R) Audio)"),
                    false,
                ),
            ],
            microphones: vec![
                device(
                    "m.{mic}",
                    tr(
                        "마이크(fifine Microphone)",
                        "Microphone (fifine Microphone)",
                    ),
                    true,
                ),
                device(
                    "n.{cam}",
                    tr("마이크(HD Webcam)", "Microphone (HD Webcam)"),
                    false,
                ),
            ],
            apo_installed: true,
            import: None,
            sound: None,
            phase: 0,
        }
    }
}

impl Backend for DemoBackend {
    fn devices(&self) -> Vec<Device> {
        let mut devices = self.devices.clone();
        if let Some(id) = &self.log.borrow().default_output {
            devices.iter_mut().for_each(|d| d.is_default = d.id == *id);
        }
        devices
    }

    fn status(&self) -> Status {
        let state = match &self.log.borrow().mode {
            Mode::Idle => State::Idle,
            Mode::Monitor => State::Monitoring,
            Mode::Relay { output } => {
                match self.devices.iter().find(|d| Some(&d.id) == output.as_ref()) {
                    None => State::NoOutput,
                    Some(d) if d.is_default => State::SameDevice,
                    Some(_) => State::Relaying,
                }
            }
        };
        Status {
            state,
            peak: if self.log.borrow().quiet { 0.0 } else { 0.4 },
            limiter_gain: 1.0,
            latency_ms: 31.0,
            rebuffers: 0,
        }
    }

    fn take_samples(&mut self, samples: &mut Vec<f32>) -> u32 {
        samples.clear();
        let volume = if self.log.borrow().quiet { 0.0 } else { 0.3 };
        for _ in 0..1600 {
            self.phase = self.phase.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let noise = (self.phase >> 16 & 0x7fff) as f32 / 32_768.0 - 0.5;
            samples.extend([noise * volume; 2]);
        }
        48_000
    }

    fn set_mode(&mut self, mode: Mode) {
        self.log.borrow_mut().mode = mode;
    }

    fn set_profile(&mut self, profile: &Profile, enabled: bool) {
        self.log.borrow_mut().profile = Some((profile.clone(), enabled));
    }

    fn apo_installed(&self) -> bool {
        self.apo_installed
    }

    fn look_for_apo(&mut self) -> bool {
        self.apo_installed |= self.log.borrow().apo_appeared;
        self.apo_installed
    }

    fn install_apo(&mut self) -> io::Result<Box<dyn Installation>> {
        self.log.borrow_mut().opened.push("installer");
        Ok(Box::new(DemoInstallation(self.log.clone())))
    }

    fn apply_apo(&mut self, setup: Setup) -> io::Result<()> {
        let mut log = self.log.borrow_mut();
        if log.broken {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        log.apo = Some(setup.profile.cloned());
        log.own = setup.own.to_vec();
        log.microphone = setup.microphone.map(Into::into);
        log.check = setup.check.map(Into::into);
        Ok(())
    }

    fn verify_apo(&mut self) -> io::Result<usize> {
        let mut log = self.log.borrow_mut();
        log.verified += 1;
        if log.broken {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(log.foreign)
    }

    fn last_check(&self) -> u64 {
        let log = self.log.borrow();
        (log.check.is_some() && !log.needs_reboot) as u64
    }

    fn facts(&self) -> Result<Facts, String> {
        let log = self.log.borrow();
        match log.no_facts {
            true => Err("demo".into()),
            false => Ok(log.facts.clone()),
        }
    }

    fn open_apo_device_selector(&self) -> io::Result<()> {
        self.log.borrow_mut().opened.push("device selector");
        Ok(())
    }

    fn open_apo_website(&self) -> io::Result<()> {
        self.log.borrow_mut().opened.push("website");
        Ok(())
    }

    fn open_releases(&self) -> io::Result<()> {
        self.log.borrow_mut().opened.push("releases");
        Ok(())
    }

    fn ask_for_version(&self) -> Receiver<Option<Release>> {
        let mut log = self.log.borrow_mut();
        log.asked_for_version += 1;
        let (sender, receiver) = mpsc::channel();
        let _ = sender.send(log.latest_version);
        receiver
    }

    fn fetch_update(&mut self, _release: Release) -> io::Result<Box<dyn Update>> {
        self.log.borrow_mut().opened.push("update");
        Ok(Box::new(DemoUpdate(self.log.clone())))
    }

    fn install_update(&mut self, in_background: bool) -> io::Result<()> {
        let mut log = self.log.borrow_mut();
        if log.broken {
            return Err(io::Error::other("broken"));
        }
        log.installed_update = Some(in_background);
        Ok(())
    }

    fn discard_update(&mut self) {
        self.log.borrow_mut().discarded_updates += 1;
    }

    fn confirm_start(&mut self) {
        self.log.borrow_mut().confirmed_start = true;
    }

    fn open_sound_settings(&self) -> io::Result<()> {
        self.log.borrow_mut().opened.push("sound settings");
        Ok(())
    }

    fn set_default_device(&mut self, id: &str) -> io::Result<()> {
        let mut log = self.log.borrow_mut();
        if log.broken {
            return Err(io::Error::other("broken"));
        }
        if self.microphones.iter().any(|d| d.id == id) {
            log.default_microphone = Some(id.into());
        } else {
            log.default_output = Some(id.into());
        }
        Ok(())
    }

    fn microphones(&self) -> Vec<Device> {
        let mut microphones = self.microphones.clone();
        if let Some(id) = &self.log.borrow().default_microphone {
            let all = microphones.iter_mut();
            all.for_each(|d| d.is_default = d.id == *id);
        }
        microphones
    }

    fn mic_status(&self) -> (MicStatus, VoiceStatus) {
        let active = self.log.borrow().voice.is_some();
        let status = MicStatus {
            failed: false,
            streams: active as usize,
            input_peak: if active { 0.2 } else { 0.0 },
            output_peak: if active { 0.15 } else { 0.0 },
            gaps: 0,
            delay: 0.01,
        };
        let voice = VoiceStatus {
            delay: 0.03,
            ..VoiceStatus::default()
        };
        (status, voice)
    }

    fn set_voice(&mut self, config: Option<&VoiceConfig>) {
        self.log.borrow_mut().voice = config.cloned();
    }

    fn set_keys(&mut self, settings: KeySettings) {
        self.log.borrow_mut().keys = settings;
    }

    fn key_status(&self) -> KeyStatus {
        self.log.borrow().key_status.clone()
    }

    fn pressed_key(&mut self) -> Option<Shortcut> {
        self.log.borrow_mut().pressed.pop()
    }

    fn set_mute_sounds(&mut self, sounds: Option<MuteSounds>) {
        self.log.borrow_mut().mute_sounds = sounds;
    }

    fn toggle_mute(&mut self) {
        self.log.borrow_mut().key_status.is_muted ^= true;
    }

    /// Synthetic speech, much faster than in reality.
    fn record(&mut self, _: &str, mut sink: Sink) -> io::Result<Box<dyn Job>> {
        let speech = eq_voice::demo_speech(20.0);
        Ok(Box::new(DemoJob(std::thread::spawn(move || {
            for block in speech.chunks(eq_voice::FRAME).cycle() {
                if !sink(block) {
                    break;
                }
            }
            Ok(())
        }))))
    }

    /// High steps and low shots whenever they are asked for.
    fn record_program(&mut self, name: &str, mut sink: Sink) -> io::Result<Box<dyn Job>> {
        let is_running = self.log.borrow().running.iter().any(|p| p == name);
        Ok(Box::new(DemoJob(std::thread::spawn(move || {
            if !is_running {
                return Err(tr(
                    "게임이 실행 중이 아닙니다. 게임을 먼저 켜세요.",
                    "The game isn't running. Start it first.",
                )
                .into());
            }
            let mut samples = Vec::new();
            for i in 0.. {
                let t = i as f32 / 48_000.0;
                let (freq, level) = match crate::measuring::stage_at(t).0 {
                    Stage::Lead | Stage::Idle => (300.0, 0.001),
                    Stage::Steps => (2000.0, 0.02),
                    Stage::Shots => (250.0, 0.5),
                };
                samples.extend([(std::f32::consts::TAU * freq * t).sin() * level; 2]);
                if samples.len() == 960 {
                    if !sink(&samples) {
                        break;
                    }
                    samples.clear();
                }
            }
            Ok(())
        }))))
    }

    fn read_sound(&self, path: &Path) -> Result<Vec<f32>, String> {
        let file = std::fs::read(path).map_err(|e| e.to_string())?;
        crate::sounds::from_wav(&file).ok_or_else(|| "demo".into())
    }

    fn play(&mut self, _: Arc<Vec<f32>>) -> io::Result<Box<dyn Job>> {
        self.log.borrow_mut().played += 1;
        Ok(Box::new(DemoJob(std::thread::spawn(|| Ok(())))))
    }

    fn mixer(&self) -> MixerStatus {
        self.log.borrow().mixer.clone()
    }

    fn set_mixer_pace(&mut self, pace: Pace) {
        self.log.borrow_mut().pace = pace;
    }

    fn set_volume(&mut self, channel: &str, level: Level) {
        let channels = &mut self.log.borrow_mut().mixer.channels;
        let own = channels.iter_mut().filter(|c| c.id == channel);
        own.for_each(|c| c.level = level);
    }

    fn set_master(&mut self, level: Level) {
        if let Some(master) = &mut self.log.borrow_mut().mixer.master {
            master.level = level;
        }
    }

    fn look_at(&self, _: &Path) -> Look {
        Look::default()
    }

    fn autostart(&self) -> bool {
        self.log.borrow().autostart
    }

    fn set_autostart(&mut self, on: bool) -> io::Result<()> {
        self.log.borrow_mut().autostart = on;
        Ok(())
    }

    fn has_animations(&self) -> bool {
        !self.log.borrow().still
    }

    fn is_hidden(&self) -> bool {
        self.log.borrow().hidden
    }

    fn hide(&mut self) {
        self.log.borrow_mut().hidden = true;
    }

    fn reveal(&mut self) {
        self.log.borrow_mut().hidden = false;
    }

    fn set_logo(&mut self, logo: Logo) {
        self.log.borrow_mut().logo = logo;
    }

    fn set_tray(&mut self, title: &str, is_muted: bool) {
        let mut log = self.log.borrow_mut();
        log.tray = title.into();
        log.tray_is_marked = is_muted;
    }

    fn waker(&self) -> Waker {
        Arc::new(|| {})
    }

    fn place_menu(&mut self, _: [i32; 2], _: Vec2, _: Edge) -> Option<ColorImage> {
        Some(ColorImage::example())
    }

    fn show_menu(&mut self) {}

    fn explain_tray(&mut self) {
        self.log.borrow_mut().tray_explained += 1;
    }

    fn tray_command(&mut self) -> Option<TrayCommand> {
        self.log.borrow_mut().commands.pop()
    }

    fn running_programs(&self) -> Vec<String> {
        self.log.borrow().running.clone()
    }

    fn open_programs(&self) -> Vec<OpenProgram> {
        vec![OpenProgram {
            title: tr("새 게임", "New game").into(),
            name: "NewGame.exe".into(),
        }]
    }

    fn pick_program(&self) -> Option<PathBuf> {
        None
    }

    fn pick_sound(&self) -> Option<PathBuf> {
        self.sound.clone()
    }

    fn pick_import(&self) -> Option<PathBuf> {
        self.import.clone()
    }

    fn pick_export(&self, _: &str) -> Option<PathBuf> {
        None
    }
}
