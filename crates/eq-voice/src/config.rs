//! The settings of the microphone.

use serde::{Deserialize, Deserializer, Serialize};

use crate::{VoicePrint, finisher::BACKGROUND_DB};

/// What a [`VoiceProcessor`](crate::VoiceProcessor) should do.
///
/// Every setting can change while the processor runs, nothing requires a new
/// one. Cloning is cheap, the voice print is shared.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceConfig {
    /// How much noise is removed, from 0 (none, the signal is only delayed) to 1
    /// (all of it).
    pub suppression: f32,
    /// Remove noise with the small network alone. That takes about a third of the
    /// time and damages the voice slightly more.
    pub light: bool,
    /// Hold back voices other than the one in `print`. Without a print this has
    /// no effect.
    pub lock: bool,
    /// How sure the speaker lock has to be, from 0 (rather let somebody else
    /// through than cut the user) to 1 (the opposite).
    pub strictness: f32,
    /// The user's voice. It is kept while the lock is off.
    #[serde(deserialize_with = "readable_print")]
    pub print: Option<VoicePrint>,
    /// How the voice should sound.
    pub tone: Tone,
    /// Bring quiet and loud voices to the same level.
    pub leveling: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    #[default]
    Off,
    /// Listens to the voice and corrects what the microphone adds or drops.
    Auto,
    /// Less bass, more of what makes words easy to understand.
    Clear,
    /// More bass, less sharpness.
    Warm,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            suppression: 1.0,
            light: true,
            lock: false,
            strictness: 0.5,
            print: None,
            tone: Tone::Off,
            leveling: false,
        }
    }
}

impl VoiceConfig {
    /// Clamps every number into its range; non finite values become the default.
    pub fn sanitized(mut self) -> Self {
        let default = Self::default();
        let fix = |v: f32, neutral: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                neutral
            }
        };
        self.suppression = fix(self.suppression, default.suppression);
        self.strictness = fix(self.strictness, default.strictness);
        self
    }

    /// Whether leveling can make a quiet voice clearly louder although the
    /// background has this level in dB before the suppression.
    pub fn can_raise(&self, noise: f32) -> bool {
        const CLEARLY: f32 = 10.0;
        let left = noise + 20.0 * (self.dry_gain() + 1e-6).log10();
        left + CLEARLY < BACKGROUND_DB
    }

    /// Gain of the unprocessed signal that is mixed in.
    pub(crate) fn dry_gain(&self) -> f32 {
        (1.0 - self.suppression).powi(2)
    }

    /// The voice that the lock has to follow, unless it is off.
    pub(crate) fn locked_to(&self) -> Option<&VoicePrint> {
        self.print.as_ref().filter(|_| self.lock)
    }
}

/// Settings must stay loadable when a stored print is damaged or was made for
/// another model. The user then has to enrol again.
fn readable_print<'de, D: Deserializer<'de>>(source: D) -> Result<Option<VoicePrint>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Print(VoicePrint),
        Unreadable(serde::de::IgnoredAny),
    }
    Ok(match Option::<Stored>::deserialize(source)? {
        Some(Stored::Print(print)) => Some(print),
        Some(Stored::Unreadable(_)) | None => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_round_trip() {
        let config = VoiceConfig {
            suppression: 0.7,
            light: false,
            lock: true,
            strictness: 0.2,
            print: Some(VoicePrint::new(&[0.1, -0.5].repeat(24_000))),
            tone: Tone::Auto,
            leveling: true,
        };
        let text = serde_json::to_string(&config).unwrap();
        assert_eq!(serde_json::from_str::<VoiceConfig>(&text).unwrap(), config);
    }

    #[test]
    fn unreadable_prints_are_dropped_but_the_rest_is_kept() {
        for print in [
            r#"{"version":0,"values":[]}"#,
            r#"{"version":1,"speech":"%"}"#,
            r#"{"version":1,"speech":"TWFu"}"#,
            "7",
            "null",
        ] {
            let text = format!(r#"{{"suppression":0.3,"print":{print}}}"#);
            let config: VoiceConfig = serde_json::from_str(&text).unwrap();
            assert_eq!(config.suppression, 0.3);
            assert_eq!(config.print, None);
        }
        assert_eq!(
            serde_json::from_str::<VoiceConfig>("{}").unwrap(),
            VoiceConfig::default()
        );
    }

    #[test]
    fn sanitize_repairs_hostile_values() {
        let config = VoiceConfig {
            suppression: f32::NAN,
            strictness: 7.0,
            ..VoiceConfig::default()
        }
        .sanitized();
        assert_eq!((config.suppression, config.strictness), (1.0, 1.0));
    }
}
