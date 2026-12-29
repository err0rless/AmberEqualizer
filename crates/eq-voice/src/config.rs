use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize};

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
    /// Hold back voices other than the one in `print`. Without a print this has
    /// no effect.
    pub lock: bool,
    /// How sure the speaker lock has to be, from 0 (rather let somebody else
    /// through than cut the user) to 1 (the opposite).
    pub strictness: f32,
    /// The user's voice. It is kept while the lock is off.
    #[serde(deserialize_with = "readable_print")]
    pub print: Option<VoicePrint>,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            suppression: 1.0,
            lock: false,
            strictness: 0.5,
            print: None,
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

/// What identifies the user's voice, created by an [`Enroller`](crate::Enroller).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Stored", into = "Stored")]
pub struct VoicePrint(Arc<Vec<f32>>);

/// Changes whenever older prints become useless.
const VERSION: u32 = 0;

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    values: Vec<f32>,
}

impl VoicePrint {
    pub(crate) fn new(values: Vec<f32>) -> Self {
        Self(Arc::new(values))
    }
}

impl From<VoicePrint> for Stored {
    fn from(print: VoicePrint) -> Self {
        Self {
            version: VERSION,
            values: Arc::unwrap_or_clone(print.0),
        }
    }
}

impl TryFrom<Stored> for VoicePrint {
    type Error = &'static str;

    fn try_from(stored: Stored) -> Result<Self, Self::Error> {
        if stored.version != VERSION {
            return Err("voice print of another version");
        }
        Ok(Self::new(stored.values))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_round_trip() {
        let config = VoiceConfig {
            suppression: 0.7,
            lock: true,
            strictness: 0.2,
            print: Some(VoicePrint::new(vec![0.1, -0.5])),
        };
        let text = serde_json::to_string(&config).unwrap();
        assert_eq!(serde_json::from_str::<VoiceConfig>(&text).unwrap(), config);
    }

    #[test]
    fn unreadable_prints_are_dropped_but_the_rest_is_kept() {
        for print in [r#"{"version":999,"values":[]}"#, "7", "null"] {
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
