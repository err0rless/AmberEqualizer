//! The connection between the UI and the system, replaceable for tests.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use eframe::egui::{ColorImage, Vec2};
use eq_audio::apo::Setup;
use eq_audio::{
    Device, Facts, InstallStep, KeySettings, KeyStatus, Level, MicStatus, MixerStatus, Mode,
    MuteSounds, Pace, Shortcut, Status,
};
use eq_core::Profile;
use eq_voice::VoiceConfig;

use crate::logo::Logo;
use crate::updates::Release;
use crate::voice::VoiceStatus;

/// Receives 48 kHz audio on another thread until it returns false.
pub type Sink = Box<dyn FnMut(&[f32]) -> bool + Send>;

/// A recording or playback in the background. Dropping it stops it.
pub trait Job {
    fn is_finished(&self) -> bool;
    /// Waits for the end and tells what went wrong.
    fn finish(self: Box<Self>) -> Result<(), String>;
}

/// Equalizer APO is being installed. Dropping it stops the download.
pub trait Installation: Job {
    fn step(&self) -> InstallStep;
}

/// A new version of this app is being downloaded. Dropping it stops that.
pub trait Update: Job {
    /// The finished part, from 0 to 1.
    fn done(&self) -> f32;
}

/// From the icon in the notification area and its menu.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum TrayCommand {
    /// Show the menu at this place of the screen, in pixels.
    Menu([i32; 2]),
    Open,
    Equalizer,
    Microphone,
    /// Mute the microphone, or end that.
    Mute,
    Preset(String),
    Quit,
    /// Windows shuts down, so there is no time for questions.
    EndNow,
}

/// Runs the app once more, even while its window is hidden.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// What the window of the menu has around the menu, in points.
#[derive(Clone, Copy)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Edge {
    pub width: f32,
    /// Of the corners of the window.
    pub radius: f32,
}

/// By this name the backend finds the window of the menu.
pub const MENU_TITLE: &str = "AmberEQ menu";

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
    /// Looks for Equalizer APO again, returns whether it is there now.
    fn look_for_apo(&mut self) -> bool;
    /// Downloads and runs its installer.
    fn install_apo(&mut self) -> io::Result<Box<dyn Installation>>;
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
    /// Where a newer version of this app can be downloaded.
    fn open_releases(&self) -> io::Result<()>;
    /// Asks for the latest version of this app. The answer is empty if that was not
    /// possible.
    fn ask_for_version(&self) -> Receiver<Option<Release>>;
    /// Downloads a version and checks that it is genuine.
    fn fetch_update(&mut self, release: Release) -> io::Result<Box<dyn Update>>;
    /// Puts the downloaded version in the place of this one. It starts once the app has
    /// closed.
    fn install_update(&mut self, in_background: bool) -> io::Result<()>;
    /// Deletes the downloaded version.
    fn discard_update(&mut self);
    /// Tells the version that has started this one that it works.
    fn confirm_start(&mut self);
    fn open_sound_settings(&self) -> io::Result<()>;
    /// Makes the output or microphone with this endpoint id the default of Windows.
    fn set_default_device(&mut self, id: &str) -> io::Result<()>;

    fn microphones(&self) -> Vec<Device>;
    fn mic_status(&self) -> (MicStatus, VoiceStatus);
    /// Filters the microphone with these settings, `None` stops that.
    fn set_voice(&mut self, config: Option<&VoiceConfig>);
    /// Keys that work in all programs.
    fn set_keys(&mut self, settings: KeySettings);
    fn key_status(&self) -> KeyStatus;
    /// A key that was pressed since the last call, except for the one that mutes the
    /// microphone.
    fn pressed_key(&mut self) -> Option<Shortcut>;
    /// What that one plays.
    fn set_mute_sounds(&mut self, sounds: Option<MuteSounds>);
    /// Mutes the microphone in all programs, or stops that.
    fn toggle_mute(&mut self);
    /// Records the unprocessed microphone with the given endpoint id.
    fn record(&mut self, device: &str, sink: Sink) -> io::Result<Box<dyn Job>>;
    /// Records what a program plays as interleaved stereo at 48 kHz.
    fn record_program(&mut self, name: &str, sink: Sink) -> io::Result<Box<dyn Job>>;
    /// Reads the start of a sound file as mono 48 kHz audio.
    fn read_sound(&self, path: &Path) -> Result<Vec<f32>, String>;
    /// Plays mono 48 kHz audio.
    fn play(&mut self, audio: Arc<Vec<f32>>) -> io::Result<Box<dyn Job>>;

    /// Volumes of programs as of the last look, see [`Pace`].
    fn mixer(&self) -> MixerStatus;
    fn set_mixer_pace(&mut self, pace: Pace);
    /// Takes the id of the channel.
    fn set_volume(&mut self, channel: &str, level: Level);
    /// Changes the volume of the default output.
    fn set_master(&mut self, level: Level);
    /// Reads name and icon from the file of a program.
    fn look_at(&self, path: &Path) -> Look;

    /// Whether the app starts together with Windows.
    fn autostart(&self) -> bool;
    fn set_autostart(&mut self, on: bool) -> io::Result<()>;

    /// Whether the user wants to see animations.
    fn has_animations(&self) -> bool;
    /// The window is closed, only the icon in the notification area is left.
    fn is_hidden(&self) -> bool;
    fn hide(&mut self);
    /// Shows the window in front of the others.
    fn reveal(&mut self);
    /// The logo in the title bar, the taskbar and the notification area.
    fn set_logo(&mut self, logo: Logo);
    /// What the icon says about itself, and whether the icons show that the microphone is muted.
    fn set_tray(&mut self, title: &str, is_muted: bool);
    /// Points at the icon.
    fn explain_tray(&mut self);
    fn tray_command(&mut self) -> Option<TrayCommand>;
    fn waker(&self) -> Waker;
    /// Puts the window of the menu, which is still hidden, next to this place and lets it
    /// paint. `size` is that of the menu alone. Returns what lies behind the window, or
    /// `None` as long as there is none.
    fn place_menu(&mut self, at: [i32; 2], size: Vec2, edge: Edge) -> Option<ColorImage>;
    /// Lets the user see it and use it.
    fn show_menu(&mut self);

    /// Names of the files of all running programs.
    fn running_programs(&self) -> Vec<String>;
    fn open_programs(&self) -> Vec<OpenProgram>;
    fn pick_program(&self) -> Option<PathBuf>;

    fn pick_sound(&self) -> Option<PathBuf>;
    fn pick_import(&self) -> Option<PathBuf>;
    fn pick_export(&self, file_name: &str) -> Option<PathBuf>;
}

#[cfg(windows)]
pub use system::SystemBackend;
#[cfg(windows)]
mod system;

#[cfg(any(test, not(windows)))]
pub mod demo;
