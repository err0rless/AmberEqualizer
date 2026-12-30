//! Judges the signal of a microphone, to suggest settings that would help.

use realfft::num_complex::Complex32;

use crate::{
    FRAME,
    framing::Framing,
    level::{decibels, is_clipped, power},
    stft::Analyzer,
    suppressor::Suppressor,
};

/// How good the signal of a microphone is, before anything is done about it.
///
/// All levels are in dB relative to full scale and only count what is in the range of
/// the voice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Assessment {
    /// Level of the speech without its pauses, if there was any.
    pub voice: Option<f32>,
    /// Usual level of the background. Single noises like key strokes do not count.
    pub noise: f32,
    /// The input level is so high that the signal is distorted.
    pub clipping: bool,
    /// The background is mostly a hum or rumble below the voice.
    pub rumble: bool,
    /// Not even noise arrives.
    pub silent: bool,
}

impl Assessment {
    /// Judges a recording of some seconds. This takes about a tenth of its length.
    pub fn new(recording: &[f32]) -> Self {
        let mut analyzer = Analyzer::new(FRAME);
        let mut suppressor = Suppressor::new(false);
        let mut clean = vec![Complex32::ZERO; Suppressor::BINS];
        let mut frames = Vec::new();
        let mut clipped = 0;
        Framing::default().run(recording, |frame| {
            clipped += is_clipped(frame) as usize;
            let noisy = analyzer.run(frame);
            suppressor.run(noisy, &mut clean);
            frames.push([power(noisy), hum(noisy), power(&clean)]);
        });
        let peak = recording.iter().fold(0f32, |peak, x| peak.max(x.abs()));
        let mut found = Self {
            clipping: clipped > 2,
            silent: peak < 1e-4,
            ..Self::from_frames(&frames)
        };
        found.rumble &= !found.silent;
        found
    }

    /// Takes the power of the voice band, the share of hum, and the power of the
    /// voice band `LOOKAHEAD` frames ago without the noise.
    fn from_frames(frames: &[[f32; 3]]) -> Self {
        /// Half a second.
        const ENOUGH: usize = 50;
        let after = frames.iter().skip(Suppressor::LOOKAHEAD).map(|x| x[2]);
        let loudest = after.clone().fold(0.0, f32::max);
        let threshold = (loudest * 1e-3).max(1e-7);
        let mut speech = Vec::new();
        let (mut noise, mut hums) = (Vec::new(), Vec::new());
        // Without any pause, what is removed from the speech has to do.
        let has_pause = after.clone().any(|after| after <= threshold);
        for ([before, hum, _], after) in frames.iter().zip(after) {
            if after > threshold && !has_pause {
                noise.push(before - after);
                hums.push(*hum);
            }
            if after > threshold {
                speech.push(after);
            } else {
                noise.push(before - after);
                hums.push(*hum);
            }
        }
        let voice = (speech.len() >= ENOUGH)
            .then(|| decibels(speech.iter().sum::<f32>() / speech.len() as f32));
        let noise = decibels(median(noise));
        Self {
            voice,
            noise,
            clipping: false,
            rumble: noise > -60.0 && median(hums) > 0.8,
            silent: false,
        }
    }
}

/// How much of the power below 4 kHz is a hum with its first overtones.
fn hum(spectrum: &[Complex32]) -> f32 {
    let power = |x: &[Complex32]| x.iter().map(|x| x.norm_sqr()).sum::<f32>();
    let (low, high) = (power(&spectrum[..5]), power(&spectrum[5..80]));
    low / (low + high + 1e-12)
}

fn median(mut values: Vec<f32>) -> f32 {
    values.sort_by(f32::total_cmp);
    values
        .get(values.len() / 2)
        .copied()
        .unwrap_or(0.0)
        .max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::{MAN, noise, speech};

    fn mixed(voice: f32, hiss: f32, hum: f32) -> Assessment {
        let length = 4 * 48_000;
        // The first second is a pause.
        let speech = [vec![0.0; 48_000], speech(MAN, 3.0, 48_000.0)].concat();
        let noise = noise(length);
        let signal: Vec<f32> = (0..length)
            .map(|i| {
                let hum = hum * (i as f32 * std::f32::consts::TAU * 60.0 / 48_000.0).sin();
                (voice * speech[i] + hiss * noise[i] + hum).clamp(-1.0, 1.0)
            })
            .collect();
        Assessment::new(&signal)
    }

    #[test]
    fn measures_voice_and_background() {
        let good = mixed(1.0, 0.05, 0.0);
        let voice = good.voice.unwrap();
        assert!((-30.0..-10.0).contains(&voice), "{good:?}");
        assert!(good.noise < -60.0, "{good:?}");
        assert!(!good.clipping && !good.rumble && !good.silent);
        let quiet = mixed(0.1, 0.05, 0.0);
        assert!((voice - 20.0 - quiet.voice.unwrap()).abs() < 2.0);
        // White noise at -39 dB of which a sixth is in the voice band.
        let noisy = mixed(1.0, 1.0, 0.0);
        assert!((noisy.noise + 48.0).abs() < 2.0, "{noisy:?}");
    }

    #[test]
    fn noise_is_noticed_without_a_pause() {
        let found = Assessment::from_frames(&[[0.02, 0.0, 0.01]; 100]);
        assert!((found.voice.unwrap() + 20.0).abs() < 0.1, "{found:?}");
        assert!((found.noise + 20.0).abs() < 0.1, "{found:?}");
    }

    #[test]
    fn names_faults() {
        assert!(mixed(4.0, 0.05, 0.0).clipping);
        assert!(mixed(1.0, 0.05, 0.02).rumble);
        let nobody = mixed(0.0, 0.3, 0.0);
        assert_eq!((nobody.voice, nobody.silent), (None, false));
        let muted = Assessment::new(&[0.0; 96_000]);
        assert_eq!(
            (muted.voice, muted.silent, muted.rumble),
            (None, true, false)
        );
        assert!(Assessment::new(&[]).silent);
    }
}
