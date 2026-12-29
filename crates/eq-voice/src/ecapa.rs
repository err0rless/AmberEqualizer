//! Speaker network (ECAPA-TDNN) up to the point where it still has one entry per
//! 10 ms.

use realfft::RealFftPlanner;

use crate::nn::{Linear, Weights, kernels};

const CHANNELS: usize = Ecapa::CHANNELS;
/// The channels are processed in parts that build upon each other.
const PART: usize = CHANNELS / 8;
const MEL: usize = 80;

pub(crate) struct Ecapa {
    /// Weights of the mel bands for every bin of a spectrum.
    mel: Vec<f32>,
    first: Convolution,
    blocks: Vec<Block>,
}

/// Convolution over time with a rectifier and a scale and bias per channel.
struct Convolution {
    layer: Linear,
    scale: Vec<f32>,
    bias: Vec<f32>,
    /// Distance between the frames that enter, and their number.
    dilation: usize,
    kernel: usize,
}

struct Block {
    enter: Convolution,
    parts: Vec<Convolution>,
    leave: Convolution,
    squeeze: [Linear; 2],
}

impl Ecapa {
    pub(crate) const CHANNELS: usize = 512;

    pub(crate) fn new(weights: &Weights) -> Self {
        Self {
            mel: mel_filters(),
            first: Convolution::new(weights, "first", 1),
            blocks: (0..3)
                .map(|i| Block::new(weights, &format!("block{i}"), i + 2))
                .collect(),
        }
    }

    /// Takes speech at 16 kHz. Returns what each block found, as frames x
    /// channels.
    pub(crate) fn run(&self, speech: &[f32]) -> Vec<Vec<f32>> {
        let mut x = self.first.run(&self.mel_spectrum(speech));
        let block = |block: &Block| {
            block.run(&mut x);
            x.clone()
        };
        self.blocks.iter().map(block).collect()
    }

    /// Logarithmic mel spectrum without its mean: frames x bands.
    pub(crate) fn mel_spectrum(&self, speech: &[f32]) -> Vec<f32> {
        const WINDOW: usize = 400;
        const HOP: usize = 160;
        const PRE_EMPHASIS: f32 = 0.97;
        let fft = RealFftPlanner::new().plan_fft_forward(512);
        let mut spectrum = fft.make_output_vec();
        let mut out = Vec::new();
        for frame in speech.windows(WINDOW).step_by(HOP) {
            // The network was trained on 16 bit integers.
            let mean = frame.iter().sum::<f32>() / WINDOW as f32;
            let x = |i: usize| (frame[i] - mean) * 32768.0;
            let mut buffer = vec![0.0; 512];
            for (i, y) in buffer[..WINDOW].iter_mut().enumerate() {
                let angle = std::f32::consts::TAU * i as f32 / (WINDOW - 1) as f32;
                let window = 0.54 - 0.46 * angle.cos();
                *y = (x(i) - PRE_EMPHASIS * x(i.saturating_sub(1))) * window;
            }
            fft.process(&mut buffer, &mut spectrum).unwrap();
            let mut bands = [0.0; MEL];
            for (x, weights) in spectrum.iter().zip(self.mel.chunks_exact(MEL)) {
                kernels::axpy(&mut bands, x.norm_sqr(), weights);
            }
            out.extend(bands.map(|x| x.max(1.192_092_9e-7).ln()));
        }
        let frames = (out.len() / MEL) as f32;
        let mut mean = [0.0; MEL];
        out.chunks_exact(MEL)
            .for_each(|x| kernels::axpy(&mut mean, 1.0 / frames, x));
        out.chunks_exact_mut(MEL)
            .for_each(|x| kernels::axpy(x, -1.0, &mean));
        out
    }
}

