//! Full band noise suppression with DPDFNet (Rika, Sapir and Gus, 2025).
//!
//! The network sees a spectrum every 10 ms. It estimates a gain for each
//! frequency and, up to 4.8 kHz, a short complex filter over time that restores
//! what a gain alone cannot. Both need two frames of look-ahead. The published
//! model applies the filter to frames that already have their final gain, which
//! costs two more frames. Here the gains of the two newest frames are taken from
//! the frame in question instead: that loses next to nothing and saves 20 ms.

use realfft::num_complex::Complex32;

use crate::nn::{BiRnn, Cell, Grouped, Gru, Linear, Norm, Weights, kernels};

const CHANNELS: usize = 64;
/// Frequencies that enter the gain branch and the filter branch.
const WIDE: usize = 480;
const LOW: usize = 96;
/// Rows per branch between the encoder's convolutions and its recurrent part.
const WIDE_ROWS: usize = 40;
const LOW_ROWS: usize = 48;
/// Length of the filter over time.
const TAPS: usize = 5;
const EMBEDDING: usize = 512;
/// Smoothing of the levels that normalise the input.
const DECAY: f32 = 0.98;
const EPSILON: f32 = 1e-5;

pub(crate) struct Denoiser {
    normalizer: Normalizer,
    encoder: Encoder,
    gain: GainDecoder,
    filter: FilterDecoder,
    /// The last three input spectra, newest last, and the last three spectra with
    /// their gains, which belong to frames two steps older.
    noisy: [Vec<Complex32>; 3],
    masked: [Vec<Complex32>; 3],
}

impl Denoiser {
    /// Bins of a spectrum: 20 ms frames at 48 kHz.
    pub(crate) const BINS: usize = WIDE + 1;
    /// The output belongs to the input from this many frames ago.
    pub(crate) const LOOKAHEAD: usize = 2;

    pub(crate) fn new(model: &'static [u8]) -> Self {
        let weights = Weights::new(model);
        let empty = || std::array::from_fn(|_| vec![Complex32::ZERO; Self::BINS]);
        Self {
            normalizer: Normalizer::new(&weights),
            encoder: Encoder::new(&weights),
            gain: GainDecoder::new(&weights),
            filter: FilterDecoder::new(&weights),
            noisy: empty(),
            masked: empty(),
        }
    }

    /// Takes the newest spectrum and writes the cleaned one from `LOOKAHEAD`
    /// frames ago.
    pub(crate) fn run(&mut self, spectrum: &[Complex32], clean: &mut [Complex32]) {
        self.normalizer.run(spectrum);
        self.encoder.run(&self.normalizer);
        self.gain.run(&self.encoder);
        self.filter.run(&self.encoder);

        self.noisy.rotate_left(1);
        self.noisy[2].copy_from_slice(spectrum);
        self.masked.rotate_left(1);
        let gains = &self.gain.gains;
        for ((y, x), g) in self.masked[2].iter_mut().zip(&self.noisy[0]).zip(gains) {
            *y = x * *g;
        }
        clean.copy_from_slice(&self.masked[2]);
        let taps = self.filter.taps.chunks_exact(2 * TAPS);
        for (f, (y, taps)) in clean.iter_mut().zip(taps).enumerate() {
            let tap = |i: usize| Complex32::new(taps[2 * i], taps[2 * i + 1]);
            let past = (0..3).map(|i| self.masked[i][f] * tap(i));
            let ahead = (1..3).map(|i| self.noisy[i][f] * gains[f] * tap(i + 2));
            *y = past.chain(ahead).sum();
        }
    }
}

/// Brings the input to a common level, separately for every frequency.
struct Normalizer {
    level: Vec<f32>,
    level_scale: Vec<f32>,
    magnitude: Vec<f32>,
    /// The last three frames, oldest first: levels, and real and imaginary parts.
    levels: [Vec<f32>; 3],
    parts: [[Vec<f32>; 3]; 2],
}

impl Normalizer {
    fn new(weights: &Weights) -> Self {
        let start = weights.get("level.start");
        let (coarse, fine) = start.split_at(Denoiser::BINS);
        let magnitude = weights.get("spectrum.start");
        Self {
            level: coarse.iter().zip(fine).map(|(a, b)| a + b).collect(),
            level_scale: weights.get("level.scale"),
            magnitude: magnitude.iter().map(|x| x * x).collect(),
            levels: std::array::from_fn(|_| vec![0.0; WIDE]),
            parts: std::array::from_fn(|_| std::array::from_fn(|_| vec![0.0; LOW])),
        }
    }

