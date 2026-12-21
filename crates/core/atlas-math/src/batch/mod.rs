// fixed-constants: kernel width; part of the bit-exact reduction order
//! Batch kernels: structure-of-arrays containers and the hot loops that run on them
//! ([math performance design](../../../../docs/design/foundations/math-performance.md)).
//!
//! The scalar types (`glam`, array of structures) stay the tool for gameplay code and one-off
//! math. These kernels are for loops over thousands of items, where layout decides the speed.
//!
//! # Rules every kernel follows
//! - **Blocks of eight lanes on every CPU**, so the shape of a reduction does not depend on the
//!   hardware; the compiler maps a block to 2, 4 or 8 hardware lanes.
//! - **The order of operations is part of the definition**: no fused multiply-add, no
//!   reordering. Results are bit-identical on every CPU tier (checked by `tests/batch_tier.rs`).
//! - **Every kernel has a scalar reference** in [`reference`], and a test that the two agree bit
//!   for bit on random data of every length (partial blocks included).
//! - **No allocation in steady state**: outputs are caller-owned buffers that are reused.
//! - Values must be finite: results with `NaN` inputs are unspecified (but never a panic).

mod kernels;
pub mod reference;
#[cfg(test)]
mod tests;

use std::ops::{Add, Mul, Sub};

pub use kernels::{
    aabb_overlap, bounds, dist2_filter, dot_sum, points_in_aabb, transform_points, Affine,
};

/// Number of lanes in a block. Fixed for every CPU: it defines the shape of reductions.
pub const LANES: usize = 8;

mod sealed {
    pub trait Sealed {}
    impl Sealed for f32 {}
    impl Sealed for f64 {}
}

/// A scalar the kernels run on: `f32` or `f64`.
pub trait Lane:
    Copy
    + PartialOrd
    + std::fmt::Debug
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + sealed::Sealed
{
    /// Zero.
    const ZERO: Self;
}

impl Lane for f32 {
    const ZERO: Self = 0.0;
}

impl Lane for f64 {
    const ZERO: Self = 0.0;
}

/// Eight values aligned to 32 bytes (one AVX register of `f32`, half of one of `f64`), so a
/// `Vec<Block<T>>` is aligned for vector loads without `unsafe` and an `f32` block has no
/// padding. (A 64-byte alignment was tried: it doubled the memory of `f32` blocks.)
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(align(32))]
pub struct Block<T>(pub [T; LANES]);

impl<T: Lane> Block<T> {
    /// A block of zeros.
    pub const ZERO: Self = Self([T::ZERO; LANES]);
}

/// Points stored as three columns of blocks (structure of arrays).
///
/// The lanes after the last point of the last block are padding: their value is unspecified and
/// every kernel ignores them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoaVec3<T: Lane> {
    x: Vec<Block<T>>,
    y: Vec<Block<T>>,
    z: Vec<Block<T>>,
    len: usize,
}

impl<T: Lane> SoaVec3<T> {
    /// An empty container.
    #[must_use]
    pub fn new() -> Self {
        Self {
            x: Vec::new(),
            y: Vec::new(),
            z: Vec::new(),
            len: 0,
        }
    }

    /// An empty container with room for `points` points.
    #[must_use]
    pub fn with_capacity(points: usize) -> Self {
        let blocks = points.div_ceil(LANES);
        Self {
            x: Vec::with_capacity(blocks),
            y: Vec::with_capacity(blocks),
            z: Vec::with_capacity(blocks),
            len: 0,
        }
    }

    /// Builds a container from points.
    #[must_use]
    pub fn from_points(points: &[[T; 3]]) -> Self {
        let mut soa = Self::with_capacity(points.len());
        for point in points {
            soa.push(*point);
        }
        soa
    }

    /// Number of points.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether there are no points.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Number of points that fit without allocating.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.x
            .capacity()
            .min(self.y.capacity())
            .min(self.z.capacity())
            * LANES
    }

    /// Removes every point, keeping the memory.
    pub fn clear(&mut self) {
        self.x.clear();
        self.y.clear();
        self.z.clear();
        self.len = 0;
    }

    /// Appends a point.
    pub fn push(&mut self, point: [T; 3]) {
        let lane = self.len % LANES;
        if lane == 0 {
            self.x.push(Block::ZERO);
            self.y.push(Block::ZERO);
            self.z.push(Block::ZERO);
        }
        if let (Some(x), Some(y), Some(z)) =
            (self.x.last_mut(), self.y.last_mut(), self.z.last_mut())
        {
            x.0[lane] = point[0];
            y.0[lane] = point[1];
            z.0[lane] = point[2];
        }
        self.len += 1;
    }

    /// The point at `index`.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<[T; 3]> {
        if index >= self.len {
            return None;
        }
        let (block, lane) = (index / LANES, index % LANES);
        Some([
            self.x.get(block)?.0[lane],
            self.y.get(block)?.0[lane],
            self.z.get(block)?.0[lane],
        ])
    }

    /// Every point, in order.
    pub fn iter(&self) -> impl Iterator<Item = [T; 3]> + '_ {
        (0..self.len).filter_map(|i| self.get(i))
    }

    /// Resizes to `points` points (new lanes are zero), keeping the memory when it is enough.
    pub(crate) fn resize_zeroed(&mut self, points: usize) {
        let blocks = points.div_ceil(LANES);
        self.x.resize(blocks, Block::ZERO);
        self.y.resize(blocks, Block::ZERO);
        self.z.resize(blocks, Block::ZERO);
        self.len = points;
    }

    /// Number of complete blocks.
    pub(crate) fn full_blocks(&self) -> usize {
        self.len / LANES
    }

    /// Number of valid lanes in the partial block at the end (0 when there is none).
    pub(crate) fn tail(&self) -> usize {
        self.len % LANES
    }
}
