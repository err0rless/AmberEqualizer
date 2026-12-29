//! Connects the microphone path inside the Windows audio engine to the app.
//!
//! Equalizer APO loads this library as a plugin into `audiodg.exe`. It only
//! moves samples through shared memory: the neural network runs in the app, so
//! neither its load nor a crash can affect the audio service. Without the app
//! the microphone passes through unchanged.

pub mod protocol;
#[cfg(windows)]
pub mod shared;
#[cfg_attr(not(windows), allow(dead_code))]
mod stream;
#[cfg(windows)]
mod vst;
