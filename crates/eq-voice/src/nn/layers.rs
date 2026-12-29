use super::{Linear, Weights, kernels};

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
        for x in x.chunks_exact_mut(self.scale.len()) {
            kernels::normalize(x, self.epsilon);
            kernels::scale_and_shift(x, &self.scale, &self.bias);
        }
    }

    /// Normalises all rows together.
    pub(crate) fn all(&self, x: &mut [f32]) {
        kernels::normalize(x, self.epsilon);
        for x in x.chunks_exact_mut(self.scale.len()) {
            kernels::scale_and_shift(x, &self.scale, &self.bias);
        }
    }
}

/// A linear layer that connects groups of inputs with groups of outputs.
pub(crate) struct Grouped {
    groups: usize,
    inputs: usize,
    outputs: usize,
    /// groups x inputs x outputs
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl Grouped {
    pub(crate) fn new(weights: &Weights, name: &str) -> Self {
        let w = format!("{name}.w");
        let [groups, inputs, outputs] = *weights.shape(&w) else {
            panic!("{w} is not grouped");
        };
        Self {
            groups,
            inputs,
            outputs,
            weights: weights.get(&w),
            bias: weights.get(&format!("{name}.b")),
        }
    }

    pub(crate) fn outputs(&self) -> usize {
        self.groups * self.outputs
    }

    pub(crate) fn run(&self, x: &[f32], y: &mut [f32]) {
        assert_eq!(x.len(), self.groups * self.inputs);
        y.copy_from_slice(&self.bias);
        let weights = self.weights.chunks_exact(self.outputs);
        for (i, (x, w)) in x.iter().zip(weights).enumerate() {
            let start = i / self.inputs * self.outputs;
            kernels::axpy(&mut y[start..start + self.outputs], *x, w);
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
}

impl Cell for Gru {
    fn new(weights: &Weights, name: &str) -> Self {
        Self {
            x: weights.linear(&format!("{name}.x")),
            h: weights.linear(&format!("{name}.h")),
            gates: Default::default(),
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
        let gates = gx.chunks_exact(3 * n).zip(gh.chunks_exact(3 * n));
        for (state, (gx, gh)) in state.chunks_exact_mut(n).zip(gates) {
            kernels::gru(gx, gh, state);
        }
    }
}

pub(crate) struct Lstm {
    /// Input and hidden values to all gates.
    layer: Linear,
    hidden: usize,
    joined: Vec<f32>,
    gates: Vec<f32>,
}

impl Cell for Lstm {
    fn new(weights: &Weights, name: &str) -> Self {
        let layer = weights.linear(name);
        Self {
            hidden: layer.outputs() / 4,
            layer,
            joined: Vec::new(),
            gates: Vec::new(),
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
        let rows = hidden.chunks_exact_mut(n).zip(cells.chunks_exact_mut(n));
        for ((hidden, cell), gates) in rows.zip(self.gates.chunks_exact(4 * n)) {
            kernels::lstm(gates, cell, hidden);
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
            for step in 0..steps {
                let at = if direction == 0 {
                    step
                } else {
                    steps - 1 - step
                };
                cell.step(&x[at * self.inputs..][..self.inputs], &mut self.state);
                self.out[(2 * at + direction) * n..][..n].copy_from_slice(&self.state[..n]);
            }
        }
        &self.out
    }
}