    fn run(&mut self, spectrum: &[Complex32]) {
        const SCALE: f32 = 1.0 / 960.0;
        self.levels.rotate_left(1);
        for (f, x) in spectrum[..WIDE].iter().enumerate() {
            let db = 10.0 * (x.norm() * SCALE + 1e-10).log10();
            self.level[f] = DECAY * self.level[f] + (1.0 - DECAY) * db;
            self.levels[2][f] = (db - self.level[f]) * self.level_scale[f];
        }
        self.parts.iter_mut().for_each(|part| part.rotate_left(1));
        for (f, x) in spectrum[..LOW].iter().enumerate() {
            let x = x * SCALE;
            self.magnitude[f] = DECAY * self.magnitude[f] + (1.0 - DECAY) * x.norm();
            let scale = 1.0 / (self.magnitude[f] + 1e-12).sqrt();
            self.parts[0][2][f] = x.re * scale;
            self.parts[1][2][f] = x.im * scale;
        }
    }
}

/// Convolution over three frames and three neighbouring frequencies.
struct Entry {
    layer: Linear,
    rows: Vec<f32>,
}

impl Entry {
    fn new(weights: &Weights, name: &str) -> Self {
        Self {
            layer: weights.linear(name),
            rows: Vec::new(),
        }
    }

    fn run(&mut self, frames: &[Vec<f32>; 3], y: &mut [f32]) {
        let n = frames[0].len();
        self.rows.clear();
        for f in 0..n {
            for x in frames {
                let below = if f > 0 { x[f - 1] } else { 0.0 };
                let above = if f + 1 < n { x[f + 1] } else { 0.0 };
                self.rows.extend([below, x[f], above]);
            }
        }
        self.layer.run(&self.rows, y);
    }
}

/// The rows around `row`, empty beyond the edges.
fn neighbours(x: &[f32], row: usize) -> [&[f32]; 3] {
    let get = |row: usize| x.get(row * CHANNELS..(row + 1) * CHANNELS).unwrap_or(&[]);
    [
        row.checked_sub(1).map_or(&[][..], get),
        get(row),
        get(row + 1),
    ]
}

/// Convolution over three neighbouring rows that keeps every `stride`th row.
struct Down {
    depthwise: Vec<f32>,
    pointwise: Linear,
    stride: usize,
    between: Vec<f32>,
    out: Vec<f32>,
}

impl Down {
    fn new(weights: &Weights, name: &str, stride: usize, rows: usize) -> Self {
        Self {
            depthwise: weights.get(&format!("{name}.d")),
            pointwise: weights.linear(name),
            stride,
            between: vec![0.0; rows * CHANNELS],
            out: vec![0.0; rows * CHANNELS],
        }
    }

    fn run(&mut self, x: &[f32]) {
        for (row, y) in self.between.chunks_exact_mut(CHANNELS).enumerate() {
            kernels::depthwise(y, neighbours(x, row * self.stride), &self.depthwise);
        }
        self.pointwise.run(&self.between, &mut self.out);
        kernels::relu(&mut self.out);
    }
}

/// Recurrent layers first across the frequencies, then over time.
struct Block {
    intra: BiRnn<Gru>,
    intra_fc: Linear,
    intra_norm: Norm,
    inter: Gru,
    inter_fc: Linear,
    inter_norm: Norm,
    state: Vec<f32>,
    step: Vec<f32>,
}

impl Block {
    fn load(weights: &Weights, branch: &str, rows: usize) -> Vec<Self> {
        let names = (0..).map(|i| format!("{branch}.{i}"));
        names
            .take_while(|name| weights.has(&format!("{name}.inter_fc.w")))
            .map(|name| Self {
                intra: BiRnn::new(weights, &format!("{name}.intra")),
                intra_fc: weights.linear(&format!("{name}.intra_fc")),
                intra_norm: Norm::new(weights, &format!("{name}.intra_norm"), EPSILON),
                inter: Gru::new(weights, &format!("{name}.inter")),
                inter_fc: weights.linear(&format!("{name}.inter_fc")),
                inter_norm: Norm::new(weights, &format!("{name}.inter_norm"), EPSILON),
                state: vec![0.0; rows * CHANNELS],
                step: vec![0.0; rows * CHANNELS],
            })
            .collect()
    }

