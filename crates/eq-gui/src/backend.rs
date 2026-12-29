//! The connection between the UI and the system, replaceable for tests.

use std::io;
use std::path::PathBuf;

use eq_audio::{Device, Mode, Status};
use eq_core::Profile;

pub trait Backend {
    fn devices(&self) -> Vec<Device>;
    fn status(&self) -> Status;
    /// Moves recent output audio into `samples`, returns the sample rate.
    fn take_samples(&mut self, samples: &mut Vec<f32>) -> u32;
    fn set_mode(&mut self, mode: Mode);
    fn set_profile(&mut self, profile: &Profile, enabled: bool);

    fn apo_installed(&self) -> bool;
    /// Hands the profile to Equalizer APO, `None` bypasses it.
    fn apply_apo(&mut self, profile: Option<&Profile>) -> io::Result<()>;
    /// Bypasses Equalizer APO if it was ever configured by this app.
    fn release_apo(&mut self) -> io::Result<()>;
    fn open_apo_device_selector(&self) -> io::Result<()>;
    fn open_apo_website(&self) -> io::Result<()>;
    fn open_sound_settings(&self) -> io::Result<()>;

    fn pick_import(&self) -> Option<PathBuf>;
    fn pick_export(&self, file_name: &str) -> Option<PathBuf>;
}

#[cfg(windows)]
pub use system::SystemBackend;

#[cfg(windows)]
mod system {
    use super::*;
    use eq_audio::{
        Engine,
        apo::{Apo, Setup},
    };

    /// Empty in builds without the plugin.
    static PLUGIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/eq_bridge.dll"));

    pub struct SystemBackend {
        engine: Engine,
        apo: Option<Apo>,
        plugin: Option<PathBuf>,
    }

    impl SystemBackend {
        pub fn new() -> io::Result<Self> {
            let apo = Apo::detect();
            // Without the plugin only leveling and the microphone are missing.
            let plugin = (apo.is_some() && !PLUGIN.is_empty())
                .then(|| eq_audio::apo::install_plugin(&plugin_dir(), PLUGIN).ok())
                .flatten();
            Ok(Self {
                engine: Engine::start()?,
                apo,
                plugin,
            })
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

        fn apply_apo(&mut self, profile: Option<&Profile>) -> io::Result<()> {
            match &mut self.apo {
                Some(apo) => apo.apply(&Setup {
                    profile,
                    microphone: None,
                    plugin: self.plugin.as_deref(),
                }),
                None => Err(io::ErrorKind::NotFound.into()),
            }
        }

        fn release_apo(&mut self) -> io::Result<()> {
            self.apo.as_mut().map_or(Ok(()), Apo::release)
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
        pub opened: Vec<&'static str>,
    }

    pub struct DemoBackend {
        pub log: Rc<RefCell<Log>>,
        pub devices: Vec<Device>,
        pub apo_installed: bool,
        pub import: Option<PathBuf>,
        phase: usize,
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

        fn apply_apo(&mut self, profile: Option<&Profile>) -> io::Result<()> {
            self.log.borrow_mut().apo = Some(profile.cloned());
            Ok(())
        }

        fn release_apo(&mut self) -> io::Result<()> {
            self.apply_apo(None)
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

        fn pick_import(&self) -> Option<PathBuf> {
            self.import.clone()
        }

        fn pick_export(&self, _: &str) -> Option<PathBuf> {
            None
        }
    }
}
