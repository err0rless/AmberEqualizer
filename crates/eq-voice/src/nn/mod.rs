//! A small inference engine with just the layers that the shipped models need.

pub(crate) mod kernels;
mod layers;
mod weights;

pub(crate) use kernels::Linear;
pub(crate) use layers::{BiRnn, Cell, Grouped, Gru, Lstm, Norm};
pub(crate) use weights::Weights;
