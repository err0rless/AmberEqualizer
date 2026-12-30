//! Matrix products.

use std::{mem::MaybeUninit, ops::Range};

use super::{
    Aligned,
    isa::{Isa, isa},
    vector::{Vector, Weight, load_part, single_to_half, store_part},
};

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
        if rows == 0 {
            return;
        }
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

/// The generic functions for the instruction sets that have to be switched on.
#[cfg(target_arch = "x86_64")]
mod x86 {
    use std::arch::x86_64::*;

    use super::*;

    /// The numbers are how many rows of one to four vectors fit into the registers.
    ///
    /// # Safety
    ///
    /// The CPU has the features. The rest is the contract of the generic function.
    macro_rules! versions {
        ($features:literal, $vector:ty, [$($rows:literal),*], $run:ident, $row:ident, $unpack:ident) => {
            #[target_feature(enable = $features)]
            pub(super) unsafe fn $run(layer: &Linear, inputs: Range<usize>, x: &[f32], y: &mut [f32]) {
                // SAFETY: the caller keeps the contract, the features are on.
                unsafe { run::<$vector, $($rows),*>(layer, inputs, x, y) }
            }
            #[target_feature(enable = $features)]
            pub(super) unsafe fn $row(layer: &Linear, weights: &[f32], first: bool, x: &[f32], y: &mut [f32]) {
                // SAFETY: as above.
                unsafe { row::<$vector, f32>(layer, weights, 4 * <$vector>::LANES * x.len(), first, x, y) }
            }
            #[target_feature(enable = $features)]
            pub(super) unsafe fn $unpack(from: &[u16], to: *mut f32) {
                // SAFETY: as above.
                unsafe { unpack_with::<$vector>(from, to) }
            }
        };
    }
    versions!(
        "avx512f,avx512dq,avx2,fma",
        __m512,
        [12, 12, 8, 6],
        run_avx512,
        row_avx512,
        unpack_avx512
    );
    versions!(
        "avx2,fma,f16c",
        __m256,
        [8, 6, 4, 3],
        run_avx2,
        row_avx2,
        unpack_avx2
    );
}

/// # Safety
///
/// `to` is valid for as many numbers as `from` has. See also [`Vector`].
#[inline(always)]
unsafe fn unpack_with<V: Vector>(from: &[u16], to: *mut f32) {
    for (i, from) in from.chunks_exact(V::LANES).enumerate() {
        // SAFETY: `from` is one whole vector, and there is room for it in `to`.
        unsafe { V::load_half(from.as_ptr()).store(to.add(i * V::LANES)) };
    }
}

/// Matrix product of some inputs with all their weights. `R1` to `R4` are the rows
/// that are computed together if a panel has one to four vectors in use.
///
/// # Safety
///
/// The sizes are those that [`Linear::run_part`] checks, and the layer was made for
/// panels of four of these vectors. See also [`Vector`].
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
        // SAFETY: the contract is the same. From one panel to the next it is as far as in
        // all weights, of which these leave out the first inputs.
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
        // SAFETY: `y` has `rows` rows and the panel starts within the first one. `space`
        // is only used if all weights of the panel fit, and is written before it is read.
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
///
/// # Safety
///
/// For all functions `weights` is valid for `inputs` rows of `panel` numbers, `x` for
/// `inputs` numbers for every row, and `y` for `width` numbers in every row, which are
/// `outputs` apart. `bias` is valid for a panel. `width` is at most `panel`, and that is
/// four vectors. See also [`Vector`].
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
        // SAFETY: the contract is the same, and `width` fits into so many vectors.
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
            // SAFETY: no block has more rows than there are left.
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
        // SAFETY: `N` vectors are at most a panel, so every access stays in the ranges of
        // the contract.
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
///
/// # Safety
///
/// `weights` has a row of a panel for every number in `x`, for each panel of the layer,
/// and these are `stride` apart.
/// `y` has the outputs of the layer, which was made for panels of four of these vectors.
/// See also [`Vector`].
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
        // SAFETY: it computes no more panels than there are left.
        p += unsafe {
            let weights = weights.as_ptr().add(p * stride);
            let y = y.as_mut_ptr().add(start);
            let width = layer.outputs - start;
            match panels - p {
                1 => panels_of_row::<V, W, 1>(weights, stride, bias, x, y, width),
                // Two and two are better than three and one.
                2 | 4 => panels_of_row::<V, W, 2>(weights, stride, bias, x, y, width),
                _ => panels_of_row::<V, W, 3>(weights, stride, bias, x, y, width),
            }
        };
    }
}

/// Rows of weights between the current ones and those to ask for.
const AHEAD: usize = 32;

/// Returns the number of panels.
///
/// # Safety
///
/// As for [`row`], but the pointers start at the first of `P` panels, and `y` is valid
/// for `width` numbers, which reach into the last of them.
#[inline(always)]
unsafe fn panels_of_row<V: Vector, W: Weight, const P: usize>(
    weights: *const W,
    stride: usize,
    bias: Option<*const f32>,
    x: &[f32],
    y: *mut f32,
    width: usize,
) -> usize {
    let panel = 4 * V::LANES;
    let width = |p: usize| panel.min(width - p * panel);
    // SAFETY: all panels are within the contract, and `width` cuts off what the last one
    // has too much. Nothing is read from the addresses to prefetch.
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
    P
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nn::{
        isa::test::{assert_close, noise, with_each_isa},
        vector::half_to_single,
    };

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
                    .map(|w| half_to_single(single_to_half(*w)))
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
}
