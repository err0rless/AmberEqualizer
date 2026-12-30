use super::{Aligned, Linear, Weights, kernels};

/// Normalisation to zero mean and unit variance with a learned scale and bias
/// per channel. The last dimension holds the channels.
pub(crate) struct Norm {
    scale: Vec<f32>,
    bias: Vec<f32>,
    epsilon: f32,
}

impl Norm {
    pub(crate) fn new(weights: &Weights, name: &str, epsilon: f32) -> Self {
        Self {
            scale: weights.get(&format!("{name}.w")),
            bias: weights.get(&format!("{name}.b")),
            epsilon,
        }
    }

    /// Picks one of several that are stored together.
    pub(crate) fn nth(weights: &Weights, name: &str, n: usize, epsilon: f32) -> Self {
        let mut all = Self::new(weights, name, epsilon);
        let channels = weights.shape(&format!("{name}.w"))[1];
        for x in [&mut all.scale, &mut all.bias] {
            *x = x[n * channels..(n + 1) * channels].to_vec();
        }
        all
    }

    /// Normalises every row on its own.
    pub(crate) fn rows(&self, x: &mut [f32]) {
        kernels::normalize(x, self.scale.len(), self.epsilon);
        kernels::scale_and_shift(x, &self.scale, &self.bias);
    }

    /// Normalises all rows together.
    pub(crate) fn all(&self, x: &mut [f32]) {
        kernels::normalize(x, x.len(), self.epsilon);
        kernels::scale_and_shift(x, &self.scale, &self.bias);
    }
}

/// A linear layer that connects groups of inputs with groups of outputs.
pub(crate) struct Grouped {
    inputs: usize,
    outputs: usize,
    /// `outputs` with a few unused ones, so that they fill whole vectors.
    padded: usize,
    /// groups x inputs x padded outputs
    weights: Aligned<f32>,
    bias: Aligned<f32>,
    sums: Aligned<f32>,
}

impl Grouped {
    pub(crate) fn new(weights: &Weights, name: &str) -> Self {
        let w = format!("{name}.w");
        let [_, inputs, outputs] = *weights.shape(&w) else {
            panic!("{w} is not grouped");
        };
        let bias = pad(&weights.get(&format!("{name}.b")), outputs);
        Self {
            inputs,
            outputs,
            padded: outputs.next_multiple_of(VECTOR),
            weights: pad(&weights.get(&w), outputs),
            sums: Aligned::new(&bias),
            bias,
        }
    }

    pub(crate) fn outputs(&self) -> usize {
        self.sums.len() / self.padded * self.outputs
    }

    pub(crate) fn run(&mut self, x: &[f32], y: &mut [f32]) {
        assert_eq!(x.len(), self.sums.len() / self.padded * self.inputs);
        self.sums.copy_from_slice(&self.bias);
        kernels::add_weighted(&mut self.sums, self.padded, x, &self.weights);
        let sums = self.sums.chunks_exact(self.padded);
        for (y, sums) in y.chunks_exact_mut(self.outputs).zip(sums) {
            y.copy_from_slice(&sums[..self.outputs]);
        }
    }
}

/// Every supported vector has a length that divides this one.
const VECTOR: usize = 16;

/// Fills up rows of `width` with zeros to a multiple of `VECTOR`.
pub(crate) fn pad(x: &[f32], width: usize) -> Aligned<f32> {
    let padded = width.next_multiple_of(VECTOR);
    let mut y = Aligned::zeroed(x.len() / width * padded);
    for (y, x) in y.chunks_exact_mut(padded).zip(x.chunks_exact(width)) {
        y[..width].copy_from_slice(x);
    }
    y
}

/// A linear layer with few outputs that is applied to many positions. The numbers
/// for all positions are side by side: every input and output is a row.
pub(crate) struct Columns {
    /// outputs x inputs
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl Columns {
    pub(crate) fn new(weights: &Weights, name: &str) -> Self {
        let (w, b) = (format!("{name}.w"), format!("{name}.b"));
        let bias = if weights.has(&b) {
            weights.get(&b)
        } else {
            vec![0.0; weights.shape(&w)[0]]
        };
        Self {
            weights: weights.get(&w),
            bias,
        }
    }

    /// Takes the inputs in any number of parts. `positions` is a multiple of 16.
    pub(crate) fn run<'a>(
        &self,
        positions: usize,
        x: impl Iterator<Item = &'a [f32]> + Clone,
        y: &mut [f32],
    ) {
        let outputs = self.bias.len();
        let weights = self.weights.chunks_exact(self.weights.len() / outputs);
        let rows = y.chunks_exact_mut(positions).zip(weights);
        for ((y, mut weights), bias) in rows.zip(&self.bias) {
            y.fill(*bias);
            for x in x.clone() {
                let (now, later) = weights.split_at(x.len() / positions);
                kernels::add_weighted(y, positions, now, x);
                weights = later;
            }
        }
    }
}

/// Recurrent cell that updates the state of any number of rows by one step.
pub(crate) trait Cell {
    fn new(weights: &Weights, name: &str) -> Self;
    fn inputs(&self) -> usize;
    fn hidden(&self) -> usize;
    /// Size of the state for one row. The hidden values of all rows come first.
    fn state(&self) -> usize;
    fn step(&mut self, x: &[f32], state: &mut [f32]);
    /// Updates the state of a single row once for every row of `x`, in the given
    /// order. Hands out the hidden values after each of them.
    fn sequence(
        &mut self,
        x: &[f32],
        order: impl Iterator<Item = usize>,
        state: &mut [f32],
        result: impl FnMut(usize, &[f32]),
    );
    /// The hidden values of all rows.
    fn output<'a>(&self, state: &'a [f32]) -> &'a [f32] {
        &state[..state.len() / self.state() * self.hidden()]
    }
}

