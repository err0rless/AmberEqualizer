//! The connection between the UI and the system, replaceable for tests.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::ColorImage;
use eq_audio::apo::Setup;
use eq_audio::{Device, Facts, Level, MicStatus, MixerStatus, Mode, Pace, Status};
#[cfg(windows)]
use eq_core::Band;
use eq_core::Profile;
use eq_voice::VoiceConfig;

use crate::voice::VoiceStatus;

/// Receives 48 kHz audio on another thread until it returns false.
pub type Sink = Box<dyn FnMut(&[f32]) -> bool + Send>;

/// A recording or playback in the background. Dropping it stops it.
pub trait Job {
    fn is_finished(&self) -> bool;
    /// Waits for the end and tells what went wrong.
    fn finish(self: Box<Self>) -> Result<(), String>;
}

/// What the icon in the notification area shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayMenu {
    pub title: String,
    pub equalizer: bool,
    pub microphone: bool,
    /// Id of the current preset.
    pub preset: Option<String>,
    /// Groups of ids and names.
    pub presets: Vec<Vec<(String, String)>>,
}

/// Picked from that menu.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum TrayCommand {
    Equalizer,
    Microphone,
    Preset(String),
    Quit,
    /// Windows shuts down, so there is no time for questions.
    EndNow,
}

/// A program with a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenProgram {
    pub title: String,
    /// Name of its file, like `game.exe`.
    pub name: String,
}

/// How a program presents itself.
#[derive(Default)]
pub struct Look {
    pub name: Option<String>,
    pub icon: Option<ColorImage>,
}

pub trait Backend {
    fn devices(&self) -> Vec<Device>;
    fn status(&self) -> Status;
    /// Moves recent output audio into `samples`, returns the sample rate.
    fn take_samples(&mut self, samples: &mut Vec<f32>) -> u32;
    fn set_mode(&mut self, mode: Mode);
    fn set_profile(&mut self, profile: &Profile, enabled: bool);

    fn apo_installed(&self) -> bool;
    /// Hands the setup to Equalizer APO, which does nothing on its own when it is
    /// empty. The backend knows the plugin.
    fn apply_apo(&mut self, setup: Setup) -> io::Result<()>;
    /// See [`verify`](eq_audio::apo::Apo::verify).
    fn verify_apo(&mut self) -> io::Result<usize>;
    /// See [`last_check`](eq_audio::MicEngine::last_check).
    fn last_check(&self) -> u64;
    fn facts(&self) -> Result<Facts, String>;
    fn open_apo_device_selector(&self) -> io::Result<()>;
    fn open_apo_website(&self) -> io::Result<()>;
    fn open_sound_settings(&self) -> io::Result<()>;

    fn microphones(&self) -> Vec<Device>;
    fn mic_status(&self) -> (MicStatus, VoiceStatus);
    /// Filters the microphone with these settings, `None` stops that.
    fn set_voice(&mut self, config: Option<&VoiceConfig>);
    /// Records the unprocessed microphone with the given endpoint id.
    fn record(&mut self, device: &str, sink: Sink) -> io::Result<Box<dyn Job>>;
    /// Records what a program plays as interleaved stereo at 48 kHz.
    fn record_program(&mut self, name: &str, sink: Sink) -> io::Result<Box<dyn Job>>;
    /// Plays mono 48 kHz audio.
    fn play(&mut self, audio: Arc<Vec<f32>>) -> io::Result<Box<dyn Job>>;

    /// Volumes of programs as of the last look, see [`Pace`].
    fn mixer(&self) -> MixerStatus;
    fn set_mixer_pace(&mut self, pace: Pace);
    /// Takes the id of the channel.
    fn set_volume(&mut self, channel: &str, level: Level);
    /// Reads name and icon from the file of a program.
    fn look_at(&self, path: &Path) -> Look;

    /// Whether the app starts together with Windows.
    fn autostart(&self) -> bool;
    fn set_autostart(&mut self, on: bool) -> io::Result<()>;

    /// The window is closed, only the icon in the notification area is left.
    fn is_hidden(&self) -> bool;
    fn hide(&mut self);
    /// Shows the window in front of the others.
    fn reveal(&mut self);
    fn set_tray(&mut self, menu: TrayMenu);
    /// Points at the icon.
    fn explain_tray(&mut self);
    fn tray_command(&mut self) -> Option<TrayCommand>;

