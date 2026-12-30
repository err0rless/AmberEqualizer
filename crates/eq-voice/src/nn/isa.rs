//! Which vector instructions to use.

use std::sync::OnceLock;

/// What the CPU offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Isa {
    #[cfg(target_arch = "x86_64")]
    Avx512,
    #[cfg(target_arch = "x86_64")]
    Avx2,
    Base,
}

pub(super) fn isa() -> Isa {
    #[cfg(test)]
    if let Some(isa) = test::FORCED.get() {
        return isa;
    }
    static ISA: OnceLock<Isa> = OnceLock::new();
    *ISA.get_or_init(|| {
        #[cfg(target_arch = "x86_64")]
        {
            // Every CPU with AVX-512 has AVX2, FMA and F16C as well.
            if is_x86_feature_detected!("avx512f") && is_x86_feature_detected!("avx512dq") {
                return Isa::Avx512;
            }
            if is_x86_feature_detected!("avx2")
                && is_x86_feature_detected!("fma")
                && is_x86_feature_detected!("f16c")
            {
                return Isa::Avx2;
            }
        }
        Isa::Base
    })
}

impl Isa {
    /// Outputs that are computed together: four vectors.
    pub(super) fn panel(self) -> usize {
        match self {
            #[cfg(target_arch = "x86_64")]
            Isa::Avx512 => 64,
            #[cfg(target_arch = "x86_64")]
            Isa::Avx2 => 32,
            Isa::Base => 16,
        }
    }
}

#[cfg(test)]
pub(crate) mod test {
    //! Help for the tests of all vector code.

    use std::cell::Cell;

    use super::*;

    thread_local! {
        /// Replaces the best instruction set in the current thread.
        pub(super) static FORCED: Cell<Option<Isa>> = const { Cell::new(None) };
    }

    /// Runs a test with every instruction set of this computer.
    pub(crate) fn with_each_isa(test: impl Fn()) {
        #[cfg(target_arch = "x86_64")]
        let faster = match isa() {
            Isa::Avx512 => &[Isa::Avx512, Isa::Avx2][..],
            Isa::Avx2 => &[Isa::Avx2],
            Isa::Base => &[],
        };
        #[cfg(not(target_arch = "x86_64"))]
        let faster = &[];
        for isa in faster.iter().chain(&[Isa::Base]) {
            FORCED.set(Some(*isa));
            test();
        }
        FORCED.set(None);
    }

    pub(crate) fn noise(n: usize, mut seed: u32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
            })
            .collect()
    }

    pub(crate) fn assert_close(x: &[f32], y: &[f32]) {
        assert_eq!(x.len(), y.len());
        for (x, y) in x.iter().zip(y) {
            assert!((x - y).abs() < 1e-4, "{x} instead of {y}");
        }
    }
}
