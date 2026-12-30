//! Microphone settings and everything that runs the voice engine.

mod enrollment;
#[cfg(any(windows, test))]
mod live;
mod test;

use eq_audio::HotKey;
use eq_voice::{LockState, VoiceConfig};
use serde::{Deserialize, Serialize};

use crate::sounds::MuteSound;

pub use enrollment::Enrollment;
#[cfg(windows)]
pub use live::Live;
pub use test::{Heard, TEST_SECONDS, Test, TestState};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Microphone {
    pub enabled: bool,
    /// Endpoint id, `None` follows the Windows default.
    pub device: Option<String>,
    pub voice: VoiceConfig,
    /// Mutes the microphone in all programs.
    pub mute_key: Option<HotKey>,
    /// What the key plays.
    pub mute_signal: MuteSound,
}

impl Default for Microphone {
    fn default() -> Self {
        Self {
            enabled: false,
            device: None,
            voice: VoiceConfig::default(),
            // Nothing else needs it, neither games nor Windows.
            mute_key: Some(HotKey::Pause),
            mute_signal: MuteSound::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoiceStatus {
    pub lock: LockState,
    /// The engine could not start, the microphone passes unfiltered.
    pub failed: bool,
    /// Seconds that the filter adds.
    pub delay: f32,
}
