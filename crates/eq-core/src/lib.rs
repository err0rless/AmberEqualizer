//! Platform independent building blocks of the equalizer.
//!
//! * [`Profile`] describes *what* the equalizer should do.
//! * [`Processor`] applies a profile to interleaved stereo audio.
//! * [`PresetLibrary`] stores named profiles.
//! * [`tr`] picks a text in the language of the user.
//! * [`storage`] keeps files safe while they are written.
//! * [`apo`] converts profiles from and to the Equalizer APO text format.

pub mod apo;
mod biquad;
mod detector;
mod envelope;
mod lang;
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
pub use lang::{Language, language, set_language, set_own_language, tr};
pub use leveler::Leveler;
pub use limiter::Limiter;
pub use preset::{Category, Preset, PresetLibrary};
pub use processor::{Dynamics, Processor};
pub use profile::{Band, FilterKind, MAX_BANDS, MAX_CORRECTION, Profile, ranges};
pub use resampler::{DriftController, Resampler};
pub use spectrum::Analyzer;

pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-9).log10()
}

/// How far a one pole filter moves with each step if it needs this many of them.
fn weight(steps: f32) -> f32 {
    1.0 - (-1.0 / steps).exp()
}

/// Mutes samples that are no numbers or absurdly large. Even one of them would stay
/// in a filter for good.
pub fn remove_invalid(samples: &mut [f32]) {
    const LARGEST: f32 = 1e6;
    let is_valid = |x: &f32| (-LARGEST..=LARGEST).contains(x);
    for x in samples.iter_mut().filter(|x| !is_valid(x)) {
        *x = 0.0;
    }
}
