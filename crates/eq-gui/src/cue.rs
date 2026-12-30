//! Short sounds that confirm a change, for example during a game.

use std::f32::consts::TAU;

use eq_voice::SAMPLE_RATE;
use serde::{Deserialize, Serialize};

/// When changes are confirmed with a sound.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CueMode {
    Off,
    /// Only while the user cannot see the change.
    Background,
    #[default]
    Always,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Equalizer(bool),
    Microphone(bool),
    Preset,
}

impl Cue {
    /// Mono audio at 48 kHz: up means on, down means off.
    pub fn sound(self) -> Vec<f32> {
        const E5: f32 = 659.3;
        const A5: f32 = 880.0;
        const E6: f32 = 1318.5;
        let mut notes = match self {
            Self::Equalizer(_) => vec![E5, A5],
            // Tells it apart from the equalizer without looking.
            Self::Microphone(_) => vec![A5, A5, E6],
            Self::Preset => vec![A5],
        };
        if let Self::Equalizer(false) | Self::Microphone(false) = self {
            notes.reverse();
        }
        tones(&notes, 0.1, 0.09)
    }
}

/// That many notes, loud enough for a game.
pub fn count(notes: usize) -> Vec<f32> {
    tones(&vec![1046.5; notes], 0.25, 0.22)
}

/// Falling notes.
pub fn end() -> Vec<f32> {
    tones(&[1046.5, 784.0, 523.3], 0.25, 0.15)
}

/// Notes that start `spacing` seconds apart.
fn tones(notes: &[f32], level: f32, spacing: f32) -> Vec<f32> {
    const LENGTH: f32 = 0.25;
    let rate = SAMPLE_RATE as f32;
    let spacing = (spacing * rate) as usize;
    let length = (LENGTH * rate) as usize;
    let mut sound = vec![0.0; (notes.len() - 1) * spacing + length];
    for (i, freq) in notes.iter().enumerate() {
        for (n, sample) in sound[i * spacing..][..length].iter_mut().enumerate() {
            let t = n as f32 / rate;
            let envelope = (t / 0.004).min(1.0) * (-t / 0.05).exp() * (1.0 - t / LENGTH);
            let wave = (TAU * freq * t).sin() + 0.2 * (TAU * 2.0 * freq * t).sin();
            *sample += level * envelope * wave;
        }
    }
    sound
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_are_short_soft_and_different() {
        let cues = [
            Cue::Equalizer(true),
            Cue::Equalizer(false),
            Cue::Microphone(true),
            Cue::Microphone(false),
            Cue::Preset,
        ];
        let sounds = cues.map(Cue::sound);
        for (i, sound) in sounds.iter().enumerate() {
            assert!(sound.len() < SAMPLE_RATE as usize / 2);
            let peak = sound.iter().fold(0.0f32, |p, x| p.max(x.abs()));
            assert!((0.05..0.2).contains(&peak), "{peak}");
            // No click at the ends.
            assert!(sound[0].abs() < 1e-3 && sound[sound.len() - 1].abs() < 1e-3);
            assert!(sounds[..i].iter().all(|other| other != sound));
        }
    }
}
