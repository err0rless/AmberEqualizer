//! The registers of every instruction set, and numbers with half precision.

/// # Safety
///
/// All functions need a CPU with the instruction set of the vector. Pointers have to
/// be valid for `LANES` numbers, but may have any alignment.
pub(super) trait Vector: Copy {
    const LANES: usize;
    /// Reads half precision numbers.
    unsafe fn load_half(from: *const u16) -> Self;
    unsafe fn splat(x: f32) -> Self;
    unsafe fn load(from: *const f32) -> Self;
    unsafe fn store(self, to: *mut f32);
    /// self + a * b
    unsafe fn add_product(self, a: Self, b: Self) -> Self;
    /// Asks for memory that is needed soon. The address may be anything.
    #[inline(always)]
    unsafe fn prefetch(_from: *const u8) {}
}

/// A number as it is stored in the weights.
///
/// # Safety
///
/// `load` needs the same as that of [`Vector`].
pub(super) trait Weight: Copy {
    /// The weights are more than the nearest cache can hold.
    const FAR: bool;
    unsafe fn load<V: Vector>(from: *const Self) -> V;
}

impl Weight for u16 {
    const FAR: bool = true;
    #[inline(always)]
    unsafe fn load<V: Vector>(from: *const Self) -> V {
        // SAFETY: the caller keeps the contract of the trait.
        unsafe { V::load_half(from) }
    }
}

impl Weight for f32 {
    const FAR: bool = false;
    #[inline(always)]
    unsafe fn load<V: Vector>(from: *const Self) -> V {
        // SAFETY: the caller keeps the contract of the trait.
        unsafe { V::load(from) }
    }
}

impl Vector for [f32; 4] {
    const LANES: usize = 4;
    #[inline(always)]
    unsafe fn splat(x: f32) -> Self {
        [x; 4]
    }
    #[inline(always)]
    unsafe fn load_half(from: *const u16) -> Self {
        // SAFETY: the caller keeps the contract of the trait.
        std::array::from_fn(|i| half_to_single(unsafe { *from.add(i) }))
    }
    #[inline(always)]
    unsafe fn load(from: *const f32) -> Self {
        // SAFETY: the caller keeps the contract of the trait.
        unsafe { from.cast::<Self>().read_unaligned() }
    }
    #[inline(always)]
    unsafe fn store(self, to: *mut f32) {
        // SAFETY: the caller keeps the contract of the trait.
        unsafe { to.cast::<Self>().write_unaligned(self) }
    }
    #[inline(always)]
    unsafe fn add_product(self, a: Self, b: Self) -> Self {
        std::array::from_fn(|i| self[i] + a[i] * b[i])
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use std::arch::x86_64::*;

    use super::Vector;

    impl Vector for __m512 {
        const LANES: usize = 16;
        #[inline(always)]
        unsafe fn splat(x: f32) -> Self {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm512_set1_ps(x) }
        }
        #[inline(always)]
        unsafe fn prefetch(from: *const u8) {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm_prefetch::<_MM_HINT_T0>(from.cast()) }
        }
        #[inline(always)]
        unsafe fn load_half(from: *const u16) -> Self {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm512_cvtph_ps(_mm256_loadu_si256(from.cast())) }
        }
        #[inline(always)]
        unsafe fn load(from: *const f32) -> Self {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm512_loadu_ps(from) }
        }
        #[inline(always)]
        unsafe fn store(self, to: *mut f32) {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm512_storeu_ps(to, self) }
        }
        #[inline(always)]
        unsafe fn add_product(self, a: Self, b: Self) -> Self {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm512_fmadd_ps(a, b, self) }
        }
    }

    impl Vector for __m256 {
        const LANES: usize = 8;
        #[inline(always)]
        unsafe fn splat(x: f32) -> Self {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm256_set1_ps(x) }
        }
        #[inline(always)]
        unsafe fn prefetch(from: *const u8) {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm_prefetch::<_MM_HINT_T0>(from.cast()) }
        }
        #[inline(always)]
        unsafe fn load_half(from: *const u16) -> Self {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm256_cvtph_ps(_mm_loadu_si128(from.cast())) }
        }
        #[inline(always)]
        unsafe fn load(from: *const f32) -> Self {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm256_loadu_ps(from) }
        }
        #[inline(always)]
        unsafe fn store(self, to: *mut f32) {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm256_storeu_ps(to, self) }
        }
        #[inline(always)]
        unsafe fn add_product(self, a: Self, b: Self) -> Self {
            // SAFETY: the caller keeps the contract of the trait.
            unsafe { _mm256_fmadd_ps(a, b, self) }
        }
    }
}

