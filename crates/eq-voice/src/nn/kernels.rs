//! Vector code. Every kernel is written once and compiled for AVX-512, for AVX2
//! and for any x86-64 or other CPU; the best version is chosen at run time.

use std::{mem::MaybeUninit, ops::Range, sync::OnceLock};

use super::Aligned;

/// What the CPU offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Isa {
    #[cfg(target_arch = "x86_64")]
    Avx512,
    #[cfg(target_arch = "x86_64")]
    Avx2,
    Base,
}

fn isa() -> Isa {
    #[cfg(test)]
    if let Some(isa) = tests::FORCED.get() {
        return isa;
    }
    static ISA: OnceLock<Isa> = OnceLock::new();
    *ISA.get_or_init(|| {
        #[cfg(target_arch = "x86_64")]
        {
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
                // SAFETY: `isa` has checked that the CPU has these features.
                #[cfg(target_arch = "x86_64")]
                Isa::Avx512 => unsafe { avx512($($arg),*) },
                #[cfg(target_arch = "x86_64")]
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
        for (y, x) in y.iter_mut().zip(x) {
            *y += x;
        }
    }
}

kernel! {
    /// y *= x
    fn multiply(y: &mut [f32], x: &[f32]) {
        for (y, x) in y.iter_mut().zip(x) {
            *y *= x;
        }
    }
}

kernel! {
    /// y += a * x
    fn axpy(y: &mut [f32], a: f32, x: &[f32]) {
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
            Isa::Avx512 => x86::add_weighted_avx512(y, width, weights, rows),
            #[cfg(target_arch = "x86_64")]
            Isa::Avx2 => x86::add_weighted_avx2(y, width, weights, rows),
            Isa::Base => add_weighted_with::<[f32; 4]>(y, width, weights, rows),
        }
    }
}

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
#[inline(always)]
unsafe fn weighted_block<V: Vector, const S: usize, const N: usize>(
    y: *mut f32,
    width: usize,
    count: usize,
    weights: *const f32,
    rows: *const f32,
) -> usize {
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

/// A fully connected layer: y = x * weights + bias.
pub(crate) struct Linear {
    inputs: usize,
    outputs: usize,
    /// Panels of `isa().panel()` outputs with one row per input, in half
    /// precision: reading the weights takes longer than calculating with them.
    weights: Aligned<u16>,
    /// Padded to whole panels.
    bias: Aligned<f32>,
}

impl Isa {
    /// Outputs that are computed together: four vectors.
    fn panel(self) -> usize {
        match self {
            #[cfg(target_arch = "x86_64")]
            Isa::Avx512 => 64,
            #[cfg(target_arch = "x86_64")]
            Isa::Avx2 => 32,
            Isa::Base => 16,
        }
    }
}

impl Linear {
    /// `weights` is in row major order with one row per output.
    pub(crate) fn new(inputs: usize, outputs: usize, weights: &[f32], bias: &[f32]) -> Self {
        assert_eq!(weights.len(), inputs * outputs);
        assert_eq!(bias.len(), outputs);
        let panel = isa().panel();
        let padded = outputs.next_multiple_of(panel);
        let mut packed = Vec::with_capacity(padded * inputs);
        for start in (0..outputs).step_by(panel) {
            for i in 0..inputs {
                let row = (start..start + panel).map(|o| {
                    weights
                        .get(o * inputs + i)
                        .map_or(0, |w| single_to_half(*w))
                });
                packed.extend(row);
            }
        }
        let mut bias = bias.to_vec();
        bias.resize(padded, 0.0);
        Self {
            inputs,
            outputs,
            weights: Aligned::new(&packed),
            bias: Aligned::new(&bias),
        }
    }

    pub(crate) fn inputs(&self) -> usize {
        self.inputs
    }

    pub(crate) fn outputs(&self) -> usize {
        self.outputs
    }

    /// Applies the layer to every row of `x`.
    pub(crate) fn run(&self, x: &[f32], y: &mut [f32]) {
        self.run_part(0..self.inputs, x, y);
    }

    /// Starts with the first inputs only: `x` has rows of `inputs.len()`. If these
    /// are not the first ones, `y` has to hold the result of those before.
    pub(crate) fn run_part(&self, inputs: Range<usize>, x: &[f32], y: &mut [f32]) {
        let rows = x.len() / inputs.len();
        assert!(inputs.end <= self.inputs);
        assert_eq!(x.len(), rows * inputs.len());
        assert_eq!(y.len(), rows * self.outputs);
        // SAFETY: the sizes are checked above, `isa` has checked the features.
        unsafe {
            match isa() {
                #[cfg(target_arch = "x86_64")]
                Isa::Avx512 => x86::run_avx512(self, inputs, x, y),
                #[cfg(target_arch = "x86_64")]
                Isa::Avx2 => x86::run_avx2(self, inputs, x, y),
                Isa::Base => run::<[f32; 4], 6, 3, 2, 2>(self, inputs, x, y),
            }
        }
    }

    /// Gets the weights of some inputs ready for many calls with a single row.
    pub(crate) fn part<'a>(
        &'a self,
        inputs: Range<usize>,
        space: &'a mut Aligned<f32>,
    ) -> Part<'a> {
        /// Numbers that fit into the nearest cache.
        const NEAR: usize = 48 * 1024 / 4;
        assert!(inputs.end <= self.inputs);
        let panel = isa().panel();
        let size = self.bias.len() * inputs.len();
        if size <= NEAR {
            space.resize(size);
            let to = space.chunks_exact_mut(panel * inputs.len());
            for (from, to) in self.weights.chunks_exact(panel * self.inputs).zip(to) {
                unpack(&from[inputs.start * panel..inputs.end * panel], to);
            }
        }
        Part {
            layer: self,
            unpacked: (size <= NEAR).then_some(space),
            inputs,
        }
    }
}