    fn run(&mut self, x: &mut [f32]) {
        let wide = self.intra.run(x);
        self.intra_fc.run(wide, &mut self.step);
        self.intra_norm.rows(&mut self.step);
        kernels::add(x, &self.step);
        self.inter.step(x, &mut self.state);
        self.inter_fc.run(&self.state, &mut self.step);
        self.inter_norm.rows(&mut self.step);
        kernels::add(x, &self.step);
    }
}

struct Encoder {
    wide_entry: Entry,
    wide_first: Vec<f32>,
    wide_down: [Down; 3],
    wide_blocks: Vec<Block>,
    wide_embed: Grouped,
    low_entry: [Entry; 2],
    low_mix: Linear,
    low_first: Vec<f32>,
    low_down: Down,
    low_blocks: Vec<Block>,
    low_embed: Grouped,
    core: Core,
    parts: [Vec<f32>; 2],
    joined: Vec<f32>,
    rows: Vec<f32>,
}

impl Encoder {
    fn new(weights: &Weights) -> Self {
        Self {
            wide_entry: Entry::new(weights, "erb0"),
            wide_first: vec![0.0; WIDE * CHANNELS],
            wide_down: [
                Down::new(weights, "erb1", 3, WIDE / 3),
                Down::new(weights, "erb2", 2, WIDE / 6),
                Down::new(weights, "erb3", 2, WIDE_ROWS),
            ],
            wide_blocks: Block::load(weights, "erb", WIDE_ROWS),
            wide_embed: Grouped::new(weights, "erb_embed"),
            low_entry: ["df0.re", "df0.im"].map(|name| Entry::new(weights, name)),
            low_mix: weights.linear("df0"),
            low_first: vec![0.0; LOW * CHANNELS],
            low_down: Down::new(weights, "df1", 2, LOW_ROWS),
            low_blocks: Block::load(weights, "df", LOW_ROWS),
            low_embed: Grouped::new(weights, "df_embed"),
            core: Core::new(weights, "embed", &["embed.gru"]),
            parts: std::array::from_fn(|_| vec![0.0; LOW * CHANNELS / 2]),
            joined: vec![0.0; EMBEDDING.max(LOW * CHANNELS) * 2],
            rows: Vec::with_capacity(LOW_ROWS * CHANNELS),
        }
    }

    fn run(&mut self, input: &Normalizer) {
        self.wide_entry.run(&input.levels, &mut self.wide_first);
        kernels::relu(&mut self.wide_first);
        let mut x = &self.wide_first;
        for down in &mut self.wide_down {
            down.run(x);
            x = &down.out;
        }
        self.rows.clear();
        self.rows.extend_from_slice(x);
        self.wide_blocks
            .iter_mut()
            .for_each(|b| b.run(&mut self.rows));
        let (wide, low) = self.joined[..2 * EMBEDDING].split_at_mut(EMBEDDING);
        self.wide_embed.run(&self.rows, wide);
        kernels::relu(wide);

        let half = CHANNELS / 2;
        for ((entry, frames), out) in self
            .low_entry
            .iter_mut()
            .zip(&input.parts)
            .zip(&mut self.parts)
        {
            entry.run(frames, out);
        }
        let joined = &mut self.rows;
        joined.clear();
        for (re, im) in self.parts[0]
            .chunks_exact(half)
            .zip(self.parts[1].chunks_exact(half))
        {
            joined.extend_from_slice(re);
            joined.extend_from_slice(im);
        }
        self.low_mix.run(joined, &mut self.low_first);
        kernels::relu(&mut self.low_first);
        self.low_down.run(&self.low_first);
        self.rows.clear();
        self.rows.extend_from_slice(&self.low_down.out);
        self.low_blocks
            .iter_mut()
            .for_each(|b| b.run(&mut self.rows));
        self.low_embed.run(&self.rows, low);
        kernels::relu(low);

        self.core.run(&self.joined[..2 * EMBEDDING]);
    }

    fn embedding(&self) -> &[f32] {
        &self.core.out
    }
}

/// Recurrent layers on the whole spectrum at once, between two grouped layers.
struct Core {
    enter: Grouped,
    cells: Vec<(Gru, Vec<f32>)>,
    leave: Grouped,
    inner: Vec<f32>,
    out: Vec<f32>,
}

impl Core {
    fn new(weights: &Weights, name: &str, cells: &[&str]) -> Self {
        let cells: Vec<_> = cells
            .iter()
            .map(|name| {
                let cell = Gru::new(weights, name);
                let state = vec![0.0; cell.state()];
                (cell, state)
            })
            .collect();
        let enter = Grouped::new(weights, &format!("{name}.in"));
        let leave = Grouped::new(weights, &format!("{name}.out"));
        Self {
            inner: vec![0.0; enter.outputs()],
            out: vec![0.0; leave.outputs()],
            enter,
            cells,
            leave,
        }
    }