    /// Names of the files of all running programs.
    fn running_programs(&self) -> Vec<String>;
    fn open_programs(&self) -> Vec<OpenProgram>;
    fn pick_program(&self) -> Option<PathBuf>;

    fn pick_import(&self) -> Option<PathBuf>;
    fn pick_export(&self, file_name: &str) -> Option<PathBuf>;
}

#[cfg(windows)]
pub use system::SystemBackend;

#[cfg(windows)]
mod system {
    use super::*;
    use crate::platform::{self, MainWindow, shell_open};
    use crate::tray::Tray;
    use crate::voice::Live;
    use eq_audio::{Engine, MicEngine, Mixer, Task, apo::Apo};

    /// Empty in builds without the plugin.
    static PLUGIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/eq_bridge.dll"));

    pub struct SystemBackend {
        engine: Engine,
        microphone: MicEngine,
        mixer: Mixer,
        live: Arc<Live>,
        filtering: bool,
        apo: Option<Apo>,
        plugin: Option<PathBuf>,
        window: MainWindow,
        tray: Tray,
        menu: TrayMenu,
    }

    impl SystemBackend {
        pub fn new(window: MainWindow) -> io::Result<Self> {
            let apo = Apo::detect();
            Ok(Self {
                engine: Engine::start()?,
                microphone: MicEngine::start(if crate::is_separate() {
                    "Local"
                } else {
                    "Global"
                })?,
                mixer: Mixer::start()?,
                live: Arc::default(),
                filtering: false,
                apo,
                plugin: None,
                window,
                tray: Tray::start(window)?,
                menu: TrayMenu::default(),
            })
        }
    }

    impl Job for Task {
        fn is_finished(&self) -> bool {
            Task::is_finished(self)
        }

        fn finish(self: Box<Self>) -> Result<(), String> {
            Task::finish(*self)
        }
    }

    /// The audio service runs as another user, so it has to be a shared place.
    fn plugin_dir() -> PathBuf {
        let base = ["RUST_EQ_DATA", "ProgramData"]
            .into_iter()
            .find_map(std::env::var_os);
        PathBuf::from(base.unwrap_or_else(|| r"C:\ProgramData".into())).join("rust-eq")
    }

    impl Backend for SystemBackend {
        fn devices(&self) -> Vec<Device> {
            self.engine.devices()
        }

        fn status(&self) -> Status {
            self.engine.status()
        }

        fn take_samples(&mut self, samples: &mut Vec<f32>) -> u32 {
            self.engine.take_samples(samples)
        }

        fn set_mode(&mut self, mode: Mode) {
            self.engine.set_mode(mode);
        }

        fn set_profile(&mut self, profile: &Profile, enabled: bool) {
            self.engine.set_profile(profile, enabled);
        }

        fn apo_installed(&self) -> bool {
            self.apo.is_some()
        }

        fn apply_apo(&mut self, setup: Setup) -> io::Result<()> {
            let Some(apo) = &mut self.apo else {
                return Err(io::ErrorKind::NotFound.into());
            };
            if let Some(guid) = setup.microphone {
                self.live.set_device(guid);
            }
            let for_plugin = setup.microphone.is_some() || setup.check.is_some();
            if setup.profile.is_none() && !for_plugin {
                return apo.release();
            }
            let needs_plugin = for_plugin
                || setup
                    .profile
                    .is_some_and(|p| p.leveling > 0.0 || p.bands.iter().any(Band::is_dynamic));
            let mut result = Ok(());
            if needs_plugin && self.plugin.is_none() {
                let installed = if PLUGIN.is_empty() {
                    Err(io::Error::other("플러그인 없이 빌드된 버전입니다"))
                } else {
                    eq_audio::apo::install_plugin(&plugin_dir(), PLUGIN)
                };
                match installed {
                    Ok(path) => self.plugin = Some(path),
                    // The bands work without it.
                    Err(e) => result = Err(e),
                }
            }
            apo.apply(&Setup {
                plugin: self.plugin.as_deref(),
                ..setup
            })?;
            result
        }

        fn verify_apo(&mut self) -> io::Result<usize> {
            let apo = self.apo.as_mut().ok_or(io::ErrorKind::NotFound)?;
            apo.verify()
        }

        fn last_check(&self) -> u64 {
            self.microphone.last_check()
        }

        fn facts(&self) -> Result<Facts, String> {
            eq_audio::gather(&self.engine.devices(), &self.engine.microphones())
        }

