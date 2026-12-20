//! The seam between the tree and a layout engine (design section 7). The engine is told what a
//! node is (style, children, whether it is shown) and is asked for the layout of a root; it
//! keeps its own cache. Nodes are named by the slot index of the tree, so an engine needs no
//! handle type of ours. Today the engine is `TaffyLayout`; an own engine is a later swap.

use std::fmt;

use atlas_core::Result;

use crate::layout::style::LayoutStyle;
use crate::layout::types::{Avail, Constraint, Rect, Size};

/// What the engine needs to know about one node.
#[derive(Clone, Copy, Debug)]
pub struct NodeSpec<'a> {
    /// The style, with spacing tokens still unresolved.
    pub style: &'a LayoutStyle,
    /// Steps the density shifts spacing tokens by.
    pub shift: i8,
    /// The children in display order (slot indices).
    pub children: &'a [u32],
    /// A hidden node takes no room and neither do its children.
    pub hidden: bool,
}

/// Answers a measured leaf: the node's slot and the constraint.
pub type MeasureFn<'a> = dyn FnMut(u32, &Constraint) -> Size + 'a;

/// A layout engine over slots. Results are logical pixels, unrounded, relative to the parent.
pub trait LayoutEngine: fmt::Debug {
    /// Sets or replaces the style and the children of a node, creating it when new. A node
    /// named as a child before its own `set_node` exists with a default style until then. Giving a
    /// measured node again as it was says that its content may measure another size now.
    ///
    /// # Errors
    /// The engine refused the style.
    fn set_node(&mut self, slot: u32, spec: &NodeSpec<'_>) -> Result<()>;

    /// Forgets a node (a slot that was removed). Unknown slots are ignored.
    fn remove_node(&mut self, slot: u32);

    /// Forgets every node.
    fn clear(&mut self);

    /// Lays out the tree under `root` in the room offered. Only what changed since the last
    /// call is recomputed; returns whether anything was.
    ///
    /// # Errors
    /// The engine failed.
    fn compute(
        &mut self,
        root: u32,
        available: [Avail; 2],
        measure: &mut MeasureFn<'_>,
    ) -> Result<bool>;

    /// The rectangle of a node relative to its parent, `None` for an unknown slot.
    fn layout(&self, slot: u32) -> Option<Rect>;
}