/// Longest panel.
const WIDEST: usize = 64;

/// Reads `width` numbers and fills up with zeros.
///
/// # Safety
///
/// `from` is valid for `width` numbers, and these are at most `N` vectors. See also
/// [`Vector`].
#[inline(always)]
pub(super) unsafe fn load_part<V: Vector, const N: usize>(
    from: *const f32,
    width: usize,
) -> [V; N] {
    // SAFETY: either all vectors are in the range, or they come from `all`, which has
    // room for the longest panel.
    unsafe {
        if width == N * V::LANES {
            return std::array::from_fn(|v| V::load(from.add(v * V::LANES)));
        }
        let mut all = [0.0f32; WIDEST];
        all.as_mut_ptr().copy_from_nonoverlapping(from, width);
        std::array::from_fn(|v| V::load(all.as_ptr().add(v * V::LANES)))
    }
}

/// Writes the first `width` numbers.
///
/// # Safety
///
/// `to` is valid for `width` numbers, and these are at most `N` vectors. See also
/// [`Vector`].
#[inline(always)]
pub(super) unsafe fn store_part<V: Vector, const N: usize>(x: &[V; N], to: *mut f32, width: usize) {
    // SAFETY: as in `load_part`.
    unsafe {
        if width == N * V::LANES {
            for (v, x) in x.iter().enumerate() {
                x.store(to.add(v * V::LANES));
            }
            return;
        }
        let mut all = [0.0f32; WIDEST];
        for (v, x) in x.iter().enumerate() {
            x.store(all.as_mut_ptr().add(v * V::LANES));
        }
        to.copy_from_nonoverlapping(all.as_ptr(), width);
    }
}

pub(super) fn half_to_single(h: u16) -> f32 {
    let sign = ((h & 0x8000) as u32) << 16;
    let exponent = ((h >> 10) & 0x1f) as u32;
    let mantissa = (h & 0x3ff) as u32;
    if exponent == 0 {
        // Zero and subnormal numbers are multiples of 2^-24.
        let value = mantissa as f32 / 16_777_216.0;
        return f32::from_bits(value.to_bits() | sign);
    }
    f32::from_bits(sign | (exponent + 112) << 23 | mantissa << 13)
}

/// Rounds to the nearest number, for values below 65504.
pub(super) fn single_to_half(x: f32) -> u16 {
    let sign = (x.to_bits() >> 16) as u16 & 0x8000;
    // The sum aligns the mantissa so that the last bits fall off with the
    // rounding of the addition.
    let magnitude = x.abs();
    let exponent = ((magnitude.to_bits() >> 23) as i32 - 127).max(-14);
    let unit = f32::from_bits(((exponent - 10 + 127) as u32) << 23);
    let steps = (magnitude / unit).round_ties_even() as u32;
    // `steps` has the implicit bit unless the number is subnormal.
    sign | (((exponent + 14) as u32) << 10).wrapping_add(steps) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nn::isa::test::noise;

    fn half(x: f32) -> f32 {
        half_to_single(single_to_half(x))
    }

    #[test]
    fn half_precision_is_rounded_correctly() {
        for x in noise(1000, 4) {
            assert!((half(x) - x).abs() <= x.abs() / 2048.0);
        }
        // Between 1 and the next number, exactly and nearly half way.
        let step = 1.0 / 1024.0;
        for (x, y) in [
            (0.0, 0.0),
            (1.0, 1.0),
            (1.0 + 0.5 * step, 1.0),
            (1.0 + 0.51 * step, 1.0 + step),
            (-1.9999, -2.0),
            (1e-9, 0.0),
            (6e-8, 5.960_464_5e-8),
            (-300.0, -300.0),
        ] {
            assert_eq!(half(x), y);
        }
    }
}
