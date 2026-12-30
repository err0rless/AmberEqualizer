//! Keeps one enrolled voice and removes everything else, on speech at 16 kHz.
//!
//! The network is a causal band-split RNN. It sees a spectrum every 16 ms, looks
//! up what is similar to it in a few seconds of the enrolled voice, and returns a
//! complex gain for every frequency.

use realfft::num_complex::Complex32;

use crate::nn::{Aligned, BiRnn, Cell, Linear, Lstm, Norm, Weights, kernels, pad};

const CHANNELS: usize = 64;
/// Widths of the bands from low to high frequencies. There are 15, 10, 5, 1 and 1
/// of them.
const BANDS: [usize; 5] = [3, 6, 16, 64, 8];
const ROWS: usize = 32;
const HEADS: usize = 2;
const HEAD: usize = CHANNELS / HEADS;

pub(crate) struct Extractor {
    enter: Vec<BandEntry>,
    query: Linear,
    fuse: Linear,
    layers: Vec<Layer>,
    leave: Vec<BandExit>,
    /// Real part, imaginary part and the similar part of the enrolled voice.
    input: [Vec<f32>; 3],
    magnitude: Vec<f32>,
    found: Aligned<f32>,
    scores: Vec<f32>,
    rows: Vec<f32>,
    queries: Vec<f32>,
    context: Vec<f32>,
    fused: Vec<f32>,
}

/// What the network knows about the enrolled voice.
pub(crate) struct Voice {
    /// Spectra of the enrolled speech with unit length, for the lookup by
    /// similarity and as rows of `PADDED`.
    similarity: Linear,
    spectra: Aligned<f32>,
    /// For every band and head one key and one value for a few frames each.
    keys: Vec<Linear>,
    values: Aligned<f32>,
}

/// A few seconds of the enrolled voice.
pub(crate) struct EncodedPhrase {
    /// Spectra with unit length, one after the other.
    pub(crate) spectra: Vec<f32>,
    /// For every band the channels of one frame after the other.
    pub(crate) keys: Vec<Vec<f32>>,
    pub(crate) values: Vec<Vec<f32>>,
}

impl Voice {
    pub(crate) fn new<'a>(phrases: impl Iterator<Item = &'a EncodedPhrase> + Clone) -> Self {
        let spectra: Vec<f32> = phrases.clone().flat_map(|p| &p.spectra).copied().collect();
        let frames = spectra.len() / Extractor::BINS;
        // Picks the channels of one head from every frame.
        let head = |all: &[f32], head: usize| -> Vec<f32> {
            all.chunks_exact(CHANNELS)
                .flat_map(|frame| &frame[head * HEAD..(head + 1) * HEAD])
                .copied()
                .collect()
        };
        let mut keys = Vec::new();
        let mut values: Vec<f32> = Vec::new();
        // Neighbouring frames are nearly the same. Their mean gives the same result
        // with a fraction of the work.
        const MERGED: usize = 3;
        let mean = |x: Vec<f32>| -> Vec<f32> {
            x.chunks(HEAD * MERGED)
                .flat_map(|group| {
                    let n = group.len() / HEAD;
                    (0..HEAD).map(move |c| group[c..].iter().step_by(HEAD).sum::<f32>() / n as f32)
                })
                .collect()
        };
        for (row, h) in (0..ROWS).flat_map(|row| (0..HEADS).map(move |h| (row, h))) {
            let all: Vec<f32> = phrases
                .clone()
                .flat_map(|p| mean(head(&p.keys[row], h)))
                .collect();
            let frames = all.len() / HEAD;
            keys.push(Linear::new(HEAD, frames, &all, &vec![0.0; frames]));
            values.extend(phrases.clone().flat_map(|p| mean(head(&p.values[row], h))));
        }
        Self {
            similarity: Linear::new(Extractor::BINS, frames, &spectra, &vec![0.0; frames]),
            spectra: pad(&spectra, Extractor::BINS),
            keys,
            values: Aligned::new(&values),
        }
    }
}

/// Normalisation and projection of one band.
struct BandEntry {
    norm: Norm,
    layer: Linear,
    width: usize,
}

/// Turns the channels of one band into complex gains.
struct BandExit {
    norm: Norm,
    layers: [Linear; 3],
    hidden: [Vec<f32>; 2],
    gains: Vec<f32>,
}

struct Layer {
    time_norm: Norm,
    time: Lstm,
    time_fc: Linear,
    state: Vec<f32>,
    band_norm: Norm,
    band: BiRnn<Lstm>,
    band_fc: Linear,
}

impl Extractor {
    /// Bins of a spectrum: 32 ms frames at 16 kHz.
    pub(crate) const WINDOW: usize = 512;
    pub(crate) const BINS: usize = Self::WINDOW / 2 + 1;
    const PADDED: usize = Self::BINS.next_multiple_of(16);
    const EPSILON: f32 = 1.192_092_9e-7;

