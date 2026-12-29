//! Platform independent building blocks of the equalizer.
//!
//! * [`Profile`] describes *what* the equalizer should do.
//! * [`Processor`] applies a profile to interleaved stereo audio.
//! * [`PresetLibrary`] stores named profiles.
//! * [`apo`] converts profiles from and to the Equalizer APO text format.

pub mod apo;
mod biquad;
mod leveler;
mod limiter;
mod preset;
mod processor;
mod profile;
mod resampler;
mod spectrum;

pub use biquad::Coeffs;
pub use leveler::Leveler;
pub use limiter::Limiter;
pub use preset::{
    Category, LibraryError, Preset, PresetLibrary, factory_presets, read_json, set_aside,
    write_json,
};
pub use processor::Processor;
pub use profile::{Band, FilterKind, MAX_BANDS, Profile, ranges};
pub use resampler::{DriftController, Resampler};
pub use spectrum::Analyzer;

pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-9).log10()
}
