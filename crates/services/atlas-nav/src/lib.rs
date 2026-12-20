//! Atlas navigation (NAV-1 and NAV-2 of the navigation design, ADR 0046 decision 1: own grid
//! paths): a grid of cells with integer costs, A* with deterministic ties, reachability regions
//! that answer "unreachable" without a search, a node budget whose partial result resumes on the
//! next call, batches of queries on the job system, and the bake of a grid from colliders
//! ([`bake()`]) for an agent of a given size through the [`NavSource`] trait.
//!
//! **Determinism by construction.** Cell costs are integers (`u8`, 0 is blocked); a straight step
//! costs 10 and a diagonal 14, times the cost of the cell entered; the heuristic is the integer
//! octile distance; the open list orders by `(f, h, cell index)`, so a tie never depends on
//! insertion order, a hash map or the thread count. A diagonal step never cuts a blocked corner.

pub mod errors;

mod astar;
mod bake;
mod grid;
mod regions;
mod smooth;
mod source;

pub use astar::{
    find_path, find_paths_batch, resume_path, PathResult, Query, QueryLimits, Resume, Scratch,
};
pub use bake::{bake, rebake, rebake_reach, BakeSettings};
pub use grid::{Cell, NavGrid, BLOCKED};
pub use regions::Regions;
pub use smooth::smooth_path;
pub use source::{NavCapsule, NavHit, NavSource};
