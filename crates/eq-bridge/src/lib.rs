//! Connects the microphone path inside the Windows audio engine to the app.
//!
//! Equalizer APO loads this library as a plugin into `audiodg.exe`. It only
//! moves samples through shared memory: the neural network runs in the app, so
//! neither its load nor a crash can affect the audio service. Without the app
//! the microphone passes through unchanged.
//!
//! The same library also raises quiet sounds on outputs and applies bands whose
//! gain depends on the sound. That is cheap, so it runs inside the audio engine and
//! works without the app.

/// Plugin parameter that makes an instance process the microphone.
pub const MICROPHONE: &str = "Mic";
/// Plugin parameter with the amount of leveling from zero to one.
pub const LEVELING: &str = "Level";
/// Plugin parameter that makes an instance tell the app that it is running.
pub const CHECK: &str = "Check";

pub mod dynamics;
mod lateness;
pub mod protocol;
mod role;
#[cfg_attr(not(windows), path = "shared_elsewhere.rs")]
pub mod shared;
mod stream;
mod vst;