/// Triangular filters with equal distance on the mel scale, from 20 Hz to 8 kHz.
fn mel_filters() -> Vec<f32> {
    let mel = |hz: f64| 1127.0 * (1.0 + hz / 700.0).ln();
    let step = (mel(8000.0) - mel(20.0)) / (MEL + 1) as f64;
    let weight = |bin: usize, band: usize| {
        let x = (mel(bin as f64 * 16_000.0 / 512.0) - mel(20.0)) / step - band as f64;
        x.min(2.0 - x).max(0.0) as f32
    };
    (0..257)
        .flat_map(|bin| (0..MEL).map(move |band| weight(bin, band)))
        .collect()
}

impl Convolution {
    fn new(weights: &Weights, name: &str, dilation: usize) -> Self {
        let layer = weights.linear(name);
        let scale = weights.get(&format!("{name}.scale"));
        let bias = weights.get(&format!("{name}.shift"));
        let kernel = weights.shape(&format!("{name}.kernel"))[0];
        Self {
            layer,
            scale,
            bias,
            dilation,
            kernel,
        }
    }

    fn run(&self, x: &[f32]) -> Vec<f32> {
        let inputs = self.layer.inputs() / self.kernel;
        let frames = x.len() / inputs;
        let mut y = vec![0.0; frames * self.layer.outputs()];
        if self.kernel == 1 {
            self.layer.run(x, &mut y);
        } else {
            let mut rows = vec![0.0; frames * self.layer.inputs()];
            for (t, row) in rows.chunks_exact_mut(self.layer.inputs()).enumerate() {
                for (k, part) in row.chunks_exact_mut(inputs).enumerate() {
                    let shift = (k as isize - (self.kernel / 2) as isize) * self.dilation as isize;
                    let at = t as isize + shift;
                    if (0..frames as isize).contains(&at) {
                        part.copy_from_slice(&x[at as usize * inputs..][..inputs]);
                    }
                }
            }
            self.layer.run(&rows, &mut y);
        }
        kernels::relu(&mut y);
        for y in y.chunks_exact_mut(self.scale.len()) {
            kernels::scale_and_shift(y, &self.scale, &self.bias);
        }
        y
    }
}

impl Block {
    fn new(weights: &Weights, name: &str, dilation: usize) -> Self {
        Self {
            enter: Convolution::new(weights, &format!("{name}.enter"), 1),
            parts: (0..7)
                .map(|i| Convolution::new(weights, &format!("{name}.part{i}"), dilation))
                .collect(),
            leave: Convolution::new(weights, &format!("{name}.leave"), 1),
            squeeze: ["squeeze", "expand"].map(|x| weights.linear(&format!("{name}.{x}"))),
        }
    }

    fn run(&self, x: &mut [f32]) {
        let mut y = self.enter.run(x);
        let frames = x.len() / CHANNELS;
        let take = |y: &[f32], part: usize| -> Vec<f32> {
            y.chunks_exact(CHANNELS)
                .flat_map(|y| &y[part * PART..(part + 1) * PART])
                .copied()
                .collect()
        };
        let mut last = vec![0.0; frames * PART];
        for (part, convolution) in self.parts.iter().enumerate() {
            kernels::add(&mut last, &take(&y, part));
            last = convolution.run(&last);
            for (y, x) in y.chunks_exact_mut(CHANNELS).zip(last.chunks_exact(PART)) {
                y[part * PART..(part + 1) * PART].copy_from_slice(x);
            }
        }
        let mut y = self.leave.run(&y);
        let mut mean = vec![0.0; CHANNELS];
        y.chunks_exact(CHANNELS)
            .for_each(|y| kernels::axpy(&mut mean, 1.0 / frames as f32, y));
        let mut few = vec![0.0; self.squeeze[0].outputs()];
        self.squeeze[0].run(&mean, &mut few);
        kernels::relu(&mut few);
        self.squeeze[1].run(&few, &mut mean);
        kernels::sigmoid(&mut mean);
        y.chunks_exact_mut(CHANNELS)
            .for_each(|y| kernels::multiply(y, &mean));
        kernels::add(x, &y);
    }
}
