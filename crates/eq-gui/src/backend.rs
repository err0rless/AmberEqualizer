//! The connection between the UI and the system, replaceable for tests.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use eq_audio::{Device, MicStatus, Mode, Status};
use eq_core::Profile;
use eq_voice::VoiceConfig;

use crate::voice::VoiceStatus;

/// Receives mono 48 kHz audio on another thread until it returns false.
pub type Sink = Box<dyn FnMut(&[f32]) -> bool + Send>;

/// A recording or playback in the background. Dropping it stops it.
pub trait Job {
    fn is_finished(&self) -> bool;
    /// Waits for the end and tells what went wrong.
    fn finish(self: Box<Self>) -> Result<(), String>;
}

pub trait Backend {
    fn devices(&self) -> Vec<Device>;
    fn status(&self) -> Status;
    /// Moves recent output audio into `samples`, returns the sample rate.
    fn take_samples(&mut self, samples: &mut Vec<f32>) -> u32;
    fn set_mode(&mut self, mode: Mode);
    fn set_profile(&mut self, profile: &Profile, enabled: bool);

    fn apo_installed(&self) -> bool;
    /// Hands the profile and the guid of the microphone to filter to Equalizer
    /// APO. It does nothing on its own without them.
    fn apply_apo(&mut self, profile: Option<&Profile>, microphone: Option<&str>) -> io::Result<()>;
    fn open_apo_device_selector(&self) -> io::Result<()>;
    fn open_apo_website(&self) -> io::Result<()>;
    fn open_sound_settings(&self) -> io::Result<()>;

    fn microphones(&self) -> Vec<Device>;
    fn mic_status(&self) -> (MicStatus, VoiceStatus);
    /// Filters the microphone with these settings, `None` stops that.
    fn set_voice(&mut self, config: Option<&VoiceConfig>);
    /// Records the unprocessed microphone with the given endpoint id.
    fn record(&mut self, device: &str, sink: Sink) -> io::Result<Box<dyn Job>>;
    /// Plays mono 48 kHz audio.
    fn play(&mut self, audio: Arc<Vec<f32>>) -> io::Result<Box<dyn Job>>;

    /// Whether the app starts together with Windows.
    fn autostart(&self) -> bool;
    fn set_autostart(&mut self, on: bool) -> io::Result<()>;

    fn pick_import(&self) -> Option<PathBuf>;
    fn pick_export(&self, file_name: &str) -> Option<PathBuf>;
}

#[cfg(windows)]
pub use system::SystemBackend;

#[cfg(windows)]
mod system {
    use super::*;
    use crate::voice::Live;
    use eq_audio::{
        Engine, MicEngine, Player, Recording,
        apo::{Apo, Setup},
    };

    /// Empty in builds without the plugin.
    static PLUGIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/eq_bridge.dll"));

    pub struct SystemBackend {
        engine: Engine,
        microphone: MicEngine,
        live: Arc<Live>,
        filtering: bool,
        apo: Option<Apo>,
        plugin: Option<PathBuf>,
    }

    impl SystemBackend {
        pub fn new() -> io::Result<Self> {
            let apo = Apo::detect();
            Ok(Self {
                engine: Engine::start()?,
                microphone: MicEngine::start("Global")?,
                live: Arc::default(),
                filtering: false,
                apo,
                plugin: None,
            })
        }
    }

    impl Job for Recording {
        fn is_finished(&self) -> bool {
            Recording::is_finished(self)
        }

        fn finish(self: Box<Self>) -> Result<(), String> {
            Recording::finish(*self)
        }
    }

    impl Job for Player {
        fn is_finished(&self) -> bool {
            Player::is_finished(self)
        }

        fn finish(self: Box<Self>) -> Result<(), String> {
            Player::finish(*self)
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

        fn apply_apo(
            &mut self,
            profile: Option<&Profile>,
            microphone: Option<&str>,
        ) -> io::Result<()> {
            let Some(apo) = &mut self.apo else {
                return Err(io::ErrorKind::NotFound.into());
            };
            if profile.is_none() && microphone.is_none() {
                return apo.release();
            }
            let needs_plugin = microphone.is_some() || profile.is_some_and(|p| p.leveling > 0.0);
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
                profile,
                microphone,
                plugin: self.plugin.as_deref(),
            })?;
            result
        }

        fn open_apo_device_selector(&self) -> io::Result<()> {
            match &self.apo {
                Some(apo) => apo.open_device_selector(),
                None => Err(io::ErrorKind::NotFound.into()),
            }
        }

        fn open_apo_website(&self) -> io::Result<()> {
            eq_audio::open_apo_website()
        }

        fn open_sound_settings(&self) -> io::Result<()> {
            eq_audio::open_sound_settings()
        }

        fn microphones(&self) -> Vec<Device> {
            self.engine.microphones()
        }

        fn mic_status(&self) -> (MicStatus, VoiceStatus) {
            (self.microphone.status(), self.live.status())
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

        fn play(&mut self, audio: Arc<Vec<f32>>) -> io::Result<Box<dyn Job>> {
            Ok(Box::new(Player::start(audio)?))
        }

        fn autostart(&self) -> bool {
            crate::platform::autostart()
        }

        fn set_autostart(&mut self, on: bool) -> io::Result<()> {
            crate::platform::set_autostart(on)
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
    use eq_audio::State;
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
        pub opened: Vec<&'static str>,
    }

    pub struct DemoBackend {
        pub log: Rc<RefCell<Log>>,
        pub devices: Vec<Device>,
        pub microphones: Vec<Device>,
        pub apo_installed: bool,
        pub import: Option<PathBuf>,
        phase: usize,
    }

    struct DemoJob(std::thread::JoinHandle<()>);

    impl Job for DemoJob {
        fn is_finished(&self) -> bool {
            self.0.is_finished()
        }

        fn finish(self: Box<Self>) -> Result<(), String> {
            self.0.join().map_err(|_| "panic".into())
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
            Self {
                log: Rc::default(),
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

        fn apply_apo(
            &mut self,
            profile: Option<&Profile>,
            microphone: Option<&str>,
        ) -> io::Result<()> {
            let mut log = self.log.borrow_mut();
            if log.broken {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            log.apo = Some(profile.cloned());
            log.microphone = microphone.map(Into::into);
            Ok(())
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
                connected: active,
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
                        return;
                    }
                }
            }))))
        }

        fn play(&mut self, _: Arc<Vec<f32>>) -> io::Result<Box<dyn Job>> {
            self.log.borrow_mut().played += 1;
            Ok(Box::new(DemoJob(std::thread::spawn(|| {}))))
        }

        fn autostart(&self) -> bool {
            self.log.borrow().autostart
        }

        fn set_autostart(&mut self, on: bool) -> io::Result<()> {
            self.log.borrow_mut().autostart = on;
            Ok(())
        }

        fn pick_import(&self) -> Option<PathBuf> {
            self.import.clone()
        }

        fn pick_export(&self, _: &str) -> Option<PathBuf> {
            None
        }
    }
}
