//! Processes the microphone for all applications.
//!
//! The samples come from the bridge plugin inside Equalizer APO, see
//! `eq-bridge`. The processed signal goes back the same way.

#[cfg(windows)]
pub use service::{Factory, MicEngine};

/// Mono 48 kHz audio processing, such as voice isolation.
pub trait VoiceFilter: Send {
    /// Appends exactly as many samples to `output` as `input` has, apart from
    /// a constant delay at the start.
    fn process(&mut self, input: &[f32], output: &mut Vec<f32>);
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MicStatus {
    /// The filter crashed, the microphone passes unfiltered.
    pub failed: bool,
    /// Number of applications (or audio engine modes) using the microphone.
    pub streams: usize,
    /// Peaks since the last query, linear.
    pub input_peak: f32,
    pub output_peak: f32,
    /// How often sound was missing because the filter was not done in time, since
    /// the start.
    pub gaps: u64,
    /// Seconds that the exchange with the audio engine adds to those of the filter.
    pub delay: f32,
}

#[cfg(windows)]
mod recording;
#[cfg(windows)]
mod service;
#[cfg(all(windows, test))]
mod tests;
