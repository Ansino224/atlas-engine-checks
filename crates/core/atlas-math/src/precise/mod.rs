//! Precise arithmetic: error-free transformations, compensated sums and dot products, and
//! double-double numbers ([math performance design](../../../../../docs/design/foundations/math-performance.md) 4.7).
//!
//! Everything here is `f64` regardless of the `precision-f32` feature (the feature changes the
//! engine scalar [`Real`](crate::Real), not these helpers: accumulators and predicates exist to
//! get more out of doubles, and an `f32` build still needs them for its `f64` bookkeeping).
//! Every function is a fixed sequence of IEEE additions, subtractions and multiplications with
//! no fused multiply-add, so the bits are identical on every machine and CPU tier.

mod dd;
mod eft;
mod sum;
#[cfg(test)]
mod tests;

pub use dd::DoubleDouble;
pub use eft::{fast_two_sum, split, two_diff, two_product, two_square, two_sum};
pub use sum::{
    dot2, kahan_sum, naive_dot, naive_sum, neumaier_sum, pairwise_sum, sum2, Accumulator,
};