    pub(crate) fn new(weights: &Weights) -> Self {
        let mut enter = Vec::new();
        let mut leave = Vec::new();
        let first = weights.linears("mask.1").into_iter();
        let second = weights.linears("mask.2").into_iter();
        let mut deep = first.zip(second);
        for (group, width) in BANDS.into_iter().enumerate() {
            let layers = weights.linears(&format!("band{group}"));
            let gains = weights.linears(&format!("mask.3.{group}"));
            for (i, (layer, last)) in layers.into_iter().zip(gains).enumerate() {
                let row = leave.len();
                let (one, two) = deep.next().unwrap();
                enter.push(BandEntry {
                    norm: Norm::nth(weights, &format!("band{group}.norm"), i, Self::EPSILON),
                    layer,
                    width,
                });
                leave.push(BandExit {
                    norm: Norm::nth(weights, "mask.norm", row, Self::EPSILON),
                    hidden: [vec![0.0; one.outputs()], vec![0.0; two.outputs()]],
                    gains: vec![0.0; 4 * width],
                    layers: [one, two, last],
                });
            }
        }
        Self {
            enter,
            query: weights.linear("query"),
            fuse: weights.linear("fuse"),
            layers: (0..)
                .map(|i| format!("layer{i}"))
                .take_while(|name| weights.has(&format!("{name}.time.w")))
                .map(|name| Layer::new(weights, &name))
                .collect(),
            leave,
            input: std::array::from_fn(|_| vec![0.0; Self::BINS]),
            magnitude: vec![0.0; Self::BINS],
            found: Aligned::zeroed(Self::PADDED),
            scores: Vec::with_capacity(4096),
            rows: vec![0.0; ROWS * CHANNELS],
            queries: vec![0.0; ROWS * CHANNELS],
            context: vec![0.0; ROWS * CHANNELS],
            fused: vec![0.0; ROWS * CHANNELS],
        }
    }

    /// Runs once and forgets it. The first run takes all the memory that the layers
    /// need, which would hold up the audio thread.
    pub(crate) fn warm_up(&mut self, voice: &Voice) {
        let silence = [Complex32::ZERO; Self::BINS];
        self.run(voice, &silence, &mut silence.clone());
        for layer in &mut self.layers {
            layer.state.fill(0.0);
        }
    }

    pub(crate) fn run(&mut self, voice: &Voice, spectrum: &[Complex32], out: &mut [Complex32]) {
        self.look_up(voice, spectrum);
        let mut start = 0;
        let mut joined = [0.0; 3 * 64];
        for (band, row) in self.enter.iter().zip(self.rows.chunks_exact_mut(CHANNELS)) {
            let joined = &mut joined[..3 * band.width];
            for (part, x) in joined.chunks_exact_mut(band.width).zip(&self.input) {
                part.copy_from_slice(&x[start..start + band.width]);
            }
            band.norm.rows(joined);
            band.layer.run(joined, row);
            start += band.width;
        }
        self.attend(voice);
        for layer in &mut self.layers {
            layer.run(&mut self.rows, &mut self.fused);
        }
        let mut start = 0;
        for (band, row) in self
            .leave
            .iter_mut()
            .zip(self.rows.chunks_exact_mut(CHANNELS))
        {
            let gains = band.run(row);
            let width = gains.len() / 2;
            let (re, im) = gains.split_at(width);
            for f in 0..width {
                out[start + f] = spectrum[start + f] * Complex32::new(re[f], im[f]);
            }
            start += width;
        }
    }

    /// Finds the part of the spectrum that resembles the enrolled voice.
    fn look_up(&mut self, voice: &Voice, spectrum: &[Complex32]) {
        let [re, im, similar] = &mut self.input;
        let mut power = 0.0;
        for (f, x) in spectrum.iter().enumerate() {
            (re[f], im[f]) = (x.re, x.im);
            similar[f] = x.norm();
            power += x.norm_sqr();
        }
        let scale = 1.0 / power.sqrt().max(1e-12);
        self.magnitude.copy_from_slice(similar);
        similar.iter_mut().for_each(|x| *x *= scale);
        self.scores.resize(voice.similarity.outputs(), 0.0);
        voice.similarity.run(similar, &mut self.scores);
        kernels::softmax(&mut self.scores);
        self.found.fill(0.0);
        kernels::add_weighted(&mut self.found, Self::PADDED, &self.scores, &voice.spectra);
        similar.copy_from_slice(&self.found[..Self::BINS]);
        let dot = |y: &[f32]| {
            let mut sum = [0.0];
            kernels::dots(&mut sum, similar, 1, y);
            sum[0]
        };
        let scale = dot(&self.magnitude) / dot(similar).max(1e-24);
        similar.iter_mut().for_each(|x| *x *= scale);
    }

