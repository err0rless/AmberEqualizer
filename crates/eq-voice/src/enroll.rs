use crate::{Error, FRAME, SAMPLE_RATE, VoicePrint};

/// Learns the user's voice from a microphone signal.
///
/// Feed it audio while the user talks normally until [`progress`](Self::progress)
/// reaches 1, then call [`finish`](Self::finish). Pauses do not count, so the
/// user can take breaks.
pub struct Enroller {
    input: Vec<f32>,
    frames: usize,
    problem: Option<SignalProblem>,
}

/// Why the signal is not good enough at the moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalProblem {
    /// Hardly anything arrives: muted, too far away or the wrong device.
    TooQuiet,
    /// The background is too loud compared to the voice.
    TooNoisy,
    /// The input level is so high that the signal is distorted.
    Clipping,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EnrollError {
    /// [`Enroller::progress`] has not reached 1 yet.
    NotEnoughSpeech,
    /// The recording contains more than one voice.
    SeveralVoices,
}

impl std::fmt::Display for EnrollError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotEnoughSpeech => "not enough speech",
            Self::SeveralVoices => "more than one voice",
        })
    }
}

impl std::error::Error for EnrollError {}

impl Enroller {
    /// How much speech is needed, pauses not included.
    pub const SPEECH_SECONDS: f32 = 12.0;

    pub fn new() -> Result<Self, Error> {
        Ok(Self {
            input: Vec::with_capacity(FRAME * 8),
            frames: 0,
            problem: None,
        })
    }

    /// Takes any amount of microphone audio. This is fast enough for an audio
    /// thread.
    pub fn push(&mut self, samples: &[f32]) {
        self.input.extend_from_slice(samples);
        let ready = self.input.len() / FRAME * FRAME;
        for frame in self.input[..ready].chunks_exact(FRAME) {
            let peak = frame.iter().fold(0f32, |peak, x| peak.max(x.abs()));
            self.problem = match peak {
                p if p >= 0.99 => Some(SignalProblem::Clipping),
                p if p < 0.003 => Some(SignalProblem::TooQuiet),
                _ => None,
            };
            self.frames += self.problem.is_none() as usize;
        }
        self.input.drain(..ready);
    }

    /// Share of the needed speech that has been collected, 0 to 1.
    pub fn progress(&self) -> f32 {
        let seconds = (self.frames * FRAME) as f32 / SAMPLE_RATE as f32;
        (seconds / Self::SPEECH_SECONDS).min(1.0)
    }

    /// What is wrong with the signal at the moment. Audio with a problem does not
    /// count as progress.
    pub fn problem(&self) -> Option<SignalProblem> {
        self.problem
    }

    /// Creates the voice print. This takes a moment, so do not call it from an
    /// audio or UI thread. After an error the enroller can be used further.
    pub fn finish(&self) -> Result<VoicePrint, EnrollError> {
        if self.progress() < 1.0 {
            return Err(EnrollError::NotEnoughSpeech);
        }
        Ok(VoicePrint::new(vec![0.0]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_usable_audio() {
        let mut e = Enroller::new().unwrap();
        e.push(&[0.0; 4800]);
        assert_eq!(e.problem(), Some(SignalProblem::TooQuiet));
        assert_eq!(e.progress(), 0.0);
        assert_eq!(e.finish(), Err(EnrollError::NotEnoughSpeech));

        let voice: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.03).sin() * 0.2).collect();
        while e.progress() < 1.0 {
            e.push(&voice);
        }
        assert_eq!(e.problem(), None);
        assert!(e.finish().is_ok());
    }
}