pub(crate) struct Gru {
    x: Linear,
    h: Linear,
    /// Reset, update and new gate of the input and of the hidden state.
    gates: [Vec<f32>; 2],
    space: Aligned<f32>,
}

impl Cell for Gru {
    fn new(weights: &Weights, name: &str) -> Self {
        Self {
            x: weights.linear(&format!("{name}.x")),
            h: weights.linear(&format!("{name}.h")),
            gates: Default::default(),
            space: Aligned::default(),
        }
    }

    fn inputs(&self) -> usize {
        self.x.inputs()
    }

    fn hidden(&self) -> usize {
        self.h.inputs()
    }

    fn state(&self) -> usize {
        self.hidden()
    }

    fn step(&mut self, x: &[f32], state: &mut [f32]) {
        let n = self.hidden();
        let [gx, gh] = &mut self.gates;
        gx.resize(state.len() * 3, 0.0);
        gh.resize(state.len() * 3, 0.0);
        self.x.run(x, gx);
        self.h.run(state, gh);
        kernels::gru(n, gx, gh, state);
    }

    fn sequence(
        &mut self,
        x: &[f32],
        order: impl Iterator<Item = usize>,
        state: &mut [f32],
        mut result: impl FnMut(usize, &[f32]),
    ) {
        let n = self.hidden();
        let [gx, gh] = &mut self.gates;
        // Only the part with the state has to go step by step.
        gx.resize(x.len() / self.x.inputs() * 3 * n, 0.0);
        self.x.run(x, gx);
        gh.resize(3 * n, 0.0);
        let h = self.h.part(0..n, &mut self.space);
        for step in order {
            h.run(state, gh);
            kernels::gru(n, &gx[step * 3 * n..][..3 * n], gh, state);
            result(step, state);
        }
    }
}

pub(crate) struct Lstm {
    /// Input and hidden values to all gates.
    layer: Linear,
    hidden: usize,
    joined: Vec<f32>,
    gates: Vec<f32>,
    space: Aligned<f32>,
}

impl Cell for Lstm {
    fn new(weights: &Weights, name: &str) -> Self {
        let layer = weights.linear(name);
        Self {
            hidden: layer.outputs() / 4,
            layer,
            joined: Vec::new(),
            gates: Vec::new(),
            space: Aligned::default(),
        }
    }

    fn inputs(&self) -> usize {
        self.layer.inputs() - self.hidden
    }

    fn hidden(&self) -> usize {
        self.hidden
    }

    fn state(&self) -> usize {
        2 * self.hidden
    }

    fn step(&mut self, x: &[f32], state: &mut [f32]) {
        let n = self.hidden;
        let (hidden, cells) = state.split_at_mut(state.len() / 2);
        self.joined.clear();
        for (x, hidden) in x.chunks_exact(self.inputs()).zip(hidden.chunks_exact(n)) {
            self.joined.extend_from_slice(x);
            self.joined.extend_from_slice(hidden);
        }
        self.gates.resize(hidden.len() * 4, 0.0);
        self.layer.run(&self.joined, &mut self.gates);
        kernels::lstm(n, &self.gates, cells, hidden);
    }

    fn sequence(
        &mut self,
        x: &[f32],
        order: impl Iterator<Item = usize>,
        state: &mut [f32],
        mut result: impl FnMut(usize, &[f32]),
    ) {
        let (n, inputs) = (self.hidden, self.inputs());
        // Only the part with the state has to go step by step.
        self.gates.resize(x.len() / inputs * 4 * n, 0.0);
        self.layer.run_part(0..inputs, x, &mut self.gates);
        let (hidden, cell) = state.split_at_mut(n);
        let h = self.layer.part(inputs..inputs + n, &mut self.space);
        for step in order {
            let gates = &mut self.gates[step * 4 * n..][..4 * n];
            h.run(hidden, gates);
            kernels::lstm(n, gates, cell, hidden);
            result(step, hidden);
        }
    }
}

/// Runs over a whole sequence in both directions.
pub(crate) struct BiRnn<C> {
    cells: [C; 2],
    state: Vec<f32>,
    inputs: usize,
    out: Vec<f32>,
}

impl<C: Cell> BiRnn<C> {
    pub(crate) fn new(weights: &Weights, name: &str) -> Self {
        let cells = ["f", "b"].map(|d| C::new(weights, &format!("{name}.{d}")));
        Self {
            state: vec![0.0; cells[0].state()],
            inputs: cells[0].inputs(),
            cells,
            out: Vec::new(),
        }
    }

    /// Returns rows with the hidden values of the forward and the backward cell.
    pub(crate) fn run(&mut self, x: &[f32]) -> &[f32] {
        let n = self.cells[0].hidden();
        let steps = x.len() / self.inputs;
        self.out.resize(steps * 2 * n, 0.0);
        for (direction, cell) in self.cells.iter_mut().enumerate() {
            self.state.fill(0.0);
            let order = (0..steps).map(|step| match direction {
                0 => step,
                _ => steps - 1 - step,
            });
            cell.sequence(x, order, &mut self.state, |step, hidden| {
                self.out[(2 * step + direction) * n..][..n].copy_from_slice(hidden);
            });
        }
        &self.out
    }
}