    /// Scales every channel by what the enrolled speech says about it.
    fn attend(&mut self, voice: &Voice) {
        self.query.run(&self.rows, &mut self.queries);
        // Heads that are computed side by side.
        const GROUP: usize = 4;
        let merged = voice.keys[0].outputs();
        self.scores.resize(GROUP * merged, 0.0);
        self.context.fill(0.0);
        let queries = self.queries.chunks_exact(GROUP * HEAD);
        let context = self.context.chunks_exact_mut(GROUP * HEAD);
        let keys = voice.keys.chunks_exact(GROUP);
        let values = voice.values.chunks_exact(GROUP * HEAD * merged);
        for (((queries, context), keys), values) in queries.zip(context).zip(keys).zip(values) {
            let scores = self.scores.chunks_exact_mut(merged);
            for ((query, keys), scores) in queries.chunks_exact(HEAD).zip(keys).zip(scores) {
                keys.run(query, scores);
                kernels::softmax(scores);
            }
            kernels::add_weighted(context, HEAD, &self.scores, values);
        }
        self.fuse.run(&self.context, &mut self.fused);
        kernels::multiply(&mut self.rows, &self.fused);
    }
}

impl Layer {
    fn new(weights: &Weights, name: &str) -> Self {
        let time = Lstm::new(weights, &format!("{name}.time"));
        Self {
            time_norm: Norm::new(weights, &format!("{name}.time_norm"), 1e-5),
            time_fc: weights.linear(&format!("{name}.time_fc")),
            state: vec![0.0; ROWS * time.state()],
            time,
            band_norm: Norm::new(weights, &format!("{name}.band_norm"), 1e-5),
            band: BiRnn::new(weights, &format!("{name}.band")),
            band_fc: weights.linear(&format!("{name}.band_fc")),
        }
    }

    fn run(&mut self, rows: &mut [f32], step: &mut Vec<f32>) {
        step.clear();
        step.extend_from_slice(rows);
        self.time_norm.rows(step);
        self.time.step(step, &mut self.state);
        self.time_fc.run(self.time.output(&self.state), step);
        kernels::add(rows, step);

        step.copy_from_slice(rows);
        self.band_norm.all(step);
        let wide = self.band.run(step);
        self.band_fc.run(wide, step);
        kernels::add(rows, step);
    }
}

impl BandExit {
    /// Real parts followed by imaginary parts.
    fn run(&mut self, row: &mut [f32]) -> &[f32] {
        self.norm.rows(row);
        let [one, two] = &mut self.hidden;
        self.layers[0].run(row, one);
        kernels::tanh(one);
        self.layers[1].run(one, two);
        kernels::tanh(two);
        self.layers[2].run(two, &mut self.gains);
        let (values, gates) = self.gains.split_at_mut(self.layers[2].outputs() / 2);
        kernels::sigmoid(gates);
        kernels::multiply(values, gates);
        values
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        encoder::Encoder,
        models,
        nn::isa::test::with_each_isa,
        signals,
        stft::{Stft, hann},
    };

    #[test]
    fn warming_up_leaves_no_trace() {
        let weights = Weights::new(models::EXTRACTOR);
        let phrase = Encoder::new(&weights).run(&signals::voice(3.0, 16_000.0));
        let voice = Voice::new(std::iter::once(&phrase));
        let mut cold = Extractor::new(&weights);
        let mut warm = Extractor::new(&weights);
        warm.warm_up(&voice);
        let noise = signals::noise(2 * Extractor::BINS);
        let input: Vec<_> = noise
            .chunks_exact(2)
            .map(|x| Complex32::new(x[0], x[1]))
            .collect();
        for _ in 0..3 {
            let [cold, warm] = [&mut cold, &mut warm].map(|extractor| {
                let mut out = vec![Complex32::ZERO; Extractor::BINS];
                extractor.run(&voice, &input, &mut out);
                out
            });
            assert_eq!(cold, warm);
        }
    }

    #[test]
    fn works_like_the_original() {
        const WINDOW: usize = Extractor::WINDOW;
        with_each_isa(|| {
            let weights = Weights::new(models::EXTRACTOR);
            let phrase = Encoder::new(&weights).run(&signals::voice(3.0, 16_000.0));
            let voice = Voice::new(std::iter::once(&phrase));
            let mut extractor = Extractor::new(&weights);
            let mut stft = Stft::new(hann(WINDOW));
            let mut mixed = vec![Complex32::ZERO; Extractor::BINS];
            let mut kept = vec![Complex32::ZERO; Extractor::BINS];
            let speech = signals::voice(0.2, 16_000.0);
            let noise = signals::noise(speech.len());
            let input: Vec<f32> = speech.iter().zip(noise).map(|(a, b)| a + b).collect();
            for x in input.windows(WINDOW).step_by(WINDOW / 2).take(11) {
                stft.analyze(x, &mut mixed);
                extractor.run(&voice, &mixed, &mut kept);
            }
            let mut output = [0.0; WINDOW];
            stft.synthesize(&kept, &mut output);
            // From the original network, run by another engine. What is known about the
            // voice is a little less precise here.
            for (i, expected) in [(100, -0.001_98), (200, -0.013_49), (300, -0.009_21)] {
                let error = (output[i] - expected) / expected;
                assert!(error.abs() < 0.2, "{} instead of {expected}", output[i]);
            }
        });
    }
}
