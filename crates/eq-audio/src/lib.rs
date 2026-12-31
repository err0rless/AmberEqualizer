//! Gets the equalizer and the voice filter into the Windows audio path.
//!
//! There are two ways to do that for the equalizer:
//! * [`apo::Apo`] hands the curve to an installed Equalizer APO. It runs inside
//!   the Windows audio engine, so it adds no latency.
//! * [`Engine`] in [`Mode::Relay`] captures the default output, equalizes it
//!   with `eq-core` and plays it on another device. It needs no driver.
//!
//! [`MicEngine`] runs a [`VoiceFilter`] on the microphone, which it exchanges with
//! the `eq-bridge` plugin inside Equalizer APO.

pub mod apo;
#[cfg(windows)]
mod default_device;
#[cfg(windows)]
mod effects;
#[cfg(windows)]
mod engine;
#[cfg(windows)]
mod facts;
#[cfg(windows)]
pub mod file;
#[cfg(windows)]
mod installer;
#[cfg(windows)]
pub mod internet;
#[cfg(windows)]
mod keys;
mod mic;
#[cfg(windows)]
mod mixer;
#[cfg(windows)]
mod player;
#[cfg(windows)]
pub mod programs;
#[cfg(any(windows, test))]
mod rates;
#[cfg(windows)]
pub mod signature;
#[cfg(windows)]
mod sync;
#[cfg(windows)]
mod wasapi;

#[cfg(windows)]
pub use default_device::set_default_device;
#[cfg(windows)]
pub use engine::Engine;
#[cfg(windows)]
pub use facts::gather;
#[cfg(windows)]
pub use installer::Installation;
#[cfg(windows)]
pub use keys::HotKeys;
#[cfg(windows)]
pub use mic::{Factory, MicEngine};
pub use mic::{MicStatus, VoiceFilter};
#[cfg(windows)]
pub use mixer::Mixer;
#[cfg(windows)]
pub use player::play;
#[cfg(windows)]
pub use sync::Task;

/// Rate of all recordings and of the voice filter in Hz.
pub const RATE: u32 = 48_000;

/// An active playback or recording device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// Windows endpoint id, `{0.0.0.00000000}.{guid}`.
    pub id: String,
    pub name: String,
    pub is_default: bool,
    /// Equalizer APO is installed on this device.
    pub has_apo: bool,
}

impl Device {
    /// The unique part of the id, including the braces.
    pub fn guid(&self) -> &str {
        self.id.rsplit_once('.').map_or(&self.id, |(_, guid)| guid)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Only listen to the default output for the spectrum display.
    #[default]
    Monitor,
    /// Do nothing, as nobody sees the display.
    Idle,
    /// Play the equalized default output on the given device.
    Relay { output: Option<String> },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Starting,
    Idle,
    Monitoring,
    Relaying,
    /// Relay needs an output device to be chosen, or the chosen one is missing.
    NoOutput,
    /// The chosen output is the Windows default, relaying would feed back.
    SameDevice,
    NoDefaultDevice,
    /// Failed, will be retried.
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub state: State,
    /// Peak of the output since the last query, linear.
    pub peak: f32,
    /// Lowest limiter gain since the last query, linear.
    pub limiter_gain: f32,
    /// Estimated delay added by the relay.
    pub latency_ms: f32,
    /// How often the relay ran out of audio since it started, including pauses
    /// of the source. The hardware test checks it.
    pub rebuffers: u32,
}

/// A program that is playing or recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    /// Name of its file, like `game.exe`.
    pub program: String,
    /// [`Device::id`]
    pub device: String,
}

/// What may keep the sound from changing.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub playing: Vec<Use>,
    pub recording: Vec<Use>,
    /// Ids of devices on which Windows skips all effects, Equalizer APO included.
    pub effects_off: Vec<String>,
    /// Ids of devices on which Windows evens out the volume.
    pub evened_out: Vec<String>,
}

/// The volume of a program in Windows.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Level {
    /// From zero to one, as Windows shows it in percent.
    pub volume: f32,
    pub muted: bool,
}

