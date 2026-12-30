//! A small inference engine with just the layers that the shipped models need.

mod aligned;
pub(crate) mod kernels;
mod layers;
mod weights;

pub(crate) use aligned::Aligned;
pub(crate) use kernels::Linear;
pub(crate) use layers::{BiRnn, Cell, Columns, Grouped, Gru, Lstm, Norm, pad};
pub(crate) use weights::Weights;