        fn open_apo_device_selector(&self) -> io::Result<()> {
            // Windows asks for administrator rights.
            let tool = self.apo.as_ref().and_then(Apo::device_selector);
            shell_open(&tool.ok_or(io::ErrorKind::NotFound)?.to_string_lossy())
        }

        fn open_apo_website(&self) -> io::Result<()> {
            shell_open("https://sourceforge.net/projects/equalizerapo/")
        }

        fn open_sound_settings(&self) -> io::Result<()> {
            shell_open("ms-settings:sound")
        }

        fn microphones(&self) -> Vec<Device> {
            self.engine.microphones()
        }

        fn mic_status(&self) -> (MicStatus, VoiceStatus) {
            let (microphone, mut voice) = (self.microphone.status(), self.live.status());
            voice.failed |= microphone.failed;
            (microphone, voice)
        }

        fn set_voice(&mut self, config: Option<&VoiceConfig>) {
            if let Some(config) = config {
                self.live.set(config);
            }
            // A new filter would interrupt the voice, so only when needed.
            if self.filtering != config.is_some() {
                self.filtering = config.is_some();
                let live = self.live.clone();
                let filtering = self.filtering;
                self.microphone.set_filter(
                    filtering.then(|| -> eq_audio::Factory { Arc::new(move || live.filter()) }),
                );
            }
        }

        fn record(&mut self, device: &str, sink: Sink) -> io::Result<Box<dyn Job>> {
            Ok(Box::new(self.microphone.record(device.into(), sink)?))
        }

        fn record_program(&mut self, name: &str, sink: Sink) -> io::Result<Box<dyn Job>> {
            Ok(Box::new(eq_audio::programs::record(name, sink)?))
        }

        fn play(&mut self, audio: Arc<Vec<f32>>) -> io::Result<Box<dyn Job>> {
            Ok(Box::new(eq_audio::play(audio)?))
        }

        fn mixer(&self) -> MixerStatus {
            self.mixer.status()
        }

        fn set_mixer_pace(&mut self, pace: Pace) {
            self.mixer.set_pace(pace);
        }

        fn set_volume(&mut self, channel: &str, level: Level) {
            self.mixer.set(channel, level);
        }

        fn look_at(&self, path: &Path) -> Look {
            platform::look_at(path)
        }

        fn autostart(&self) -> bool {
            platform::autostart()
        }

        fn set_autostart(&mut self, on: bool) -> io::Result<()> {
            platform::set_autostart(on)
        }

        fn is_hidden(&self) -> bool {
            self.window.is_hidden()
        }

        fn hide(&mut self) {
            self.window.hide();
        }

        fn reveal(&mut self) {
            self.window.reveal();
        }

        fn set_tray(&mut self, menu: TrayMenu) {
            if self.menu != menu {
                self.menu.clone_from(&menu);
                self.tray.set_menu(menu);
            }
        }

        fn explain_tray(&mut self) {
            self.tray.explain();
        }

        fn tray_command(&mut self) -> Option<TrayCommand> {
            self.tray.command()
        }

        fn running_programs(&self) -> Vec<String> {
            let programs = eq_audio::programs::running();
            programs.into_iter().map(|p| p.name).collect()
        }

        fn open_programs(&self) -> Vec<OpenProgram> {
            platform::open_programs()
        }

        fn pick_program(&self) -> Option<PathBuf> {
            rfd::FileDialog::new()
                .set_title("게임 실행 파일 선택")
                .add_filter("실행 파일", &["exe"])
                .pick_file()
        }

        fn pick_import(&self) -> Option<PathBuf> {
            rfd::FileDialog::new()
                .set_title("프리셋 가져오기")
                .add_filter("Equalizer APO / AutoEq 텍스트", &["txt"])
                .pick_file()
        }

        fn pick_export(&self, file_name: &str) -> Option<PathBuf> {
            rfd::FileDialog::new()
                .set_title("프리셋 내보내기")
                .add_filter("Equalizer APO 텍스트", &["txt"])
                .set_file_name(file_name)
                .save_file()
        }
    }
}

