//! Atlas spatial structures, generic over the dimension.

mod boxn;
mod bvh;
pub mod errors;
mod grid;
mod hash;
mod query;
#[cfg(test)]
mod test_real;

pub use boxn::{BoxN, Ray};
pub use bvh::{Bvh, RayHit};
pub use grid::UniformGrid;
pub use hash::SpatialHash;
pub use query::QueryBatch;
