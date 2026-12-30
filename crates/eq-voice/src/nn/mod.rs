//! A small inference engine with just the layers that the shipped models need.

mod aligned;
pub(crate) mod isa;
pub(crate) mod kernels;
mod layers;
mod linear;
mod vector;
mod weights;

pub(crate) use aligned::Aligned;
pub(crate) use layers::{BiRnn, Cell, Columns, Grouped, Gru, Lstm, Norm, pad};
pub(crate) use linear::Linear;
pub(crate) use weights::Weights;
