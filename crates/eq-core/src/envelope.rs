//! Measures how loud a sound is right now.

/// Follows the mean power of a sound, quickly upwards and slowly downwards.
#[derive(Clone, Copy)]
pub(crate) struct Envelope {
    attack: f32,
    release: f32,
    power: f32,
}

impl Envelope {
    pub fn new(sample_rate: f32, attack_seconds: f32, release_seconds: f32) -> Self {
        Self {
            attack: crate::weight(attack_seconds * sample_rate),
            release: crate::weight(release_seconds * sample_rate),
            power: 0.0,
        }
    }

    #[inline]
    pub fn push(&mut self, power: f32) {
        let weight = if power > self.power {
            self.attack
        } else {
            self.release
        };
        self.power += (power - self.power) * weight;
        // An invalid sample must not stay in here for good, and the processor is
        // slow with the tiny values that silence would lead to.
        if !(1e-20..=f32::MAX).contains(&self.power) {
            self.power = 0.0;
        }
    }

    pub fn power(&self) -> f32 {
        self.power
    }
}
