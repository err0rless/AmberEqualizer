//! The filters that every band consists of: their design, curve and state.

use std::f64::consts::PI;

use crate::{Band, FilterKind};

/// Normalised second order section (`a0 == 1`), RBJ cookbook design.
///
/// Equalizer APO uses the same formulas, so curves match in both backends as long
/// as the frequency is below half the sample rate. Only here it is limited to that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Coeffs {
    pub(crate) const IDENTITY: Self = Self {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
    };

    pub fn new(band: &Band, sample_rate: f32) -> Self {
        Self::design(
            band.kind,
            band.freq as f64,
            band.gain_db as f64,
            band.q as f64,
            sample_rate as f64,
        )
    }

    pub(crate) fn design(kind: FilterKind, freq: f64, gain_db: f64, q: f64, rate: f64) -> Self {
        let w = 2.0 * PI * freq.clamp(1.0, rate * 0.49) / rate;
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * q.max(0.01));
        let a = 10f64.powf(gain_db / 40.0);

        let (b, a) = match kind {
            FilterKind::Peak => (
                [1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a],
                [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a],
            ),
            FilterKind::LowShelf | FilterKind::HighShelf => {
                // A high shelf is a low shelf mirrored around fs/4.
                let (c, sign) = if kind == FilterKind::LowShelf {
                    (cos, 1.0)
                } else {
                    (-cos, -1.0)
                };
                let s = 2.0 * a.sqrt() * alpha;
                let (p, m) = (a + 1.0, a - 1.0);
                (
                    [
                        a * (p - m * c + s),
                        sign * 2.0 * a * (m - p * c),
                        a * (p - m * c - s),
                    ],
                    [p + m * c + s, sign * -2.0 * (m + p * c), p + m * c - s],
                )
            }
            FilterKind::LowPass => (
                [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0],
                [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
            ),
            FilterKind::HighPass => (
                [(1.0 + cos) / 2.0, -1.0 - cos, (1.0 + cos) / 2.0],
                [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
            ),
            FilterKind::Notch => (
                [1.0, -2.0 * cos, 1.0],
                [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
            ),
        };
        Self {
            b0: b[0] / a[0],
            b1: b[1] / a[0],
            b2: b[2] / a[0],
            a1: a[1] / a[0],
            a2: a[2] / a[0],
        }
    }

    /// Magnitude response in dB.
    pub fn response_db(&self, freq: f32, sample_rate: f32) -> f32 {
        let w = 2.0 * PI * freq as f64 / sample_rate as f64;
        // |b0 + b1 z^-1 + b2 z^-2|^2, written so it stays accurate near DC.
        let phi = 4.0 * (w / 2.0).sin().powi(2);
        let power = |c0: f64, c1: f64, c2: f64| {
            (c0 + c1 + c2).powi(2) + (c0 * c2 * phi - (c1 * (c0 + c2) + 4.0 * c0 * c2)) * phi
        };
        let ratio = power(self.b0, self.b1, self.b2) / power(1.0, self.a1, self.a2);
        (10.0 * ratio.max(1e-12).log10()) as f32
    }
}

/// Transposed direct form II delay line.
#[derive(Clone, Copy, Debug, Default)]
pub struct Delay {
    z1: f64,
    z2: f64,
}

impl Delay {
    #[inline]
    pub fn tick(&mut self, c: &Coeffs, x: f64) -> f64 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }

    /// Ends the decay in silence before the numbers get too small to be fast.
    pub fn settle(&mut self) {
        for z in [&mut self.z1, &mut self.z2] {
            if !(1e-30..=f64::MAX).contains(&z.abs()) {
                *z = 0.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(kind: FilterKind, gain: f64, q: f64, at: f32) -> f32 {
        Coeffs::design(kind, 1000.0, gain, q, 48_000.0).response_db(at, 48_000.0)
    }

    fn close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.05,
            "{actual} is not close to {expected}"
        );
    }

    #[test]
    fn peak_hits_gain_at_centre_only() {
        close(db(FilterKind::Peak, 6.0, 1.0, 1000.0), 6.0);
        close(db(FilterKind::Peak, -9.0, 4.0, 1000.0), -9.0);
        close(db(FilterKind::Peak, 6.0, 1.0, 10.0), 0.0);
        close(db(FilterKind::Peak, 6.0, 1.0, 23_000.0), 0.0);
    }

    #[test]
    fn shelves_reach_gain_on_their_side() {
        close(db(FilterKind::LowShelf, 6.0, 0.707, 10.0), 6.0);
        close(db(FilterKind::LowShelf, 6.0, 0.707, 1000.0), 3.0);
        close(db(FilterKind::LowShelf, 6.0, 0.707, 20_000.0), 0.0);
        close(db(FilterKind::HighShelf, -6.0, 0.707, 20_000.0), -6.0);
        close(db(FilterKind::HighShelf, -6.0, 0.707, 1000.0), -3.0);
        close(db(FilterKind::HighShelf, -6.0, 0.707, 10.0), 0.0);
    }

    #[test]
    fn pass_filters_and_notch() {
        close(db(FilterKind::LowPass, 0.0, 0.707, 1000.0), -3.01);
        close(db(FilterKind::HighPass, 0.0, 0.707, 1000.0), -3.01);
        assert!(db(FilterKind::LowPass, 0.0, 0.707, 10_000.0) < -38.0);
        assert!(db(FilterKind::HighPass, 0.0, 0.707, 100.0) < -38.0);
        assert!(db(FilterKind::Notch, 0.0, 5.0, 1000.0) < -60.0);
    }

    #[test]
    fn zero_gain_is_identity() {
        for kind in [
            FilterKind::Peak,
            FilterKind::LowShelf,
            FilterKind::HighShelf,
        ] {
            for f in [20.0, 1000.0, 15_000.0] {
                close(db(kind, 0.0, 1.0, f), 0.0);
            }
        }
    }
}