    /// Leaves the values of the last cell in `inner`.
    fn recur(&mut self, x: &[f32]) {
        self.enter.run(x, &mut self.inner);
        kernels::relu(&mut self.inner);
        for (cell, state) in &mut self.cells {
            cell.step(&self.inner, state);
            self.inner.copy_from_slice(state);
        }
    }

    fn run(&mut self, x: &[f32]) {
        self.recur(x);
        self.leave.run(&self.inner, &mut self.out);
        kernels::relu(&mut self.out);
    }
}

/// Convolution that multiplies the number of rows.
struct Up {
    skip_scale: Vec<f32>,
    skip_bias: Vec<f32>,
    skip: Vec<f32>,
    depthwise: Vec<Vec<f32>>,
    pointwise: Linear,
    between: Vec<f32>,
}

impl Up {
    fn new(weights: &Weights, stage: usize, factor: usize, rows: usize) -> Self {
        Self {
            skip_scale: weights.get(&format!("mask.skip{stage}.w")),
            skip_bias: weights.get(&format!("mask.skip{stage}.b")),
            skip: Vec::new(),
            depthwise: (0..factor)
                .map(|part| weights.get(&format!("mask.up{stage}.d{part}")))
                .collect(),
            pointwise: weights.linear(&format!("mask.up{stage}")),
            between: vec![0.0; rows * factor * CHANNELS],
        }
    }

    /// Adds the encoder's rows of the same size, then widens `x`.
    fn run(&mut self, x: &mut Vec<f32>, encoder: &[f32]) {
        add_skip(
            x,
            encoder,
            &self.skip_scale,
            &self.skip_bias,
            &mut self.skip,
        );
        for (row, y) in self.between.chunks_exact_mut(CHANNELS).enumerate() {
            let factor = self.depthwise.len();
            let weights = &self.depthwise[row % factor];
            kernels::depthwise(y, neighbours(x, row / factor), weights);
        }
        x.resize(self.between.len(), 0.0);
        self.pointwise.run(&self.between, x);
        kernels::relu(x);
    }
}

fn add_skip(x: &mut [f32], encoder: &[f32], scale: &[f32], bias: &[f32], skip: &mut Vec<f32>) {
    skip.clear();
    skip.extend_from_slice(encoder);
    for row in skip.chunks_exact_mut(CHANNELS) {
        kernels::scale_and_shift(row, scale, bias);
    }
    kernels::relu(skip);
    kernels::add(x, skip);
}

struct GainDecoder {
    core: Core,
    spread: Grouped,
    up: [Up; 3],
    skip_scale: Vec<f32>,
    skip_bias: Vec<f32>,
    skip: Vec<f32>,
    last: Vec<f32>,
    last_bias: f32,
    rows: Vec<f32>,
    padded: Vec<f32>,
    gains: Vec<f32>,
}

impl GainDecoder {
    fn new(weights: &Weights) -> Self {
        Self {
            core: Core::new(weights, "mask", &["mask.gru0", "mask.gru1"]),
            spread: Grouped::new(weights, "mask.spread"),
            up: [
                Up::new(weights, 3, 2, WIDE_ROWS),
                Up::new(weights, 2, 2, WIDE / 6),
                Up::new(weights, 1, 3, WIDE / 3),
            ],
            skip_scale: weights.get("mask.skip0.w"),
            skip_bias: weights.get("mask.skip0.b"),
            skip: Vec::new(),
            last: weights.get("mask.last.w"),
            last_bias: weights.get("mask.last.b")[0],
            rows: Vec::with_capacity(WIDE * CHANNELS),
            padded: vec![0.0; (WIDE + 2) * CHANNELS],
            gains: vec![0.0; Denoiser::BINS],
        }
    }

    fn run(&mut self, encoder: &Encoder) {
        self.core.run(encoder.embedding());
        self.rows.resize(self.spread.outputs(), 0.0);
        self.spread.run(&self.core.out, &mut self.rows);
        kernels::relu(&mut self.rows);
        for (up, down) in self.up.iter_mut().zip(encoder.wide_down.iter().rev()) {
            up.run(&mut self.rows, &down.out);
        }
        add_skip(
            &mut self.rows,
            &encoder.wide_first,
            &self.skip_scale,
            &self.skip_bias,
            &mut self.skip,
        );
        self.padded[CHANNELS..(WIDE + 1) * CHANNELS].copy_from_slice(&self.rows);
        for (f, gain) in self.gains[..WIDE].iter_mut().enumerate() {
            let around = &self.padded[f * CHANNELS..(f + 3) * CHANNELS];
            kernels::dot(gain, around, &self.last);
            *gain += self.last_bias;
        }
        kernels::sigmoid(&mut self.gains[..WIDE]);
        // The highest frequency has no gain of its own.
        self.gains[WIDE] = self.gains[WIDE - 2];
    }
}

