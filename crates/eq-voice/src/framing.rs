//! Cuts the incoming audio into frames.

use crate::FRAME;

#[derive(Default)]
pub(crate) struct Framing {
    /// Samples that do not fill a frame yet.
    input: Vec<f32>,
}

impl Framing {
    /// Takes any amount of audio and hands out every frame that is complete.
    pub(crate) fn run(&mut self, samples: &[f32], mut take: impl FnMut(&[f32])) {
        // A single bad sample would stay in the memory of the networks forever.
        let good = |x: &f32| {
            if x.is_finite() {
                x.clamp(-8.0, 8.0)
            } else {
                0.0
            }
        };
        self.input.extend(samples.iter().map(good));
        let frames = self.input.chunks_exact(FRAME);
        let used = self.input.len() - frames.remainder().len();
        frames.for_each(&mut take);
        self.input.drain(..used);
    }
}
