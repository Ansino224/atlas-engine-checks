//! The user interface tree of Atlas Studio and of in-game interfaces: a generational arena owned
//! by one surface, stable widget keys, the declare-and-reconcile step, view state kept by key,
//! dirty bits, the style pass over `atlas-ui-style` and the layout pass.
//!
//! - [`key`]: [`WidgetKey`], the deterministic 64-bit identity of a node.
//! - [`kind`]: [`NodeKind`], the closed set of node kinds and their default style component.
//! - [`decl`]: [`Decl`], the plain data a frame declares.
//! - [`tree`]: [`UiTree`] and [`UiNode`], the arena, its columns and the reconcile step.
//! - [`dirty`]: [`Dirty`], the invalidation bits and their propagation rules.
//! - [`state`]: [`ViewState`], kept by key for a grace period after a node disappears.
//! - [`style`]: the style context (theme, density, variants) and the style pass.
//! - [`layout`]: the layout input, the engine seam (Taffy behind [`layout::LayoutEngine`]) and the layout pass.
//! - [`containers`]: scroll viewports, virtualised lists, splits and the docking model.
//! - [`errors`]: the `UI` error registry.
//!
//! The crate has no window, no GPU, no ECS `World`, no text and no global state: everything
//! belongs to the [`UiTree`] value of one surface. Drawing and input are later slices.
//! Design: `docs/design/studio/ui-runtime.md`.

pub mod commands;
pub mod containers;
pub mod decl;
pub mod dirty;
pub mod errors;
pub mod input;
pub mod key;
pub mod kind;
pub mod layout;
pub mod paint;
mod reconcile;
pub mod state;
pub mod style;
pub mod tree;
pub mod widgets;

pub use decl::Decl;
pub use dirty::Dirty;
pub use input::{Action, InputEvent, InputRouter, NodeProps};
pub use key::{LocalKey, WidgetKey};
pub use kind::NodeKind;
pub use layout::{LayoutStyle, LayoutSurface};
pub use reconcile::ReconcileStats;
pub use state::ViewState;
pub use style::{StyleContext, StyleOverrides, StylePassStats, Variant};
pub use tree::{StaleNode, UiNode, UiTree};

#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod key_tests;
#[cfg(test)]
mod property_tests;
#[cfg(test)]
mod reconcile_tests;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod style_tests;
#[cfg(test)]
mod test_support;
