//! The voice print and how it is stored.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::encoder::Encoder;

/// What identifies the user's voice, created by an [`Enroller`](crate::Enroller).
///
/// It holds the recorded speech itself and not what the networks make of it, so
/// it stays valid when a later version brings other networks. That also makes it
/// personal data: it can be listened to. Cloning is cheap.
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct VoicePrint(Arc<[u8]>);

/// Changes whenever older prints become useless.
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    /// Base64 of one byte per sample.
    speech: String,
}

impl VoicePrint {
    /// Compresses speech at 16 kHz. The level does not matter.
    pub(crate) fn new(speech: &[f32]) -> Self {
        let peak = speech.iter().fold(1e-6f32, |peak, x| peak.max(x.abs()));
        Self(speech.iter().map(|x| compress(x / peak)).collect())
    }

    pub(crate) fn speech(&self) -> Vec<f32> {
        self.0.iter().map(|byte| expand(*byte)).collect()
    }
}

impl PartialEq for VoicePrint {
    fn eq(&self, other: &Self) -> bool {
        // Settings are compared often and nearly always share the same print.
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl std::fmt::Debug for VoicePrint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VoicePrint({} samples)", self.0.len())
    }
}

/// Steps that grow with the level (mu-law), which suits speech: the error stays
/// 35 dB below the signal at any level.
const MU: f32 = 255.0;

fn compress(x: f32) -> u8 {
    let level = (x.abs() * MU).ln_1p() / MU.ln_1p() * 127.0;
    level.round() as u8 | if x < 0.0 { 128 } else { 0 }
}

fn expand(byte: u8) -> f32 {
    let level = ((byte & 127) as f32 / 127.0 * MU.ln_1p()).exp_m1() / MU;
    if byte & 128 == 0 { level } else { -level }
}

impl From<VoicePrint> for Stored {
    fn from(print: VoicePrint) -> Self {
        Self {
            version: VERSION,
            speech: encode(&print.0),
        }
    }
}

impl TryFrom<Stored> for VoicePrint {
    type Error = &'static str;

    fn try_from(stored: Stored) -> Result<Self, Self::Error> {
        if stored.version != VERSION {
            return Err("voice print of another version");
        }
        let speech = decode(&stored.speech).ok_or("damaged voice print")?;
        if speech.len() < Encoder::SAMPLES {
            return Err("voice print is too short");
        }
        Ok(Self(speech.into()))
    }
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 without padding.
fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let bits = (0..3).fold(0u32, |bits, i| {
            bits << 8 | *group.get(i).unwrap_or(&0) as u32
        });
        for digit in 0..=group.len() {
            text.push(DIGITS[(bits >> (18 - 6 * digit)) as usize & 63] as char);
        }
    }
    text
}

fn decode(text: &str) -> Option<Vec<u8>> {
    let mut values = [None; 256];
    for (value, digit) in DIGITS.iter().enumerate() {
        values[*digit as usize] = Some(value as u32);
    }
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3 + 2);
    for group in text.as_bytes().chunks(4) {
        let mut bits = 0;
        for digit in group {
            bits = bits << 6 | values[*digit as usize]?;
        }
        bits <<= 6 * (4 - group.len());
        bytes.extend((1..group.len()).map(|i| (bits >> (24 - 8 * i)) as u8));
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_quiet_and_loud_speech_accurate() {
        for level in [1.0f32, 0.1, 0.01] {
            let x: Vec<f32> = (0..1000)
                .map(|i| (i as f32 * 0.1).sin() * if i < 10 { 1.0 } else { level })
                .collect();
            let peak = x.iter().fold(0f32, |peak, x| peak.max(x.abs()));
            let y = VoicePrint::new(&x).speech();
            let error: f32 = x[10..]
                .iter()
                .zip(&y[10..])
                .map(|(x, y)| (x / peak - y).powi(2))
                .sum();
            let power: f32 = x[10..].iter().map(|x| (x / peak).powi(2)).sum();
            assert!(10.0 * (power / error).log10() > 28.0, "at {level}");
        }
    }

    #[test]
    fn text_keeps_every_byte() {
        assert_eq!(encode(b"Man"), "TWFu");
        assert_eq!(encode(b"Ma"), "TWE");
        for length in 0..=9 {
            let bytes = [200, 1, 58, 115, 172, 229, 30, 87, 144][..length].to_vec();
            assert_eq!(decode(&encode(&bytes)).unwrap(), bytes);
        }
        assert_eq!(decode("TW!u"), None);
    }

    #[test]
    fn equal_prints_need_not_share_memory() {
        let speech: Vec<f32> = (0..99).map(|i| (i as f32).sin()).collect();
        let print = VoicePrint::new(&speech);
        assert_eq!(print, print.clone());
        assert_eq!(print, VoicePrint::new(&speech));
        assert_ne!(print, VoicePrint::new(&speech[1..]));
    }
}