/// Plays nothing and shows synthetic audio. Used by tests and for UI work on
/// other platforms.
#[cfg(any(test, not(windows)))]
pub mod demo {
    use super::*;
    use crate::measuring::Stage;
    use eq_audio::{Channel, State};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// What the UI asked for, visible to tests.
    #[derive(Default)]
    pub struct Log {
        pub mode: Mode,
        pub profile: Option<(Profile, bool)>,
        pub apo: Option<Option<Profile>>,
        pub microphone: Option<String>,
        pub voice: Option<VoiceConfig>,
        pub played: usize,
        pub autostart: bool,
        /// Lets writing the Equalizer APO setup fail.
        pub broken: bool,
        pub verified: usize,
        pub opened: Vec<&'static str>,
        pub hidden: bool,
        pub tray: TrayMenu,
        pub tray_explained: usize,
        /// To be picked from the menu.
        pub commands: Vec<TrayCommand>,
        pub running: Vec<String>,
        pub facts: Facts,
        /// Commands of others in the setup of Equalizer APO.
        pub foreign: usize,
        /// Output that should prove that it is processed.
        pub check: Option<String>,
        /// Windows has not loaded Equalizer APO yet.
        pub needs_reboot: bool,
        pub mixer: MixerStatus,
        pub pace: Pace,
    }

    pub struct DemoBackend {
        pub log: Rc<RefCell<Log>>,
        pub devices: Vec<Device>,
        pub microphones: Vec<Device>,
        pub apo_installed: bool,
        pub import: Option<PathBuf>,
        phase: usize,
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
                    recording: Vec::new(),
                    is_settled: true,
                },
                ..Log::default()
            };
            Self {
                log: Rc::new(RefCell::new(log)),
                devices: vec![
                    device("a", "헤드폰(FiiO K11)", true),
                    device("b", "스피커(Realtek(R) Audio)", false),
                ],
                microphones: vec![
                    device("m.{mic}", "마이크(fifine Microphone)", true),
                    device("n.{cam}", "마이크(HD Webcam)", false),
                ],
                apo_installed: true,
                import: None,
                phase: 0,
            }
        }
    }

    impl Backend for DemoBackend {
        fn devices(&self) -> Vec<Device> {
            self.devices.clone()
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
                peak: 0.4,
                limiter_gain: 1.0,
                latency_ms: 31.0,
                rebuffers: 0,
            }
        }

        fn take_samples(&mut self, samples: &mut Vec<f32>) -> u32 {
            samples.clear();
            for _ in 0..1600 {
                self.phase = self.phase.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let noise = (self.phase >> 16 & 0x7fff) as f32 / 32_768.0 - 0.5;
                samples.extend([noise * 0.3; 2]);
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

        fn apply_apo(&mut self, setup: Setup) -> io::Result<()> {
            let mut log = self.log.borrow_mut();
            if log.broken {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            log.apo = Some(setup.profile.cloned());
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
            Ok(self.log.borrow().facts.clone())
        }

        fn open_apo_device_selector(&self) -> io::Result<()> {
            self.log.borrow_mut().opened.push("device selector");
            Ok(())
        }

        fn open_apo_website(&self) -> io::Result<()> {
            self.log.borrow_mut().opened.push("website");
            Ok(())
        }

        fn open_sound_settings(&self) -> io::Result<()> {
            self.log.borrow_mut().opened.push("sound settings");
            Ok(())
        }

        fn microphones(&self) -> Vec<Device> {
            self.microphones.clone()
        }

        fn mic_status(&self) -> (MicStatus, VoiceStatus) {
            let active = self.log.borrow().voice.is_some();
            let status = MicStatus {
                failed: false,
                streams: active as usize,
                input_peak: if active { 0.2 } else { 0.0 },
                output_peak: if active { 0.15 } else { 0.0 },
            };
            (status, VoiceStatus::default())
        }

        fn set_voice(&mut self, config: Option<&VoiceConfig>) {
            self.log.borrow_mut().voice = config.cloned();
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
                    return Err("게임이 실행 중이 아닙니다. 게임을 먼저 켜세요.".into());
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

        fn is_hidden(&self) -> bool {
            self.log.borrow().hidden
        }

        fn hide(&mut self) {
            self.log.borrow_mut().hidden = true;
        }

        fn reveal(&mut self) {
            self.log.borrow_mut().hidden = false;
        }

        fn set_tray(&mut self, menu: TrayMenu) {
            self.log.borrow_mut().tray = menu;
        }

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
                title: "새 게임".into(),
                name: "NewGame.exe".into(),
            }]
        }

        fn pick_program(&self) -> Option<PathBuf> {
            None
        }

        fn pick_import(&self) -> Option<PathBuf> {
            self.import.clone()
        }

        fn pick_export(&self, _: &str) -> Option<PathBuf> {
            None
        }
    }
}
