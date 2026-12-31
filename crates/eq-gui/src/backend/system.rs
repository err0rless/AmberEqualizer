//! The app on Windows.

use super::*;
use crate::logo::Logo;
use crate::platform::{self, MainWindow, MenuWindow, shell_open};
use crate::shortcut;
use crate::tray::Tray;
use crate::updates;
use crate::voice::Live;
use eq_audio::{Engine, HotKeys, MicEngine, Mixer, Task, apo::Apo};
use eq_core::{Band, tr};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// Empty in builds without the plugin.
static PLUGIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/eq_bridge.dll"));

pub struct SystemBackend {
    engine: Engine,
    microphone: MicEngine,
    mixer: Mixer,
    keys: HotKeys,
    pressed: Receiver<Shortcut>,
    live: Arc<Live>,
    filtering: bool,
    apo: Option<Apo>,
    plugin: Option<PathBuf>,
    window: MainWindow,
    tray: Tray,
    logo: Option<Logo>,
    /// What the icon says.
    title: String,
    /// Whether it shows that the microphone is muted.
    is_marked: bool,
    /// The same for the button in the taskbar.
    has_badge: bool,
    shown_since: Option<Instant>,
}

impl SystemBackend {
    pub fn new(window: MainWindow) -> io::Result<Self> {
        let apo = Apo::detect();
        let (sender, pressed) = mpsc::channel();
        let press = move |shortcut| {
            let _ = sender.send(shortcut);
            // It may be hidden behind a game.
            window.pulse();
        };
        Ok(Self {
            engine: Engine::start()?,
            microphone: MicEngine::start(if crate::is_separate() {
                "Local"
            } else {
                "Global"
            })?,
            mixer: Mixer::start()?,
            keys: HotKeys::start(press)?,
            pressed,
            live: Arc::default(),
            filtering: false,
            apo,
            plugin: None,
            window,
            tray: Tray::start(window)?,
            logo: None,
            title: String::new(),
            is_marked: false,
            has_badge: false,
            shown_since: None,
        })
    }
}

