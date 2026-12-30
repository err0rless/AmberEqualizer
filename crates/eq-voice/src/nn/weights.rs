//! Reads the files with the trained models.

use std::collections::HashMap;

use super::{Linear, vector::half_to_single};

/// Named tensors of a model file, see `models/convert.py`.
///
/// The files are part of the program, so a damaged one is a bug and not an error
/// that anybody could handle: everything here panics.
pub(crate) struct Weights {
    tensors: HashMap<&'static str, Tensor>,
}

struct Tensor {
    shape: Vec<usize>,
    data: Data,
}

enum Data {
    /// Numbers with half precision.
    Half(&'static [u8]),
    /// Bytes, and a factor for every row of them.
    Scaled(&'static [u8], &'static [u8]),
}

impl Weights {
    pub(crate) fn new(mut file: &'static [u8]) -> Self {
        let mut take = |n: usize| {
            let (head, tail) = file.split_at(n);
            file = tail;
            head
        };
        let u32_le = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()) as usize;
        let count = u32_le(take(4));
        let mut tensors = HashMap::with_capacity(count);
        for _ in 0..count {
            let length = take(1)[0] as usize;
            let name = std::str::from_utf8(take(length)).unwrap();
            let dimensions = take(1)[0] as usize;
            let shape: Vec<usize> = (0..dimensions).map(|_| u32_le(take(4))).collect();
            let size = shape.iter().product::<usize>();
            let data = match take(1)[0] {
                0 => Data::Half(take(2 * size)),
                _ => {
                    let rows = size / shape[shape.len() - 1];
                    let factors = take(4 * rows);
                    Data::Scaled(take(size), factors)
                }
            };
            tensors.insert(name, Tensor { shape, data });
        }
        Self { tensors }
    }

    pub(crate) fn shape(&self, name: &str) -> &[usize] {
        &self.find(name).shape
    }

    pub(crate) fn has(&self, name: &str) -> bool {
        self.tensors.contains_key(name)
    }

    pub(crate) fn get(&self, name: &str) -> Vec<f32> {
        match self.find(name).data {
            Data::Half(bytes) => {
                let half = |b: &[u8]| half_to_single(u16::from_le_bytes([b[0], b[1]]));
                bytes.chunks_exact(2).map(half).collect()
            }
            Data::Scaled(bytes, factors) => {
                let rows = bytes.chunks_exact(bytes.len() / (factors.len() / 4));
                rows.zip(factors.chunks_exact(4))
                    .flat_map(|(row, factor)| {
                        let factor = f32::from_le_bytes(factor.try_into().unwrap());
                        row.iter().map(move |x| *x as i8 as f32 * factor)
                    })
                    .collect()
            }
        }
    }

    /// A layer stored as `name.w` (outputs x inputs) and `name.b`.
    pub(crate) fn linear(&self, name: &str) -> Linear {
        self.linears(name).pop().unwrap()
    }

    /// Like `linear`, but with any number of layers in front dimensions.
    pub(crate) fn linears(&self, name: &str) -> Vec<Linear> {
        let w = format!("{name}.w");
        let shape = self.shape(&w);
        let [outputs, inputs] = shape[shape.len() - 2..] else {
            panic!("{w} is no matrix");
        };
        let w = self.get(&w);
        let b = self.bias(name, w.len() / inputs);
        w.chunks_exact(inputs * outputs)
            .zip(b.chunks_exact(outputs))
            .map(|(w, b)| Linear::new(inputs, outputs, w, b))
            .collect()
    }

    /// The tensor `name.b`, or zeros if there is none.
    pub(crate) fn bias(&self, name: &str, len: usize) -> Vec<f32> {
        let name = format!("{name}.b");
        if self.has(&name) {
            self.get(&name)
        } else {
            vec![0.0; len]
        }
    }

    fn find(&self, name: &str) -> &Tensor {
        let tensor = self.tensors.get(name);
        tensor.unwrap_or_else(|| panic!("the model has no {name}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_precision_is_decoded() {
        for (bits, value) in [
            (0x3c00, 1.0),
            (0xc000, -2.0),
            (0x3555, 0.333_251_95),
            (0x0001, 5.960_464_5e-8),
            (0x0400, 6.103_515_6e-5),
            (0x8000, -0.0),
        ] {
            assert_eq!(half_to_single(bits), value);
        }
    }

    #[test]
    fn both_kinds_of_tensors_are_read() {
        let mut file = 2u32.to_le_bytes().to_vec();
        file.extend(b"\x01a\x01\x02\0\0\0\0\x00\x3c\x00\xc0");
        file.extend(b"\x03b.w\x02\x02\0\0\0\x03\0\0\0\x01");
        file.extend([0.5f32, 0.01].iter().flat_map(|x| x.to_le_bytes()));
        file.extend([1i8, -2, 127, 0, 100, -127].map(|x| x as u8));
        let weights = Weights::new(file.leak());
        assert_eq!(weights.get("a"), [1.0, -2.0]);
        assert_eq!(weights.shape("b.w"), [2, 3]);
        assert_eq!(weights.get("b.w"), [0.5, -1.0, 63.5, 0.0, 1.0, -1.27]);
        assert!(weights.has("a") && !weights.has("b"));
    }
}