struct FilterDecoder {
    core: Core,
    skip: Grouped,
    skipped: Vec<f32>,
    history: [Vec<f32>; TAPS],
    paths: [Linear; 2],
    path: Linear,
    rows: Vec<f32>,
    halves: [Vec<f32>; 2],
    direct: Vec<f32>,
    /// `TAPS` complex numbers for every frequency.
    taps: Vec<f32>,
}

impl FilterDecoder {
    fn new(weights: &Weights) -> Self {
        let skip = Grouped::new(weights, "filter.skip");
        Self {
            core: Core::new(weights, "filter", &["filter.gru0", "filter.gru1"]),
            skipped: vec![0.0; skip.outputs()],
            skip,
            history: std::array::from_fn(|_| vec![0.0; LOW * CHANNELS]),
            paths: ["filter.path0", "filter.path1"].map(|name| weights.linear(name)),
            path: weights.linear("filter.path"),
            rows: Vec::with_capacity(LOW * TAPS * CHANNELS / 2),
            halves: std::array::from_fn(|_| vec![0.0; LOW * TAPS]),
            direct: vec![0.0; LOW * TAPS * 2],
            taps: vec![0.0; LOW * TAPS * 2],
        }
    }

    fn run(&mut self, encoder: &Encoder) {
        self.core.recur(encoder.embedding());
        self.skip.run(encoder.embedding(), &mut self.skipped);
        kernels::add(&mut self.core.inner, &self.skipped);
        self.core.leave.run(&self.core.inner, &mut self.taps);
        kernels::tanh(&mut self.taps);

        self.history.rotate_left(1);
        self.history[TAPS - 1].copy_from_slice(&encoder.low_first);
        let half = CHANNELS / 2;
        for (part, (layer, out)) in self.paths.iter().zip(&mut self.halves).enumerate() {
            self.rows.clear();
            for f in 0..LOW {
                for frame in &self.history {
                    let start = f * CHANNELS + part * half;
                    self.rows.extend_from_slice(&frame[start..start + half]);
                }
            }
            layer.run(&self.rows, out);
        }
        self.rows.clear();
        let halves = self.halves[0]
            .chunks_exact(TAPS)
            .zip(self.halves[1].chunks_exact(TAPS));
        for (a, b) in halves {
            self.rows.extend_from_slice(a);
            self.rows.extend_from_slice(b);
        }
        self.path.run(&self.rows, &mut self.direct);
        kernels::relu(&mut self.direct);
        kernels::add(&mut self.taps, &self.direct);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{models, signals, stft::Analyzer};

    /// Compares two bins of one frame with the original network, run by another
    /// engine.
    fn check(model: &'static [u8], expected: [Complex32; 2]) {
        let mut denoiser = Denoiser::new(model);
        let mut analyzer = Analyzer::new(480);
        let mut clean = vec![Complex32::ZERO; Denoiser::BINS];
        let voice = signals::voice(0.11, 48_000.0);
        let noise = signals::noise(voice.len());
        let input: Vec<f32> = voice.iter().zip(noise).map(|(a, b)| a + b).collect();
        analyzer.run(&input[..480]);
        for x in input[480..].chunks_exact(480) {
            denoiser.run(analyzer.run(x), &mut clean);
        }
        for (f, expected) in [3, 11].into_iter().zip(expected) {
            let error = (clean[f] - expected).norm() / expected.norm();
            // The weights are rounded, which shows when the gain is tiny.
            assert!(error < 0.03, "{} instead of {expected}", clean[f]);
        }
    }

    #[test]
    fn the_small_network_works_like_the_original() {
        let expected = [
            Complex32::new(3.241_62, -1.249_855),
            Complex32::new(0.257_281, 0.020_595),
        ];
        check(models::DENOISER_SMALL, expected);
    }

    #[test]
    fn the_large_network_works_like_the_original() {
        let expected = [
            Complex32::new(0.152_512, -0.027_651),
            Complex32::new(0.048_626, 0.004_312),
        ];
        check(models::DENOISER_LARGE, expected);
    }
}