/// Some inputs of a layer.
pub(crate) struct Part<'a> {
    layer: &'a Linear,
    inputs: Range<usize>,
    /// The weights with full precision, which are quicker to read.
    unpacked: Option<&'a [f32]>,
}

impl Part<'_> {
    /// Like `Linear::run_part` for a single row.
    pub(crate) fn run(&self, x: &[f32], y: &mut [f32]) {
        assert_eq!(x.len(), self.inputs.len());
        assert_eq!(y.len(), self.layer.outputs);
        let Some(weights) = self.unpacked else {
            return self.layer.run_part(self.inputs.clone(), x, y);
        };
        let first = self.inputs.start == 0;
        // SAFETY: the sizes are checked above, `isa` has checked the features.
        unsafe {
            match isa() {
                #[cfg(target_arch = "x86_64")]
                Isa::Avx512 => x86::row_avx512(self.layer, weights, first, x, y),
                #[cfg(target_arch = "x86_64")]
                Isa::Avx2 => x86::row_avx2(self.layer, weights, first, x, y),
                Isa::Base => {
                    let stride = isa().panel() * x.len();
                    row::<[f32; 4], f32>(self.layer, weights, stride, first, x, y)
                }
            }
        }
    }
}

fn unpack(from: &[u16], to: &mut [f32]) {
    assert_eq!(from.len(), to.len());
    let to = to.as_mut_ptr();
    // SAFETY: the sizes are checked above, `isa` has checked the features.
    unsafe {
        match isa() {
            #[cfg(target_arch = "x86_64")]
            Isa::Avx512 => x86::unpack_avx512(from, to),
            #[cfg(target_arch = "x86_64")]
            Isa::Avx2 => x86::unpack_avx2(from, to),
            Isa::Base => unpack_with::<[f32; 4]>(from, to),
        }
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
fn single_to_half(x: f32) -> u16 {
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

trait Vector: Copy {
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
trait Weight: Copy {
    /// The weights are more than the nearest cache can hold.
    const FAR: bool;
    unsafe fn load<V: Vector>(from: *const Self) -> V;
}

impl Weight for u16 {
    const FAR: bool = true;
    #[inline(always)]
    unsafe fn load<V: Vector>(from: *const Self) -> V {
        unsafe { V::load_half(from) }
    }
}

impl Weight for f32 {
    const FAR: bool = false;
    #[inline(always)]
    unsafe fn load<V: Vector>(from: *const Self) -> V {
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
        std::array::from_fn(|i| half_to_single(unsafe { *from.add(i) }))
    }
    #[inline(always)]
    unsafe fn load(from: *const f32) -> Self {
        unsafe { from.cast::<Self>().read_unaligned() }
    }
    #[inline(always)]
    unsafe fn store(self, to: *mut f32) {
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

    use std::ops::Range;

    use super::{Linear, Vector, add_weighted_with, row, run, unpack_with};

    impl Vector for __m512 {
        const LANES: usize = 16;
        #[inline(always)]
        unsafe fn splat(x: f32) -> Self {
            unsafe { _mm512_set1_ps(x) }
        }
        #[inline(always)]
        unsafe fn prefetch(from: *const u8) {
            unsafe { _mm_prefetch::<_MM_HINT_T0>(from.cast()) }
        }
        #[inline(always)]
        unsafe fn load_half(from: *const u16) -> Self {
            unsafe { _mm512_cvtph_ps(_mm256_loadu_si256(from.cast())) }
        }
        #[inline(always)]
        unsafe fn load(from: *const f32) -> Self {
            unsafe { _mm512_loadu_ps(from) }
        }
        #[inline(always)]
        unsafe fn store(self, to: *mut f32) {
            unsafe { _mm512_storeu_ps(to, self) }
        }
        #[inline(always)]
        unsafe fn add_product(self, a: Self, b: Self) -> Self {
            unsafe { _mm512_fmadd_ps(a, b, self) }
        }
    }

    impl Vector for __m256 {
        const LANES: usize = 8;
        #[inline(always)]
        unsafe fn splat(x: f32) -> Self {
            unsafe { _mm256_set1_ps(x) }
        }
        #[inline(always)]
        unsafe fn prefetch(from: *const u8) {
            unsafe { _mm_prefetch::<_MM_HINT_T0>(from.cast()) }
        }
        #[inline(always)]
        unsafe fn load_half(from: *const u16) -> Self {
            unsafe { _mm256_cvtph_ps(_mm_loadu_si128(from.cast())) }
        }
        #[inline(always)]
        unsafe fn load(from: *const f32) -> Self {
            unsafe { _mm256_loadu_ps(from) }
        }
        #[inline(always)]
        unsafe fn store(self, to: *mut f32) {
            unsafe { _mm256_storeu_ps(to, self) }
        }
        #[inline(always)]
        unsafe fn add_product(self, a: Self, b: Self) -> Self {
            unsafe { _mm256_fmadd_ps(a, b, self) }
        }
    }

    /// Declares the generic functions for one instruction set. The numbers are how
    /// many rows of one to four vectors fit into the registers.
    macro_rules! versions {
        ($features:literal, $vector:ty, [$($rows:literal),*], $run:ident, $row:ident, $unpack:ident, $add_weighted:ident) => {
            #[target_feature(enable = $features)]
            pub(super) unsafe fn $run(layer: &Linear, inputs: Range<usize>, x: &[f32], y: &mut [f32]) {
                unsafe { run::<$vector, $($rows),*>(layer, inputs, x, y) }
            }
            #[target_feature(enable = $features)]
            pub(super) unsafe fn $row(layer: &Linear, weights: &[f32], first: bool, x: &[f32], y: &mut [f32]) {
                unsafe { row::<$vector, f32>(layer, weights, 4 * <$vector>::LANES * x.len(), first, x, y) }
            }
            #[target_feature(enable = $features)]
            pub(super) unsafe fn $unpack(from: &[u16], to: *mut f32) {
                unsafe { unpack_with::<$vector>(from, to) }
            }
            #[target_feature(enable = $features)]
            pub(super) unsafe fn $add_weighted(y: &mut [f32], width: usize, weights: &[f32], rows: &[f32]) {
                unsafe { add_weighted_with::<$vector>(y, width, weights, rows) }
            }
        };
    }
    versions!(
        "avx512f,avx512dq,avx2,fma",
        __m512,
        [12, 12, 8, 6],
        run_avx512,
        row_avx512,
        unpack_avx512,
        add_weighted_avx512
    );
    versions!(
        "avx2,fma,f16c",
        __m256,
        [8, 6, 4, 3],
        run_avx2,
        row_avx2,
        unpack_avx2,
        add_weighted_avx2
    );
}

#[inline(always)]
unsafe fn unpack_with<V: Vector>(from: &[u16], to: *mut f32) {
    for (i, from) in from.chunks_exact(V::LANES).enumerate() {
        unsafe { V::load_half(from.as_ptr()).store(to.add(i * V::LANES)) };
    }
}

/// Matrix product of some inputs with all their weights. `R1` to `R4` are the rows
/// that are computed together if a panel has one to four vectors in use.
#[inline(always)]
unsafe fn run<V: Vector, const R1: usize, const R2: usize, const R3: usize, const R4: usize>(
    layer: &Linear,
    inputs: Range<usize>,
    x: &[f32],
    y: &mut [f32],
) {
    /// Weights that are worth unpacking for this many rows. They still fit into
    /// the nearest cache together with the rows.
    const SPACE: usize = 128 * 64;
    const MANY: usize = 12;

    let panel = 4 * V::LANES;
    let rows = x.len() / inputs.len();
    let first = inputs.start == 0;
    let all = layer.weights.chunks_exact(panel * layer.inputs);
    if rows == 1 {
        let weights = &layer.weights[inputs.start * panel..];
        return unsafe { row::<V, u16>(layer, weights, panel * layer.inputs, first, x, y) };
    }
    #[repr(align(64))]
    struct Space([MaybeUninit<f32>; SPACE]);
    let mut space = Space([const { MaybeUninit::uninit() }; SPACE]);
    for (p, weights) in all.enumerate() {
        let start = p * panel;
        let width = panel.min(layer.outputs - start);
        let weights = &weights[inputs.start * panel..inputs.end * panel];
        let job = Job {
            inputs: inputs.len(),
            outputs: layer.outputs,
            panel,
            width,
            bias: first.then(|| layer.bias[start..].as_ptr()),
        };
        unsafe {
            let y = y.as_mut_ptr().add(start);
            if rows >= MANY && weights.len() <= SPACE {
                let space = space.0.as_mut_ptr().cast::<f32>();
                unpack_with::<V>(weights, space);
                job.run::<V, f32, R1, R2, R3, R4>(space, x.as_ptr(), y, rows);
            } else {
                job.run::<V, u16, R1, R2, R3, R4>(weights.as_ptr(), x.as_ptr(), y, rows);
            }
        }
    }
}

/// What is the same for all rows of one panel.
struct Job {
    inputs: usize,
    /// Distance between the rows of the output.
    outputs: usize,
    /// Distance between the rows of the weights, and how much of it is in use.
    panel: usize,
    width: usize,
    /// Where the sums start. Otherwise they go on from what the output holds.
    bias: Option<*const f32>,
}

impl Job {
    #[inline(always)]
    unsafe fn run<
        V: Vector,
        W: Weight,
        const R1: usize,
        const R2: usize,
        const R3: usize,
        const R4: usize,
    >(
        &self,
        weights: *const W,
        x: *const f32,
        y: *mut f32,
        rows: usize,
    ) {
        unsafe {
            match self.width.div_ceil(V::LANES) {
                1 => self.rows::<V, W, 1, R1>(weights, x, y, rows),
                2 => self.rows::<V, W, 2, R2>(weights, x, y, rows),
                3 => self.rows::<V, W, 3, R3>(weights, x, y, rows),
                _ => self.rows::<V, W, 4, R4>(weights, x, y, rows),
            }
        }
    }

    #[inline(always)]
    unsafe fn rows<V: Vector, W: Weight, const N: usize, const ROWS: usize>(
        &self,
        weights: *const W,
        x: *const f32,
        y: *mut f32,
        rows: usize,
    ) {
        let mut row = 0;
        while row < rows {
            let left = rows - row;
            unsafe {
                let (x, y) = (x.add(row * self.inputs), y.add(row * self.outputs));
                if left >= ROWS {
                    self.block::<V, W, N, ROWS>(weights, x, y);
                    row += ROWS;
                } else if left >= 2 {
                    self.block::<V, W, N, 2>(weights, x, y);
                    row += 2;
                } else {
                    self.block::<V, W, N, 1>(weights, x, y);
                    row += 1;
                }
            }
        }
    }

    /// `ROWS` rows with `N` vectors each.
    #[inline(always)]
    unsafe fn block<V: Vector, W: Weight, const N: usize, const ROWS: usize>(
        &self,
        weights: *const W,
        x: *const f32,
        y: *mut f32,
    ) {
        unsafe {
            let mut sum: [[V; N]; ROWS] = std::array::from_fn(|r| match self.bias {
                Some(bias) => std::array::from_fn(|v| V::load(bias.add(v * V::LANES))),
                None => load_part(y.add(r * self.outputs), self.width),
            });
            for i in 0..self.inputs {
                let w = weights.add(i * self.panel);
                let w: [V; N] = std::array::from_fn(|v| W::load(w.add(v * V::LANES)));
                for (r, sum) in sum.iter_mut().enumerate() {
                    let x = V::splat(*x.add(r * self.inputs + i));
                    for (sum, w) in sum.iter_mut().zip(w) {
                        *sum = sum.add_product(x, w);
                    }
                }
            }
            for (r, sum) in sum.iter().enumerate() {
                store_part(sum, y.add(r * self.outputs), self.width);
            }
        }
    }
}

/// A single row. `stride` is the distance from one panel of the weights to the next.
/// More panels at once keep the processor busy while it waits for the sums.
#[inline(always)]
unsafe fn row<V: Vector, W: Weight>(
    layer: &Linear,
    weights: &[W],
    stride: usize,
    first: bool,
    x: &[f32],
    y: &mut [f32],
) {
    let panel = 4 * V::LANES;
    let panels = layer.bias.len() / panel;
    let mut p = 0;
    while p < panels {
        let start = p * panel;
        let bias = first.then(|| layer.bias[start..].as_ptr());
        unsafe {
            let weights = weights.as_ptr().add(p * stride);
            let y = y.as_mut_ptr().add(start);
            let width = layer.outputs - start;
            match panels - p {
                1 => panels_of_row::<V, W, 1>(weights, stride, bias, x, y, width),
                // Two and two are better than three and one.
                2 | 4 => panels_of_row::<V, W, 2>(weights, stride, bias, x, y, width),
                _ => panels_of_row::<V, W, 3>(weights, stride, bias, x, y, width),
            }
        }
        p += match panels - p {
            1 => 1,
            2 | 4 => 2,
            _ => 3,
        };
    }
}

/// Rows of weights between the current ones and those to ask for.
const AHEAD: usize = 32;

#[inline(always)]
unsafe fn panels_of_row<V: Vector, W: Weight, const P: usize>(
    weights: *const W,
    stride: usize,
    bias: Option<*const f32>,
    x: &[f32],
    y: *mut f32,
    width: usize,
) {
    let panel = 4 * V::LANES;
    let width = |p: usize| panel.min(width - p * panel);
    unsafe {
        let mut sum: [[V; 4]; P] = std::array::from_fn(|p| match bias {
            Some(bias) => std::array::from_fn(|v| V::load(bias.add(p * panel + v * V::LANES))),
            None => load_part(y.add(p * panel), width(p)),
        });
        for (i, x) in x.iter().enumerate() {
            let x = V::splat(*x);
            for (p, sum) in sum.iter_mut().enumerate() {
                let w = weights.add(p * stride + i * panel);
                if W::FAR {
                    // One for each cache line.
                    let next = w.wrapping_add(AHEAD * panel).cast::<u8>();
                    for at in (0..panel * size_of::<W>()).step_by(64) {
                        V::prefetch(next.wrapping_add(at));
                    }
                }
                for (v, sum) in sum.iter_mut().enumerate() {
                    *sum = sum.add_product(x, W::load(w.add(v * V::LANES)));
                }
            }
        }
        for (p, sum) in sum.iter().enumerate() {
            store_part(sum, y.add(p * panel), width(p));
        }
    }
}

/// Longest panel.
const WIDEST: usize = 64;

#[inline(always)]
unsafe fn load_part<V: Vector, const N: usize>(from: *const f32, width: usize) -> [V; N] {
    unsafe {
        if width == N * V::LANES {
            return std::array::from_fn(|v| V::load(from.add(v * V::LANES)));
        }
        let mut all = [0.0f32; WIDEST];
        all.as_mut_ptr().copy_from_nonoverlapping(from, width);
        std::array::from_fn(|v| V::load(all.as_ptr().add(v * V::LANES)))
    }
}

#[inline(always)]
unsafe fn store_part<V: Vector, const N: usize>(x: &[V; N], to: *mut f32, width: usize) {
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn noise(n: usize, mut seed: u32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
            })
            .collect()
    }

    thread_local! {
        /// Replaces the best instruction set in the current thread.
        pub(super) static FORCED: Cell<Option<Isa>> = const { Cell::new(None) };
    }

    /// Runs a test with every instruction set of this computer.
    fn with_each_isa(test: impl Fn()) {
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

    fn assert_close(x: &[f32], y: &[f32]) {
        assert_eq!(x.len(), y.len());
        for (x, y) in x.iter().zip(y) {
            assert!((x - y).abs() < 1e-4, "{x} instead of {y}");
        }
    }

    #[test]
    fn linear_layers_match_the_definition() {
        with_each_isa(|| {
            for (inputs, outputs, rows) in [
                (3, 1, 1),
                (9, 64, 13),
                (128, 100, 7),
                (64, 192, 2),
                (64, 192, 40),
                (10, 20, 33),
                (12, 40, 17),
                (32, 460, 1),
                (256, 768, 1),
            ] {
                let w: Vec<f32> = noise(inputs * outputs, 1)
                    .iter()
                    .map(|w| half(*w))
                    .collect();
                let b = noise(outputs, 2);
                let x = noise(inputs * rows, 3);
                let mut want = vec![0.0; outputs * rows];
                for (x, want) in x.chunks(inputs).zip(want.chunks_mut(outputs)) {
                    for (o, want) in want.iter_mut().enumerate() {
                        let products = x.iter().zip(&w[o * inputs..]).map(|(x, w)| x * w);
                        *want = products.sum::<f32>() + b[o];
                    }
                }
                let layer = Linear::new(inputs, outputs, &w, &b);
                let mut y = vec![0.0; outputs * rows];
                layer.run(&x, &mut y);
                assert_close(&y, &want);

                // The same in two steps, the second one row by row.
                let split = inputs / 3;
                let take = |part: Range<usize>| -> Vec<f32> {
                    let rows = x.chunks(inputs);
                    rows.flat_map(|x| &x[part.clone()]).copied().collect()
                };
                y.fill(0.0);
                layer.run_part(0..split, &take(0..split), &mut y);
                let mut space = Aligned::default();
                let rest = layer.part(split..inputs, &mut space);
                let x = take(split..inputs);
                for (x, y) in x.chunks(inputs - split).zip(y.chunks_mut(outputs)) {
                    rest.run(x, y);
                }
                assert_close(&y, &want);
            }
        });
    }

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
        let x = noise(35 * 20, 1);
        let mut y = vec![0.0; x.len()];
        transpose(&x, 20, &mut y);
        for (i, y) in y.iter().enumerate() {
            assert_eq!(*y, x[i % 35 * 20 + i / 35]);
        }
    }

    #[test]
    fn convolution_leaves_out_what_is_beyond_the_edge() {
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
    }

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

    #[test]
    fn activations_match_the_standard_library() {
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
    }

    #[test]
    fn normalize_gives_zero_mean_and_unit_variance() {
        let mut x: Vec<f32> = noise(77, 5).iter().map(|x| x * 3.0 + 1.0).collect();
        normalize(&mut x, 77, 0.0);
        let mean = x.iter().sum::<f32>() / 77.0;
        let variance = x.iter().map(|x| x * x).sum::<f32>() / 77.0;
        assert!(mean.abs() < 1e-5 && (variance - 1.0).abs() < 1e-4);
    }
}