/// Stands for the sounds of Windows itself in [`Channel::program`].
pub const SYSTEM_SOUNDS: &str = "";

/// A program that can play something on a device.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    /// Tells channels apart. The same program has one for each device, with a
    /// volume of its own.
    pub id: String,
    /// Name of its file, like `game.exe`.
    pub program: String,
    pub path: Option<std::path::PathBuf>,
    pub level: Level,
    /// Highest sample at the moment, before the volume.
    pub peak: f32,
    /// It is playing, or could at any moment.
    pub is_active: bool,
}

/// The volume of everything on the default output, which the keys of the keyboard change.
#[derive(Clone, Debug, PartialEq)]
pub struct Master {
    /// Name of the device.
    pub device: String,
    pub level: Level,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixerStatus {
    pub channels: Vec<Channel>,
    /// There is none without an output.
    pub master: Option<Master>,
    /// Programs that use a microphone.
    pub recording: Vec<String>,
    /// Everything here is new enough to contain all changes.
    pub is_settled: bool,
}

/// A key that works in all programs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotKey {
    Pause,
    ScrollLock,
    F8,
    F9,
    F10,
    /// Keyboards lack these four, but buttons of a mouse can stand for them.
    F13,
    F14,
    F15,
    F16,
    CtrlAltM,
    CtrlAltN,
    CtrlAltE,
    CtrlAltO,
}

impl HotKey {
    /// Keys that fit any shortcut.
    pub const ALL: [Self; 9] = [
        Self::Pause,
        Self::ScrollLock,
        Self::F8,
        Self::F9,
        Self::F10,
        Self::F13,
        Self::F14,
        Self::F15,
        Self::F16,
    ];

    /// As it is printed on keyboards.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pause => "Pause",
            Self::ScrollLock => "Scroll Lock",
            Self::F8 => "F8",
            Self::F9 => "F9",
            Self::F10 => "F10",
            Self::F13 => "F13",
            Self::F14 => "F14",
            Self::F15 => "F15",
            Self::F16 => "F16",
            Self::CtrlAltM => "Ctrl + Alt + M",
            Self::CtrlAltN => "Ctrl + Alt + N",
            Self::CtrlAltE => "Ctrl + Alt + E",
            Self::CtrlAltO => "Ctrl + Alt + O",
        }
    }
}

/// What a key can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    /// Mutes the microphone in all programs.
    Mute,
    /// Turns noise removal on or off.
    Noise,
    Equalizer,
    /// Goes on to the next output.
    Output,
}

impl Shortcut {
    pub const ALL: [Self; 4] = [Self::Mute, Self::Noise, Self::Equalizer, Self::Output];

    /// A key that only this one offers, by its first letter in English.
    pub fn letter(self) -> HotKey {
        match self {
            Self::Mute => HotKey::CtrlAltM,
            Self::Noise => HotKey::CtrlAltN,
            Self::Equalizer => HotKey::CtrlAltE,
            Self::Output => HotKey::CtrlAltO,
        }
    }
}

/// What the key for muting plays when the microphone is off, and when it is on again.
pub type MuteSounds = [std::sync::Arc<Vec<f32>>; 2];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeySettings {
    /// [`Device::id`] of the microphone to mute.
    pub microphone: Option<String>,
    /// In the order of [`Shortcut::ALL`].
    pub keys: [Option<HotKey>; 4],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyStatus {
    /// The microphone is muted, by this app or by anyone else.
    pub is_muted: bool,
    /// Other programs use the keys of these.
    pub taken: Vec<Shortcut>,
}

/// What an installation of Equalizer APO is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InstallStep {
    /// The finished part, from 0 to 1.
    Downloading(f32),
    /// Windows asks for administrator rights, then the user chooses devices in the tool of
    /// Equalizer APO.
    ChoosingDevices,
}

/// How often [`MixerStatus`] is renewed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pace {
    #[default]
    Off,
    Slow,
    /// Often enough for a level display.
    Fast,
}
