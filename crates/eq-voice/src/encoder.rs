//! Turns enrolled speech into what the `Extractor` needs to know about a voice.

use realfft::RealFftPlanner;

use crate::{
    ecapa::Ecapa,
    extractor::{Extractor, Phrase},
    nn::{Linear, Weights},
};

pub(crate) struct Encoder {
    ecapa: Ecapa,
    /// One layer for every band of the extractor, then one for all of them.
    bands: Vec<Linear>,
    keys_and_values: Linear,
}

impl Encoder {
    /// Length of a phrase that the network was trained for: 3 s at 16 kHz.
    pub(crate) const SAMPLES: usize = 48_000;

    pub(crate) fn new(weights: &Weights) -> Self {
        Self {
            ecapa: Ecapa::new(weights),
            bands: weights.linears("voice.band"),
            keys_and_values: weights.linear("voice.kv"),
        }
    }

    /// Takes a phrase of about `SAMPLES`.
    pub(crate) fn run(&self, speech: &[f32]) -> Phrase {
        let x = self.ecapa.run(speech).pop().unwrap();
        let frames = x.len() / Ecapa::CHANNELS;
        let channels = self.keys_and_values.outputs();
        let mut phrase = Phrase {
            spectra: unit_spectra(speech),
            keys: Vec::new(),
            values: Vec::new(),
        };
        for band in &self.bands {
            let mut row = vec![0.0; frames * band.outputs()];
            band.run(&x, &mut row);
            let mut both = vec![0.0; frames * channels];
            self.keys_and_values.run(&row, &mut both);
            let (keys, values) = both
                .chunks_exact(channels)
                .map(|both| both.split_at(channels / 2))
                .unzip::<_, _, Vec<_>, Vec<_>>();
            phrase.keys.push(keys.concat());
            phrase.values.push(values.concat());
        }
        phrase
    }
}

/// Magnitude spectra as the `Extractor` sees them, each with unit length.
fn unit_spectra(speech: &[f32]) -> Vec<f32> {
    const WINDOW: usize = 512;
    const HALF: usize = WINDOW / 2;
    let n = speech.len();
    let mirrored = |i: isize| {
        let i = i.unsigned_abs();
        speech[if i < n { i } else { 2 * n - 2 - i }]
    };
    let fft = RealFftPlanner::new().plan_fft_forward(WINDOW);
    let mut spectrum = fft.make_output_vec();
    let mut out = Vec::new();
    for center in (0..=n).step_by(HALF) {
        let mut buffer: Vec<f32> = (0..WINDOW)
            .map(|i| {
                let angle = std::f32::consts::TAU * i as f32 / WINDOW as f32;
                mirrored((center + i) as isize - HALF as isize) * (0.5 - 0.5 * angle.cos())
            })
            .collect();
        fft.process(&mut buffer, &mut spectrum).unwrap();
        let power: f32 = spectrum.iter().map(|x| x.norm_sqr()).sum();
        let scale = 1.0 / power.sqrt().max(1e-12);
        out.extend(spectrum.iter().map(|x| x.norm() * scale));
    }
    debug_assert_eq!(out.len() % Extractor::BINS, 0);
    out
}
