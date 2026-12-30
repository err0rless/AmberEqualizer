//! Platform independent building blocks of the equalizer.
//!
//! * [`Profile`] describes *what* the equalizer should do.
//! * [`Processor`] applies a profile to interleaved stereo audio.
//! * [`PresetLibrary`] stores named profiles.
//! * [`storage`] keeps files safe while they are written.
//! * [`apo`] converts profiles from and to the Equalizer APO text format.

pub mod apo;
mod biquad;
mod detector;
mod leveler;
mod limiter;
pub mod measurement;
mod preset;
mod processor;
mod profile;
mod resampler;
mod spectrum;
pub mod storage;

pub use biquad::{Coeffs, Delay};
pub use detector::Follower;
pub use leveler::Leveler;
pub use limiter::Limiter;
pub use preset::{Category, Preset, PresetLibrary};
pub use processor::{Dynamics, Processor};
pub use profile::{Band, FilterKind, MAX_BANDS, Profile, ranges};
pub use resampler::{DriftController, Resampler};
pub use spectrum::Analyzer;

pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-9).log10()
}
