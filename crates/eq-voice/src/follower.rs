//! Runs the extractor on the live signal, in step with the noise suppression.

use realfft::num_complex::Complex32;

use crate::{
    NARROW_FRAME as HOP,
    decimator::Decimator,
    extractor::{Extractor, Voice},
    highpass::HighPass,
    stft::{Stft, hann, vorbis},
    suppressor::Suppressor,
};

/// The window covers two frames.
const WINDOW: usize = 2 * HOP;
/// Frames of the extractor.
const LONG: usize = Extractor::WINDOW;
const LONG_HOP: usize = LONG / 2;
/// Frames between the newest input and the output, the window included.
const BEHIND: usize = Suppressor::LOOKAHEAD + 2;

/// Follows one voice through the signal.
pub(crate) struct Follower {
    extractor: Extractor,
    voice: Box<Voice>,
    decimator: Decimator,
    high_pass: HighPass,
    long: Stft,
    short: Stft,
    /// Input at 16 kHz that the extractor has not finished with.
    input: Vec<f32>,
    mixed: Vec<Complex32>,
    kept: Vec<Complex32>,
    /// Overlapping output of the extractor and the sum of the windows in it. They
    /// start where the window of the current output frame starts.
    sum: Vec<f32>,
    weight: Vec<f32>,
    /// Where the next frame of the extractor goes.
    next: isize,
    frame: Vec<f32>,
    spectrum: Vec<Complex32>,
}

impl Follower {
    /// Bins of the output, up to 8 kHz.
    pub(crate) const BINS: usize = HOP + 1;
    /// The first outputs lack a part of the voice, because the follower has not
    /// heard the start of these frames.
    pub(crate) const INCOMPLETE: usize = BEHIND - 1;

    pub(crate) fn new(extractor: Extractor, voice: Box<Voice>) -> Self {
        const LENGTH: usize = (BEHIND + 1) * HOP + LONG;
        Self {
            extractor,
            voice,
            decimator: Decimator::new(),
            high_pass: HighPass::new(),
            long: Stft::new(hann(LONG)),
            short: Stft::new(vorbis(WINDOW)),
            input: Vec::with_capacity(LONG + HOP),
            mixed: vec![Complex32::ZERO; Extractor::BINS],
            kept: vec![Complex32::ZERO; Extractor::BINS],
            sum: vec![0.0; LENGTH],
            weight: vec![0.0; LENGTH],
            // The first input sample is this far behind the first output window.
            next: (BEHIND * HOP - Decimator::DELAY) as isize,
            frame: vec![0.0; WINDOW],
            spectrum: vec![Complex32::ZERO; Self::BINS],
        }
    }

    /// Replaces what is known about the voice and returns the old knowledge.
    pub(crate) fn set_voice(&mut self, voice: Box<Voice>) -> Box<Voice> {
        std::mem::replace(&mut self.voice, voice)
    }

    /// Takes a new frame of the microphone at 48 kHz. Returns the voice in the
    /// frame that the suppressor puts out now, with the same scale.
    pub(crate) fn run(&mut self, input: &[f32]) -> &[Complex32] {
        self.sum.copy_within(HOP.., 0);
        self.weight.copy_within(HOP.., 0);
        let end = self.sum.len() - HOP;
        self.sum[end..].fill(0.0);
        self.weight[end..].fill(0.0);
        self.next -= HOP as isize;
        let old = self.input.len();
        self.decimator.run(input, &mut self.input);
        self.high_pass.run(&mut self.input[old..]);
        while self.input.len() >= LONG {
            self.extract();
        }
        for (i, y) in self.frame.iter_mut().enumerate() {
            *y = self.sum[i] / self.weight[i].max(1e-3);
        }
        self.short.analyze(&self.frame, &mut self.spectrum);
        self.spectrum
            .iter_mut()
            .for_each(|x| *x *= Decimator::FACTOR as f32);
        &self.spectrum
    }

    /// Runs the extractor on the oldest frame of the input.
    fn extract(&mut self) {
        self.long.analyze(&self.input[..LONG], &mut self.mixed);
        self.input.drain(..LONG_HOP);
        self.extractor.run(&self.voice, &self.mixed, &mut self.kept);
        let mut frame = [0.0; LONG];
        self.long.synthesize(&self.kept, &mut frame);
        for (i, (x, w)) in frame.iter().zip(self.long.window()).enumerate() {
            // The part before the current window is over.
            if let Ok(at) = usize::try_from(self.next + i as isize) {
                self.sum[at] += x;
                self.weight[at] += w * w;
            }
        }
        self.next += LONG_HOP as isize;
    }
}
