//! Vector code. Every kernel is written once and compiled for AVX-512, for AVX2
//! and for any x86-64 or other CPU; the best version is chosen at run time.

use super::{
    isa::{Isa, isa},
    vector::Vector,
};

/// Declares a kernel whose loops the compiler vectorises for each instruction
/// set. Inside, `fma!(a, b, c)` is a * b + c in the fastest way available.
macro_rules! kernel {
    ($(#[$doc:meta])* fn $name:ident($($arg:ident: $ty:ty),* $(,)?) $body:block) => {
        $(#[$doc])*
        pub(crate) fn $name($($arg: $ty),*) {
            #[inline(always)]
            fn generic<const FMA: bool>($($arg: $ty),*) {
                #[allow(unused_macros)]
                macro_rules! fma {
                    ($a:expr, $b:expr, $c:expr) => {
                        if FMA { f32::mul_add($a, $b, $c) } else { $a * $b + $c }
                    };
                }
                $body
            }
            #[cfg(target_arch = "x86_64")]
            #[target_feature(enable = "avx512f,avx512dq,avx2,fma")]
            fn avx512($($arg: $ty),*) {
                generic::<true>($($arg),*)
            }
            #[cfg(target_arch = "x86_64")]
            #[target_feature(enable = "avx2,fma")]
            fn avx2($($arg: $ty),*) {
                generic::<true>($($arg),*)
            }
            match isa() {
                #[cfg(target_arch = "x86_64")]
                // SAFETY: `isa` has checked that the CPU has these features.
                Isa::Avx512 => unsafe { avx512($($arg),*) },
                #[cfg(target_arch = "x86_64")]
                // SAFETY: as above.
                Isa::Avx2 => unsafe { avx2($($arg),*) },
                Isa::Base => generic::<false>($($arg),*),
            }
        }
    };
}

/// Rational approximation, exact to a few units in the last place.
macro_rules! tanh {
    ($x:expr) => {{
        let x: f32 = f32::clamp($x, -7.905_331_6, 7.905_331_6);
        let s = x * x;
        let mut p = fma!(s, -2.760_768_5e-16, 2.000_188e-13);
        p = fma!(s, p, -8.604_672e-11);
        p = fma!(s, p, 5.122_297_1e-8);
        p = fma!(s, p, 1.485_722_4e-5);
        p = fma!(s, p, 6.372_619_3e-4);
        p = fma!(s, p, 4.893_524_6e-3);
        let mut q = fma!(s, 1.198_258_4e-6, 1.185_347_1e-4);
        q = fma!(s, q, 2.268_434_6e-3);
        q = fma!(s, q, 4.893_525e-3);
        x * p / q
    }};
}

macro_rules! sigmoid {
    ($x:expr) => {
        fma!(tanh!(0.5 * $x), 0.5, 0.5)
    };
}

kernel! {
    fn tanh(x: &mut [f32]) {
        for x in x {
            *x = tanh!(*x);
        }
    }
}

kernel! {
    fn sigmoid(x: &mut [f32]) {
        for x in x {
            *x = sigmoid!(*x);
        }
    }
}

kernel! {
    fn relu(x: &mut [f32]) {
        for x in x {
            *x = x.max(0.0);
        }
    }
}

kernel! {
    /// y += x
    fn add(y: &mut [f32], x: &[f32]) {
        debug_assert_eq!(x.len(), y.len());
        for (y, x) in y.iter_mut().zip(x) {
            *y += x;
        }
    }
}

kernel! {
    /// y *= x
    fn multiply(y: &mut [f32], x: &[f32]) {
        debug_assert_eq!(x.len(), y.len());
        for (y, x) in y.iter_mut().zip(x) {
            *y *= x;
        }
    }
}

kernel! {
    /// y += a * x
    fn axpy(y: &mut [f32], a: f32, x: &[f32]) {
        debug_assert_eq!(x.len(), y.len());
        for (y, x) in y.iter_mut().zip(x) {
            *y = fma!(a, *x, *y);
        }
    }
}

kernel! {
    /// Swaps rows and columns. `x` has `columns` columns.
    fn transpose(x: &[f32], columns: usize, y: &mut [f32]) {
        const SIDE: usize = 16;
        let rows = x.len() / columns;
        assert!(y.len() == x.len());
        for top in (0..rows).step_by(SIDE) {
            for (column, y) in y.chunks_exact_mut(rows).enumerate() {
                let y = &mut y[top..(top + SIDE).min(rows)];
                let x = x[top * columns + column..].iter().step_by(columns);
                for (y, x) in y.iter_mut().zip(x) {
                    *y = *x;
                }
            }
        }
    }
}

kernel! {
    /// Scalar products of `y` with parts of `x` that start `step` numbers apart.
    fn dots(out: &mut [f32], x: &[f32], step: usize, y: &[f32]) {
        const LANES: usize = 16;
        for (out, x) in out.iter_mut().zip(x.windows(y.len()).step_by(step)) {
            let mut sum = [0.0; LANES];
            let (xs, ys) = (x.chunks_exact(LANES), y.chunks_exact(LANES));
            let rest = xs.remainder().iter().zip(ys.remainder()).map(|(x, y)| x * y).sum::<f32>();
            for (x, y) in xs.zip(ys) {
                for ((s, x), y) in sum.iter_mut().zip(x).zip(y) {
                    *s = fma!(*x, *y, *s);
                }
            }
            *out = sum.iter().sum::<f32>() + rest;
        }
    }
}

kernel! {
    /// x = x * scale + bias for every row
    fn scale_and_shift(x: &mut [f32], scale: &[f32], bias: &[f32]) {
        for x in x.chunks_exact_mut(scale.len()) {
            for ((x, s), b) in x.iter_mut().zip(scale).zip(bias) {
                *x = fma!(*x, *s, *b);
            }
        }
    }
}

kernel! {
    /// Convolution over three neighbouring rows of `CHANNELS` that does not mix
    /// them. Row n of the output looks at the input around row n * down / up and
    /// has the weights of n % up. Rows beyond the edge are empty.
    fn depthwise(y: &mut [f32], x: &[f32], down: usize, up: usize, weights: &[f32]) {
        const CHANNELS: usize = 64;
        let (x, _) = x.as_chunks::<CHANNELS>();
        let (y, _) = y.as_chunks_mut::<CHANNELS>();
        let (weights, _) = weights.as_chunks::<CHANNELS>();
        for (n, y) in y.iter_mut().enumerate() {
            let center = n * down / up;
            let weights = &weights[n % up * 3..][..3];
            let mut sum = [0.0; CHANNELS];
            for (k, w) in weights.iter().enumerate() {
                let Some(x) = (center + k).checked_sub(1).and_then(|row| x.get(row)) else {
                    continue;
                };
                for ((s, x), w) in sum.iter_mut().zip(x).zip(w) {
                    *s = fma!(*x, *w, *s);
                }
            }
            *y = sum;
        }
    }
}

kernel! {
    /// Normalises every row of `width` to zero mean and unit variance.
    fn normalize(x: &mut [f32], width: usize, epsilon: f32) {
        const LANES: usize = 16;
        for x in x.chunks_exact_mut(width) {
            let n = width as f32;
            let mut sum = [0.0; LANES];
            for x in x.chunks_exact(LANES) {
                for (s, x) in sum.iter_mut().zip(x) {
                    *s += x;
                }
            }
            let rest = x.chunks_exact(LANES).remainder().iter().sum::<f32>();
            let mean = (sum.iter().sum::<f32>() + rest) / n;
            let mut sum = [0.0; LANES];
            for x in x.chunks_exact(LANES) {
                for (s, x) in sum.iter_mut().zip(x) {
                    *s = fma!(x - mean, x - mean, *s);
                }
            }
            let rest = x.chunks_exact(LANES).remainder().iter().map(|x| (x - mean) * (x - mean)).sum::<f32>();
            let variance = (sum.iter().sum::<f32>() + rest) / n;
            let scale = 1.0 / (variance + epsilon).sqrt();
            for x in x {
                *x = (*x - mean) * scale;
            }
        }
    }
}

kernel! {
    /// Finishes an LSTM step for rows of `n` cells. `gates` holds input, output,
    /// forget and cell gate of each row.
    fn lstm(n: usize, gates: &[f32], cells: &mut [f32], hidden: &mut [f32]) {
        let rows = cells.chunks_exact_mut(n).zip(hidden.chunks_exact_mut(n));
        for ((cell, hidden), gates) in rows.zip(gates.chunks_exact(4 * n)) {
            let (i, rest) = gates.split_at(n);
            let (o, rest) = rest.split_at(n);
            let (f, g) = rest.split_at(n);
            let g = &g[..n];
            for k in 0..n {
                let c = fma!(sigmoid!(f[k]), cell[k], sigmoid!(i[k]) * tanh!(g[k]));
                cell[k] = c;
                hidden[k] = sigmoid!(o[k]) * tanh!(c);
            }
        }
    }
}

kernel! {
    /// Finishes a GRU step for rows of `n` cells. `x` and `h` hold the reset, update
    /// and new gate as computed from the input and from the old hidden state.
    fn gru(n: usize, x: &[f32], h: &[f32], hidden: &mut [f32]) {
        let gates = x.chunks_exact(3 * n).zip(h.chunks_exact(3 * n));
        for (hidden, (x, h)) in hidden.chunks_exact_mut(n).zip(gates) {
            let (xr, rest) = x.split_at(n);
            let (xz, xn) = rest.split_at(n);
            let (hr, rest) = h.split_at(n);
            let (hz, hn) = rest.split_at(n);
            let (xn, hn) = (&xn[..n], &hn[..n]);
            for k in 0..n {
                let r = sigmoid!(xr[k] + hr[k]);
                let z = sigmoid!(xz[k] + hz[k]);
                let new = tanh!(fma!(r, hn[k], xn[k]));
                hidden[k] = fma!(z, hidden[k] - new, new);
            }
        }
    }
}

kernel! {
    /// Turns scores into weights that sum to one.
    fn softmax(x: &mut [f32]) {
        const LANES: usize = 16;
        let mut tops = [f32::MIN; LANES];
        for x in x.chunks(LANES) {
            for (top, x) in tops.iter_mut().zip(x) {
                *top = if *x > *top { *x } else { *top };
            }
        }
        let top = tops.into_iter().fold(f32::MIN, f32::max);
        for x in x.iter_mut() {
            // exp(x) = 2^n * exp(r) with r in +-ln(2)/2
            let v = (*x - top).max(-87.0);
            let n = (v * std::f32::consts::LOG2_E).round_ties_even();
            let r = fma!(n, -std::f32::consts::LN_2, v);
            let mut p = fma!(r, 1.0 / 720.0, 1.0 / 120.0);
            p = fma!(p, r, 1.0 / 24.0);
            p = fma!(p, r, 1.0 / 6.0);
            p = fma!(p, r, 0.5);
            p = fma!(p, r, 1.0);
            p = fma!(p, r, 1.0);
            // SAFETY: n is between -126 and 0.
            let power = unsafe { n.to_int_unchecked::<i32>() };
            *x = p * f32::from_bits(((power + 127) << 23) as u32);
        }
        let mut sum = [0.0; LANES];
        for x in x.chunks_exact(LANES) {
            for (s, x) in sum.iter_mut().zip(x) {
                *s += x;
            }
        }
        let sum = sum.iter().sum::<f32>() + x.chunks_exact(LANES).remainder().iter().sum::<f32>();
        let scale = 1.0 / sum;
        for x in x {
            *x *= scale;
        }
    }
}

/// Adds weighted rows to `y`, for any number of independent sums side by side: `y`
/// holds one row of `width` for each of them, `weights` one number for every row
/// that goes into a sum, and `rows` these rows, all for the first sum first.
/// `width` is a multiple of 16.
pub(crate) fn add_weighted(y: &mut [f32], width: usize, weights: &[f32], rows: &[f32]) {
    let sums = y.len() / width;
    assert!(width.is_multiple_of(16) && y.len() == sums * width);
    assert!(weights.len().is_multiple_of(sums) && rows.len() == weights.len() * width);
    // SAFETY: the sizes are checked above, `isa` has checked the features.
    unsafe {
        match isa() {
            #[cfg(target_arch = "x86_64")]
            Isa::Avx512 => add_weighted_avx512(y, width, weights, rows),
            #[cfg(target_arch = "x86_64")]
            Isa::Avx2 => add_weighted_avx2(y, width, weights, rows),
            Isa::Base => add_weighted_with::<[f32; 4]>(y, width, weights, rows),
        }
    }
}

/// # Safety
///
/// The CPU has the features. The rest is the contract of [`add_weighted_with`].
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx512f,avx512dq,avx2,fma")]
unsafe fn add_weighted_avx512(y: &mut [f32], width: usize, weights: &[f32], rows: &[f32]) {
    // SAFETY: the caller keeps the contract, the features are on.
    unsafe { add_weighted_with::<std::arch::x86_64::__m512>(y, width, weights, rows) }
}

/// # Safety
///
/// As for [`add_weighted_avx512`].
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma,f16c")]
unsafe fn add_weighted_avx2(y: &mut [f32], width: usize, weights: &[f32], rows: &[f32]) {
    // SAFETY: the caller keeps the contract, the features are on.
    unsafe { add_weighted_with::<std::arch::x86_64::__m256>(y, width, weights, rows) }
}

/// # Safety
///
/// The sizes are those that [`add_weighted`] checks. See also [`Vector`].
#[inline(always)]
unsafe fn add_weighted_with<V: Vector>(y: &mut [f32], width: usize, weights: &[f32], rows: &[f32]) {
    let sums = y.len() / width;
    let count = weights.len() / sums;
    let mut sum = 0;
    while sum < sums {
        let y = y[sum * width..].as_mut_ptr();
        let weights = weights[sum * count..].as_ptr();
        let rows = rows[sum * count * width..].as_ptr();
        // About eight vectors at once keep the processor busy while it waits for the
        // sums.
        // SAFETY: no call has more sums than there are left.
        unsafe {
            if sums - sum >= 8 && width == V::LANES {
                weighted_columns::<V, 8, 1>(y, width, count, weights, rows);
                sum += 8;
            } else if sums - sum >= 4 {
                weighted_columns::<V, 4, 2>(y, width, count, weights, rows);
                sum += 4;
            } else {
                weighted_columns::<V, 1, 8>(y, width, count, weights, rows);
                sum += 1;
            }
        }
    }
}

/// All columns of `S` sums, with up to `N` vectors at once.
///
/// # Safety
///
/// `y` is valid for `S` rows of `width`, `weights` for `S` times `count` numbers and
/// `rows` for a row of `width` for each of them. `width` consists of whole vectors. See
/// also [`Vector`].
#[inline(always)]
unsafe fn weighted_columns<V: Vector, const S: usize, const N: usize>(
    y: *mut f32,
    width: usize,
    count: usize,
    weights: *const f32,
    rows: *const f32,
) {
    let mut at = 0;
    while at < width {
        // SAFETY: no block has more vectors than there are left in a row.
        unsafe {
            let (y, rows) = (y.add(at), rows.add(at));
            let left = (width - at) / V::LANES;
            at += V::LANES
                * if N >= 8 && left >= 8 {
                    weighted_block::<V, S, 8>(y, width, count, weights, rows)
                } else if N >= 6 && left >= 6 {
                    weighted_block::<V, S, 6>(y, width, count, weights, rows)
                } else if N >= 4 && left >= 4 {
                    weighted_block::<V, S, 4>(y, width, count, weights, rows)
                } else if N >= 2 && left >= 2 {
                    weighted_block::<V, S, 2>(y, width, count, weights, rows)
                } else {
                    weighted_block::<V, S, 1>(y, width, count, weights, rows)
                };
        }
    }
}

/// Returns the number of vectors.
///
/// # Safety
///
/// As for [`weighted_columns`], but the pointers start `N` vectors or more before the
/// end of a row.
#[inline(always)]
unsafe fn weighted_block<V: Vector, const S: usize, const N: usize>(
    y: *mut f32,
    width: usize,
    count: usize,
    weights: *const f32,
    rows: *const f32,
) -> usize {
    // SAFETY: every access is in one of the `S` rows of `y`, or the `S` times `count` rows
    // of `rows`, and at most `N` vectors behind the start.
    unsafe {
        let mut sum: [[V; N]; S] = std::array::from_fn(|s| {
            std::array::from_fn(|v| V::load(y.add(s * width + v * V::LANES)))
        });
        for i in 0..count {
            for (s, sum) in sum.iter_mut().enumerate() {
                let i = s * count + i;
                let weight = V::splat(*weights.add(i));
                let row = rows.add(i * width);
                for (v, sum) in sum.iter_mut().enumerate() {
                    *sum = sum.add_product(weight, V::load(row.add(v * V::LANES)));
                }
            }
        }
        for (s, sum) in sum.iter().enumerate() {
            for (v, sum) in sum.iter().enumerate() {
                sum.store(y.add(s * width + v * V::LANES));
            }
        }
    }
    N
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nn::isa::test::{assert_close, noise, with_each_isa};

    #[test]
    fn weighted_rows_are_added_to_the_right_sums() {
        with_each_isa(|| {
            for (sums, width, count) in [(1, 272, 9), (13, 16, 5), (6, 32, 20), (7, 80, 3)] {
                let weights = noise(sums * count, 1);
                let rows = noise(weights.len() * width, 2);
                let mut y = noise(sums * width, 3);
                let mut want = y.clone();
                for (i, (weight, row)) in weights.iter().zip(rows.chunks(width)).enumerate() {
                    let want = &mut want[i / count * width..][..width];
                    for (want, x) in want.iter_mut().zip(row) {
                        *want += weight * x;
                    }
                }
                add_weighted(&mut y, width, &weights, &rows);
                assert_close(&y, &want);
            }
        });
    }

    #[test]
    fn rows_and_columns_are_swapped() {
        with_each_isa(|| {
            let x = noise(35 * 20, 1);
            let mut y = vec![0.0; x.len()];
            transpose(&x, 20, &mut y);
            for (i, y) in y.iter().enumerate() {
                assert_eq!(*y, x[i % 35 * 20 + i / 35]);
            }
        });
    }

    #[test]
    fn convolution_leaves_out_what_is_beyond_the_edge() {
        with_each_isa(|| {
            let x = noise(4 * 64, 1);
            let w = noise(2 * 3 * 64, 2);
            let at = |row: usize, n: usize| x.get(row.wrapping_sub(1) * 64 + n);
            for (down, up, rows) in [(2, 1, 2), (1, 2, 8)] {
                let mut y = vec![0.0; rows * 64];
                depthwise(&mut y, &x, down, up, &w);
                let want: Vec<f32> = (0..y.len())
                    .map(|i| {
                        let (row, n) = (i / 64, i % 64);
                        let w = &w[row % up * 3 * 64..];
                        let sum = (0..3).filter_map(|k| {
                            let center = row * down / up;
                            (center + k > 0)
                                .then(|| at(center + k, n))?
                                .map(|x| x * w[k * 64 + n])
                        });
                        sum.sum()
                    })
                    .collect();
                assert_close(&y, &want);
            }
        });
    }

    #[test]
    fn activations_match_the_standard_library() {
        with_each_isa(|| {
            let x: Vec<f32> = (-200..=200).map(|i| i as f32 * 0.06).collect();
            let (mut t, mut s) = (x.clone(), x.clone());
            tanh(&mut t);
            sigmoid(&mut s);
            for i in 0..x.len() {
                assert!((t[i] - x[i].tanh()).abs() < 1e-6);
                assert!((s[i] - 1.0 / (1.0 + (-x[i]).exp())).abs() < 1e-6);
            }
            let mut p = x.clone();
            softmax(&mut p);
            let sum: f32 = x.iter().map(|x| (x - 12.0).exp()).sum();
            for i in 0..x.len() {
                assert!((p[i] - (x[i] - 12.0).exp() / sum).abs() < 1e-7);
            }
        });
    }

    #[test]
    fn normalize_gives_zero_mean_and_unit_variance() {
        with_each_isa(|| {
            let mut x: Vec<f32> = noise(77, 5).iter().map(|x| x * 3.0 + 1.0).collect();
            normalize(&mut x, 77, 0.0);
            let mean = x.iter().sum::<f32>() / 77.0;
            let variance = x.iter().map(|x| x * x).sum::<f32>() / 77.0;
            assert!(mean.abs() < 1e-5 && (variance - 1.0).abs() < 1e-4);
        });
    }
}
