//! Tells voices apart: speech of the same speaker gives similar vectors.

use crate::{
    ecapa::Ecapa,
    nn::{Linear, Weights, kernels},
};

const EPSILON: f32 = 1e-7;

/// What a voice sounds like, as a direction in space.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fingerprint([f32; Self::LEN]);

impl Fingerprint {
    pub(crate) const LEN: usize = 192;

    /// From any vector that is not zero.
    pub(crate) fn new(mut direction: [f32; Self::LEN]) -> Self {
        let length = direction.iter().map(|x| x * x).sum::<f32>().sqrt();
        direction.iter_mut().for_each(|x| *x /= length.max(EPSILON));
        Self(direction)
    }

    /// 1 for the same voice in the same words, around 0 for strangers.
    pub(crate) fn similarity(&self, other: &Self) -> f32 {
        self.0.iter().zip(&other.0).map(|(a, b)| a * b).sum()
    }
}

pub(crate) struct SpeakerNet {
    ecapa: Ecapa,
    join: Linear,
    attention: [Linear; 2],
    out: Linear,
}

impl SpeakerNet {
    pub(crate) fn new(weights: &Weights) -> Self {
        Self {
            ecapa: Ecapa::new(weights),
            join: weights.linear("join"),
            attention: ["attention0", "attention1"].map(|name| weights.linear(name)),
            out: weights.linear("out"),
        }
    }

    /// Takes speech at 16 kHz without pauses.
    pub(crate) fn run(&self, speech: &[f32]) -> Fingerprint {
        let blocks = self.ecapa.run(speech);
        let frames = blocks[0].len() / Ecapa::CHANNELS;
        let mut joined = Vec::with_capacity(frames * self.join.inputs());
        for t in 0..frames {
            for block in &blocks {
                joined.extend_from_slice(&block[t * Ecapa::CHANNELS..(t + 1) * Ecapa::CHANNELS]);
            }
        }
        let channels = self.join.outputs();
        let mut x = vec![0.0; frames * channels];
        self.join.run(&joined, &mut x);
        kernels::relu(&mut x);

        // Every channel picks its own frames, knowing the whole recording.
        let even = vec![1.0 / frames as f32; frames * channels];
        let (mean, mut deviation) = moments(&x, &even, channels);
        let unbiased = frames as f32 / (frames as f32 - 1.0).max(1.0);
        for d in &mut deviation {
            *d = (*d * unbiased + EPSILON).sqrt();
        }
        let mut wide = Vec::with_capacity(frames * 3 * channels);
        for x in x.chunks_exact(channels) {
            wide.extend_from_slice(x);
            wide.extend_from_slice(&mean);
            wide.extend_from_slice(&deviation);
        }
        let mut few = vec![0.0; frames * self.attention[0].outputs()];
        self.attention[0].run(&wide, &mut few);
        kernels::tanh(&mut few);
        let mut weights = vec![0.0; frames * channels];
        self.attention[1].run(&few, &mut weights);
        let mut column = vec![0.0; frames];
        for c in 0..channels {
            for (t, y) in column.iter_mut().enumerate() {
                *y = weights[t * channels + c];
            }
            kernels::softmax(&mut column);
            for (t, y) in column.iter().enumerate() {
                weights[t * channels + c] = *y;
            }
        }
        let (mut statistics, variance) = moments(&x, &weights, channels);
        statistics.extend(variance.iter().map(|v| v.max(EPSILON).sqrt()));

        let mut out = [0.0; Fingerprint::LEN];
        self.out.run(&statistics, &mut out);
        Fingerprint::new(out)
    }
}

/// Weighted mean and variance of every channel.
fn moments(x: &[f32], weights: &[f32], channels: usize) -> (Vec<f32>, Vec<f32>) {
    let mut mean = vec![0.0; channels];
    let mut square = vec![0.0; channels];
    for (x, w) in x.chunks_exact(channels).zip(weights.chunks_exact(channels)) {
        for c in 0..channels {
            mean[c] += w[c] * x[c];
            square[c] += w[c] * x[c] * x[c];
        }
    }
    for (s, m) in square.iter_mut().zip(&mean) {
        *s -= m * m;
    }
    (mean, square)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{models, signals};

    #[test]
    #[cfg_attr(debug_assertions, ignore = "the networks need an optimised build")]
    fn works_like_the_original() {
        let network = SpeakerNet::new(&Weights::new(models::SPEAKER));
        let fingerprint = network.run(&signals::voice(3.0, 16_000.0));
        // From the original network, run by another engine.
        let expected = [0.0429, 0.0715, -0.0319, -0.0379, -0.0012, -0.0481];
        for (x, expected) in fingerprint.0.iter().zip(expected) {
            assert!((x - expected).abs() < 0.01, "{x} instead of {expected}");
        }
    }
}
