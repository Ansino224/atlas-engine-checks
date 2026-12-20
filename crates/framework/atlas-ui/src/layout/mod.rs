//! Layout (slice UI-R2): the layout input of a node, the engine seam and the pass that keeps the
//! result columns of a [`crate::UiTree`] up to date.
//!
//! - [`types`]: lengths, edges, rectangles and the measure hook.
//! - [`style`]: [`LayoutStyle`], the CSS-defined subset (stack, grid, absolute) in logical terms.
//! - [`engine`]: the [`LayoutEngine`] trait; [`TaffyLayout`] is the implementation.
//! - [`columns`]: the surface (size, scale, direction) and the per-node columns.
//! - [`pass`]: [`crate::UiTree::layout_pass`] and the accessors.
//!
//! Coordinates are logical pixels, `f32`, border-box. The pass hands the engine only the nodes
//! with the `LAYOUT` bit (the engine's cache does the rest), reads results back along the paths
//! that changed, mirrors them on a right-to-left surface and snaps them to the physical pixel
//! grid of the surface scale. Anchors and the safe area of the surface are here; scroll, lists, splits and docking are in `containers`.

pub mod anchor;
pub mod columns;
pub mod engine;
pub mod pass;
pub mod style;
pub mod taffy_engine;
pub mod types;

pub use anchor::{Anchor, SafeArea};
pub use columns::{Direction, LayoutSurface};
pub use engine::{LayoutEngine, MeasureFn, NodeSpec};
pub use pass::{LayoutInputError, LayoutStats};
pub use style::{
    Align, Axis, Container, Grid, Justify, LayoutStyle, Place, Position, Stack, Track,
};
pub use taffy_engine::TaffyLayout;
pub use types::{
    Avail, Constraint, Edges, Len, Measure, MeasureCall, NoMeasure, PhysRect, Rect, Size,
};

#[cfg(test)]
mod anchor_tests;
#[cfg(test)]
mod dirty_tests;
#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod golden_tests;
#[cfg(test)]
mod partial_tests;
#[cfg(test)]
pub(crate) mod test_support;