impl SystemBackend {
    /// Windows needs a moment to make the button of a window that appears, and forgets
    /// the mark with it.
    fn update_badge(&mut self) {
        const MOMENT: Duration = Duration::from_millis(500);
        if self.window.is_hidden() {
            self.has_badge = false;
            self.shown_since = None;
            return;
        }
        let since = *self.shown_since.get_or_insert_with(Instant::now);
        if self.has_badge != self.is_marked && since.elapsed() >= MOMENT {
            self.has_badge = self.is_marked;
            // Only a picture. The tray shows it, too.
            let _ = self.window.set_badge(self.is_marked);
        }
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

impl Job for eq_audio::Installation {
    fn is_finished(&self) -> bool {
        eq_audio::Installation::is_finished(self)
    }

    fn finish(self: Box<Self>) -> Result<(), String> {
        eq_audio::Installation::finish(*self)
    }
}

impl Installation for eq_audio::Installation {
    fn step(&self) -> InstallStep {
        eq_audio::Installation::step(self)
    }
}

/// The audio service runs as another user, so it has to be a shared place.
fn plugin_dir() -> PathBuf {
    let base = [crate::DATA, "ProgramData"]
        .into_iter()
        .find_map(std::env::var_os);
    PathBuf::from(base.unwrap_or_else(|| r"C:\ProgramData".into())).join(crate::ID)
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

    fn look_for_apo(&mut self) -> bool {
        if self.apo.is_none() {
            self.apo = Apo::detect();
        }
        self.apo.is_some()
    }

    fn install_apo(&mut self) -> io::Result<Box<dyn Installation>> {
        Ok(Box::new(eq_audio::Installation::start()?))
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
            || (setup.profile.into_iter())
                .chain(setup.own.iter().map(|(_, profile)| profile))
                .any(|p| p.leveling > 0.0 || p.bands.iter().any(Band::is_dynamic));
        let mut result = Ok(());
        if needs_plugin && self.plugin.is_none() {
            let installed = if PLUGIN.is_empty() {
                Err(io::Error::other(tr(
                    "플러그인 없이 빌드된 버전입니다",
                    "This build has no plugin",
                )))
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

    fn open_releases(&self) -> io::Result<()> {
        shell_open(updates::PAGE)
    }

    fn ask_for_version(&self) -> Receiver<Option<Release>> {
        let (sender, receiver) = mpsc::channel();
        // Without a thread the sender is gone, which means no answer.
        let _ = std::thread::Builder::new()
            .name("eq-version".into())
            .spawn(move || sender.send(updates::latest()));
        receiver
    }

    fn fetch_update(&mut self, release: Release) -> io::Result<Box<dyn Update>> {
        Ok(Box::new(updates::fetch(release)?))
    }

    fn install_update(&mut self, in_background: bool) -> io::Result<()> {
        updates::install(in_background)
    }

    fn discard_update(&mut self) {
        updates::discard();
    }

    fn confirm_start(&mut self) {
        updates::confirm_start();
    }

    fn open_sound_settings(&self) -> io::Result<()> {
        shell_open("ms-settings:sound")
    }

    fn set_default_device(&mut self, id: &str) -> io::Result<()> {
        eq_audio::set_default_device(id)?;
        self.mixer.look_again();
        Ok(())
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

    fn set_keys(&mut self, settings: KeySettings) {
        self.keys.set(settings);
    }

    fn key_status(&self) -> KeyStatus {
        self.keys.status()
    }

    fn pressed_key(&mut self) -> Option<Shortcut> {
        self.pressed.try_recv().ok()
    }

    fn set_mute_sounds(&mut self, sounds: Option<MuteSounds>) {
        self.keys.set_mute_sounds(sounds);
    }

    fn toggle_mute(&mut self) {
        self.keys.toggle_mute();
    }

    fn record(&mut self, device: &str, sink: Sink) -> io::Result<Box<dyn Job>> {
        Ok(Box::new(self.microphone.record(device.into(), sink)?))
    }

    fn record_program(&mut self, name: &str, sink: Sink) -> io::Result<Box<dyn Job>> {
        Ok(Box::new(eq_audio::programs::record(name, sink)?))
    }

    fn read_sound(&self, path: &Path) -> Result<Vec<f32>, String> {
        // Twice as much as is used, as it may start with silence.
        eq_audio::file::read(path, 2.0 * crate::sounds::LONGEST)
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

    fn set_master(&mut self, level: Level) {
        self.mixer.set_master(level);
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

    fn has_animations(&self) -> bool {
        platform::has_animations()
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

    fn set_logo(&mut self, logo: Logo) {
        if self.logo.replace(logo) != Some(logo) {
            self.window.set_logo(logo);
            self.tray.set_logo(logo, self.is_marked);
            shortcut::show(logo);
        }
    }

    fn set_tray(&mut self, title: &str, is_muted: bool) {
        if self.is_marked != is_muted {
            self.is_marked = is_muted;
            self.tray.set_logo(self.logo.unwrap_or_default(), is_muted);
        }
        self.update_badge();
        if self.title != title {
            self.title = title.into();
            self.tray.set_title(title);
        }
    }

    fn explain_tray(&mut self) {
        self.tray.explain();
    }

    fn tray_command(&mut self) -> Option<TrayCommand> {
        self.tray.command()
    }

    fn waker(&self) -> Waker {
        let window = self.window;
        Arc::new(move || window.pulse())
    }

    fn place_menu(&mut self, at: [i32; 2], size: Vec2, edge: Edge) -> Option<ColorImage> {
        MenuWindow::find()?.place(at, size, edge).ok()
    }

    fn show_menu(&mut self) {
        if let Some(window) = MenuWindow::find() {
            window.show();
        }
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
            .set_title(tr(
                "게임 실행 파일 선택",
                "Choose the program file of the game",
            ))
            .add_filter(tr("실행 파일", "Programs"), &["exe"])
            .pick_file()
    }

    fn pick_sound(&self) -> Option<PathBuf> {
        let kinds = ["wav", "mp3", "m4a", "aac", "flac", "wma"];
        rfd::FileDialog::new()
            .set_title(tr("소리 파일 선택", "Choose a sound file"))
            .add_filter(tr("소리 파일", "Sound files"), &kinds)
            .pick_file()
    }

    fn pick_import(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title(tr("프리셋 가져오기", "Import preset"))
            .add_filter(
                tr(
                    "Equalizer APO / AutoEq 텍스트",
                    "Equalizer APO / AutoEq text",
                ),
                &["txt"],
            )
            .pick_file()
    }

    fn pick_export(&self, file_name: &str) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title(tr("프리셋 내보내기", "Export preset"))
            .add_filter(tr("Equalizer APO 텍스트", "Equalizer APO text"), &["txt"])
            .set_file_name(file_name)
            .save_file()
    }
}
