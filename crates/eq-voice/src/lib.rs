//! Cleans up a microphone signal so that only the user's voice is left.
//!
//! * [`VoiceProcessor`] removes noise from a live signal. With the speaker lock
//!   it also holds back voices that are not the user's. [`process_recording`] does
//!   the same with a recording.
//! * [`VoiceConfig`] describes what the processor should do.
//! * [`Enroller`] listens to the user once and creates the [`VoicePrint`] that
//!   the speaker lock needs.
//! * [`Assessment`] tells what is good and bad about a microphone signal.
//!
//! All audio is mono at [`SAMPLE_RATE`].

mod assessment;
mod config;
mod decimator;
mod denoiser;
mod ecapa;
mod encoder;
mod enroll;
mod extractor;
mod finisher;
mod follower;
mod framing;
mod helper;
mod highpass;
mod judge;
mod level;
mod lock;
#[cfg(test)]
mod memory;
mod models;
mod nn;
mod print;
mod processor;
mod signals;
mod speaker;
mod stft;
mod suppressor;

pub use assessment::Assessment;
pub use config::{Tone, VoiceConfig};
pub use enroll::{EnrollError, Enroller, SignalProblem};
pub use finisher::Learned;
pub use lock::LockState;
pub use print::VoicePrint;
pub use processor::{LATENCY, VoiceProcessor, process_recording};
pub use signals::demo_speech;

pub const SAMPLE_RATE: u32 = 48_000;

/// Audio is processed in frames of this many samples, 10 ms.
pub const FRAME: usize = 480;

/// Samples of a frame at 16 kHz, the rate of the networks that know voices.
pub(crate) const NARROW_FRAME: usize = FRAME / decimator::Decimator::FACTOR;

/// The processor could not be started.
#[derive(Debug)]
pub struct Error(String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}
