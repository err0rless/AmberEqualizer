//! Vector code. Every kernel is written once and compiled for AVX-512, for AVX2
//! and for any x86-64 or other CPU; the best version is chosen at run time.

use std::sync::OnceLock;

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
    /// Adds up rows of 32 numbers, each with its weight.
    fn weighted_sum(y: &mut [f32], weights: &[f32], rows: &[f32]) {
        const WIDTH: usize = 32;
        let mut sum = [0.0; WIDTH];
        for (w, row) in weights.iter().zip(rows.chunks_exact(WIDTH)) {
            for (s, x) in sum.iter_mut().zip(row) {
                *s = fma!(*w, *x, *s);
            }
        }
        y.copy_from_slice(&sum);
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
    /// Sum of all products.
    fn dot(out: &mut f32, x: &[f32], y: &[f32]) {
        const LANES: usize = 16;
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

kernel! {
    /// x = x * scale + bias
    fn scale_and_shift(x: &mut [f32], scale: &[f32], bias: &[f32]) {
        for ((x, s), b) in x.iter_mut().zip(scale).zip(bias) {
            *x = fma!(*x, *s, *b);
        }
    }
}

kernel! {
    /// Sums three rows, each weighted per channel: a depthwise convolution at one
    /// position. Rows beyond the edge are empty.
    fn depthwise(y: &mut [f32], rows: [&[f32]; 3], weights: &[f32]) {
        let n = y.len();
        y.fill(0.0);
        for (x, w) in rows.into_iter().zip(weights.chunks_exact(n)) {
            for ((y, x), w) in y.iter_mut().zip(x).zip(w) {
                *y = fma!(*x, *w, *y);
            }
        }
    }
}

kernel! {
    /// Normalises to zero mean and unit variance.
    fn normalize(x: &mut [f32], epsilon: f32) {
        const LANES: usize = 16;
        let n = x.len() as f32;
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

kernel! {
    /// Finishes an LSTM step. `gates` holds input, output, forget and cell gate.
    fn lstm(gates: &[f32], cell: &mut [f32], hidden: &mut [f32]) {
        let n = cell.len();
        let (i, rest) = gates.split_at(n);
        let (o, rest) = rest.split_at(n);
        let (f, g) = rest.split_at(n);
        let g = &g[..n];
        let hidden = &mut hidden[..n];
        for k in 0..n {
            let c = fma!(sigmoid!(f[k]), cell[k], sigmoid!(i[k]) * tanh!(g[k]));
            cell[k] = c;
            hidden[k] = sigmoid!(o[k]) * tanh!(c);
        }
    }
}

kernel! {
    /// Finishes a GRU step. `x` and `h` hold the reset, update and new gate as
    /// computed from the input and from the old hidden state.
    fn gru(x: &[f32], h: &[f32], hidden: &mut [f32]) {
        let n = hidden.len();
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

kernel! {
    /// Turns scores into weights that sum to one.
    fn softmax(x: &mut [f32]) {
        let mut top = f32::MIN;
        for &x in x.iter() {
            top = top.max(x);
        }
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
        const LANES: usize = 16;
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

/// A fully connected layer: y = x * weights + bias.
pub(crate) struct Linear {
    inputs: usize,
    outputs: usize,
    /// Panels of `isa().panel()` outputs with one row per input, in half
    /// precision: reading the weights takes longer than calculating with them.
    weights: Vec<u16>,
    /// Padded to whole panels.
    bias: Vec<f32>,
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
            weights: packed,
            bias,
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
        let rows = x.len() / self.inputs;
        assert_eq!(x.len(), rows * self.inputs);
        assert_eq!(y.len(), rows * self.outputs);
        // SAFETY: the sizes are checked above, `isa` has checked the features.
        unsafe {
            match isa() {
                #[cfg(target_arch = "x86_64")]
                Isa::Avx512 => x86::run_avx512(self, x, y),
                #[cfg(target_arch = "x86_64")]
                Isa::Avx2 => x86::run_avx2(self, x, y),
                Isa::Base => run::<[f32; 4], 2>(self, x, y),
            }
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

    use super::{Linear, Vector, run};

    impl Vector for __m512 {
        const LANES: usize = 16;
        #[inline(always)]
        unsafe fn splat(x: f32) -> Self {
            unsafe { _mm512_set1_ps(x) }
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

    #[target_feature(enable = "avx512f,avx512dq,avx2,fma")]
    pub(super) unsafe fn run_avx512(layer: &Linear, x: &[f32], y: &mut [f32]) {
        unsafe { run::<__m512, 6>(layer, x, y) }
    }

    #[target_feature(enable = "avx2,fma,f16c")]
    pub(super) unsafe fn run_avx2(layer: &Linear, x: &[f32], y: &mut [f32]) {
        unsafe { run::<__m256, 3>(layer, x, y) }
    }
}

/// Matrix product with `ROWS` rows at a time, which is what fits into the
/// registers.
#[inline(always)]
unsafe fn run<V: Vector, const ROWS: usize>(layer: &Linear, x: &[f32], y: &mut [f32]) {
    let panel = 4 * V::LANES;
    let stride = panel * layer.inputs;
    let rows = x.len() / layer.inputs;
    // Few rows profit from reading each panel only once, many rows as well: the
    // weights are larger than the caches while a block of rows is not.
    for (p, weights) in layer.weights.chunks_exact(stride).enumerate() {
        let start = p * panel;
        let bias = layer.bias[start..].as_ptr();
        let width = panel.min(layer.outputs - start);
        let mut row = 0;
        while row < rows {
            let (x, y) = unsafe {
                (
                    x.as_ptr().add(row * layer.inputs),
                    y.as_mut_ptr().add(row * layer.outputs + start),
                )
            };
            let left = rows - row;
            unsafe {
                if left >= ROWS {
                    block::<V, ROWS>(layer, weights.as_ptr(), bias, x, y, width);
                    row += ROWS;
                } else if left >= 2 {
                    block::<V, 2>(layer, weights.as_ptr(), bias, x, y, width);
                    row += 2;
                } else {
                    block::<V, 1>(layer, weights.as_ptr(), bias, x, y, width);
                    row += 1;
                }
            }
        }
    }
}

#[inline(always)]
unsafe fn block<V: Vector, const ROWS: usize>(
    layer: &Linear,
    weights: *const u16,
    bias: *const f32,
    x: *const f32,
    y: *mut f32,
    width: usize,
) {
    let panel = 4 * V::LANES;
    unsafe {
        let bias: [V; 4] = std::array::from_fn(|v| V::load(bias.add(v * V::LANES)));
        let mut sum = [bias; ROWS];
        for i in 0..layer.inputs {
            let w = weights.add(i * panel);
            let w: [V; 4] = std::array::from_fn(|v| V::load_half(w.add(v * V::LANES)));
            for (r, sum) in sum.iter_mut().enumerate() {
                let x = V::splat(*x.add(r * layer.inputs + i));
                for (sum, w) in sum.iter_mut().zip(w) {
                    *sum = sum.add_product(x, w);
                }
            }
        }
        for (r, sum) in sum.iter().enumerate() {
            let y = y.add(r * layer.outputs);
            if width == panel {
                for (v, sum) in sum.iter().enumerate() {
                    sum.store(y.add(v * V::LANES));
                }
            } else {
                let mut all = [0.0f32; 64];
                for (v, sum) in sum.iter().enumerate() {
                    sum.store(all.as_mut_ptr().add(v * V::LANES));
                }
                y.copy_from_nonoverlapping(all.as_ptr(), width);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, mut seed: u32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1 << 23) as f32 - 1.0
            })
            .collect()
    }

    #[test]
    fn linear_layers_match_the_definition() {
        for (inputs, outputs, rows) in [(3, 1, 1), (9, 64, 13), (128, 100, 7), (64, 192, 2)] {
            let w: Vec<f32> = noise(inputs * outputs, 1)
                .iter()
                .map(|w| half(*w))
                .collect();
            let b = noise(outputs, 2);
            let x = noise(inputs * rows, 3);
            let mut y = vec![0.0; outputs * rows];
            Linear::new(inputs, outputs, &w, &b).run(&x, &mut y);
            for r in 0..rows {
                for o in 0..outputs {
                    let want: f32 = (0..inputs)
                        .map(|i| x[r * inputs + i] * w[o * inputs + i])
                        .sum::<f32>()
                        + b[o];
                    assert!((y[r * outputs + o] - want).abs() < 1e-4);
                }
            }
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
        normalize(&mut x, 0.0);
        let mean = x.iter().sum::<f32>() / 77.0;
        let variance = x.iter().map(|x| x * x).sum::<f32>() / 77.0;
        assert!(mean.abs() < 1e-5 && (variance - 1.0).abs() < 1e-4);
    }
}
