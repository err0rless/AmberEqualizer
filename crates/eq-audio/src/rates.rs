//! Lets the voice filter work on devices with another sample rate.

use eq_core::Resampler;

use crate::VoiceFilter;

/// Runs a filter at its own sample rate inside a stream with another one.
pub struct Rates {
    speed: f64,
    up: Resampler,
    down: Resampler,
    primed: bool,
    stereo: Vec<f32>,
    mono: Vec<f32>,
    filtered: Vec<f32>,
}

impl Rates {
    /// Silence at the start that absorbs rounding, so that every block returns
    /// at least as many samples as it received.
    const RESERVE: usize = 4;

    pub fn new(stream_rate: u32, filter_rate: u32) -> Self {
        let speed = stream_rate as f64 / filter_rate as f64;
        Self {
            speed,
            up: Resampler::for_speed(speed),
            down: Resampler::for_speed(1.0 / speed),
            primed: false,
            stereo: Vec::new(),
            mono: Vec::new(),
            filtered: Vec::new(),
        }
    }

    /// The last input at the rate of the filter.
    #[cfg(windows)]
    pub fn converted(&self) -> &Vec<f32> {
        &self.mono
    }

    pub fn process(&mut self, input: &[f32], filter: &mut dyn VoiceFilter, output: &mut Vec<f32>) {
        self.mono.clear();
        convert(
            &mut self.up,
            input,
            self.speed,
            &mut self.stereo,
            &mut self.mono,
        );
        self.filtered.clear();
        filter.process(&self.mono, &mut self.filtered);
        if !self.primed {
            self.primed = true;
            output.extend([0.0; Self::RESERVE]);
        }
        convert(
            &mut self.down,
            &self.filtered,
            1.0 / self.speed,
            &mut self.stereo,
            output,
        );
    }
}

/// Pushes all of `input` through and appends whatever is complete.
fn convert(
    resampler: &mut Resampler,
    input: &[f32],
    speed: f64,
    stereo: &mut Vec<f32>,
    output: &mut Vec<f32>,
) {
    stereo.clear();
    stereo.extend(input.iter().flat_map(|x| [*x; 2]));
    resampler.push(stereo);
    let most = (resampler.buffered() as f64 / speed) as usize + 2;
    stereo.resize(most * 2, 0.0);
    let frames = resampler.pull(stereo, speed);
    output.extend(stereo[..frames * 2].iter().step_by(2));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Copy;

    impl VoiceFilter for Copy {
        fn process(&mut self, input: &[f32], output: &mut Vec<f32>) {
            output.extend_from_slice(input);
        }
    }

    /// Energy of a tone after the conversion, relative to the input.
    fn passed(rate: u32, freq: f32) -> f32 {
        let mut rates = Rates::new(rate, 48_000);
        let step = freq * std::f32::consts::TAU / rate as f32;
        let input: Vec<f32> = (0..rate as usize)
            .map(|i| (i as f32 * step).sin())
            .collect();
        let mut output = Vec::new();
        for block in input.chunks(rate as usize / 100) {
            rates.process(block, &mut Copy, &mut output);
        }
        let middle = &output[output.len() / 4..output.len() * 3 / 4];
        middle.iter().map(|x| x * x).sum::<f32>() / middle.len() as f32 * 2.0
    }

    #[test]
    fn ultrasound_does_not_fold_back() {
        for rate in [96_000, 192_000] {
            assert!(passed(rate, 30_000.0) < 1e-5, "{rate} Hz");
            assert!((passed(rate, 15_000.0) - 1.0).abs() < 0.02, "{rate} Hz");
        }
    }

    #[test]
    fn any_block_length_keeps_the_timing() {
        for rate in [44_100, 88_200, 192_000] {
            let mut rates = Rates::new(rate, 48_000);
            let (mut sent, mut output) = (0, Vec::new());
            for b in 0..5000 {
                let block = vec![0.1; 100 + b * 37 % 400];
                sent += block.len() as i64;
                rates.process(&block, &mut Copy, &mut output);
                let lead = output.len() as i64 - sent;
                assert!((0..=8).contains(&lead), "{rate} Hz, block {b}: {lead}");
            }
        }
    }

    #[test]
    fn counts_and_signal_survive_the_conversion() {
        for rate in [16_000u32, 44_100, 96_000] {
            let mut rates = Rates::new(rate, 48_000);
            let block = rate as usize / 100;
            let tone = |i: usize| (i as f32 * std::f32::consts::TAU * 1000.0 / rate as f32).sin();
            let mut output = Vec::new();
            for b in 1..=3000 {
                let input: Vec<f32> = ((b - 1) * block..b * block).map(tone).collect();
                rates.process(&input, &mut Copy, &mut output);
                let lead = output.len() as i64 - (b * block) as i64;
                assert!((0..=8).contains(&lead), "{rate} Hz, block {b}: {lead}");
            }
            let tail = &output[output.len() - rate as usize..];
            let power = tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32;
            assert!((power - 0.5).abs() < 0.01, "{rate} Hz: {power}");
        }
    }
}
