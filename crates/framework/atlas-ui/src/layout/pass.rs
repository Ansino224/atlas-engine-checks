//! The layout pass and the layout accessors of the tree.

use std::fmt;

use atlas_core::{err, AtlasError, Result};

use crate::dirty::Dirty;
use crate::errors::INVALID_CONSTRAINT;
use crate::layout::columns::{Direction, LayoutSurface};
use crate::layout::engine::NodeSpec;
use crate::layout::style::{LayoutStyle, Position};
use crate::layout::types::{Avail, Len, Measure, MeasureCall, PhysRect, Rect};
use crate::tree::{StaleNode, UiNode, UiTree, NONE};

/// Why a layout input was refused.
#[derive(Debug)]
pub enum LayoutInputError {
    /// The handle names a node that was removed.
    Stale(StaleNode),
    /// The value is not a valid style (`ATL-UI-0004`).
    Invalid(AtlasError),
}

impl fmt::Display for LayoutInputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stale(e) => e.fmt(f),
            Self::Invalid(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for LayoutInputError {}

/// What one layout pass did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutStats {
    /// Nodes whose style and children were given to the engine.
    pub synced: u32,
    /// Nodes whose result was read back.
    pub read: u32,
    /// Whether the engine computed.
    pub computed: bool,
}

impl UiTree {
    /// The layout style of a node.
    #[must_use]
    pub fn layout_style(&self, node: UiNode) -> Option<&LayoutStyle> {
        self.slot(node).ok().map(|i| &self.lay.style[i])
    }

    /// Sets the layout style of a node. The same style again marks nothing.
    ///
    /// # Errors
    /// The handle is stale, or the style is invalid (`ATL-UI-0004`); the node is unchanged.
    pub fn set_layout_style(
        &mut self,
        node: UiNode,
        style: LayoutStyle,
    ) -> std::result::Result<(), LayoutInputError> {
        let i = self.slot(node).map_err(LayoutInputError::Stale)?;
        style.validate().map_err(LayoutInputError::Invalid)?;
        if self.lay.style[i] != style {
            self.lay.style[i] = style;
            self.mark(i, Dirty::LAYOUT.with(Dirty::PAINT));
            self.touch(i);
        }
        Ok(())
    }

    /// The size, scale and direction of the surface.
    #[must_use]
    pub fn layout_surface(&self) -> LayoutSurface {
        self.lay.surface
    }

    /// Sets the surface. A new size marks the root; a new scale or direction only changes how
    /// the results are read back.
    ///
    /// # Errors
    /// `ATL-UI-0004` when a size is negative or not a number or the scale is not positive.
    pub fn set_layout_surface(&mut self, surface: LayoutSurface) -> Result<()> {
        let sizes_ok = [surface.width, surface.height]
            .iter()
            .all(|v| v.is_finite() && *v >= 0.0);
        if !sizes_ok
            || !surface.safe_area.is_valid()
            || !surface.scale.is_finite()
            || surface.scale <= 0.0
        {
            return Err(err!(
                INVALID_CONSTRAINT,
                reason = "the surface size or safe area is negative or the scale is not positive"
            ));
        }
        let old = self.lay.surface;
        if old == surface {
            return Ok(());
        }
        self.lay.surface = surface;
        self.lay.full_read = true;
        let room = |s: LayoutSurface| (s.width, s.height, s.safe_area);
        if room(old) != room(surface) && self.root != NONE {
            self.mark(self.root as usize, Dirty::LAYOUT.with(Dirty::PAINT));
        }
        Ok(())
    }

    /// The rectangle of a node relative to its parent, in logical pixels (mirrored on a
    /// right-to-left surface).
    #[must_use]
    pub fn layout_rect(&self, node: UiNode) -> Option<Rect> {
        self.slot(node).ok().map(|i| self.lay.rel[i])
    }

    /// The rectangle of a node relative to the surface, in logical pixels.
    #[must_use]
    pub fn layout_abs_rect(&self, node: UiNode) -> Option<Rect> {
        self.slot(node).ok().map(|i| self.lay.abs[i])
    }

    /// The rectangle of a node on the physical pixel grid of the surface.
    #[must_use]
    pub fn physical_rect(&self, node: UiNode) -> Option<PhysRect> {
        self.slot(node).ok().map(|i| self.lay.phys[i])
    }

    /// Lays the tree out in the surface.
    ///
    /// The nodes with the `LAYOUT` bit (found through the `CHILDREN` summaries) are handed to
    /// the engine and the bit is cleared; slots removed since the last pass are dropped from
    /// the engine; the engine recomputes only what its cache says changed; then the results of
    /// every node are read back, mirrored on a right-to-left surface and snapped to the
    /// physical pixel grid (a new scale or direction alone only re-reads). A density
    /// change re-resolves the spacing tokens of every node. With nothing to do the pass touches
    /// nothing.
    ///
    /// # Errors
    /// The engine failed (`ATL-UI-0004`).
    pub fn layout_pass(&mut self, measure: &mut dyn Measure) -> Result<LayoutStats> {
        let mut stats = LayoutStats::default();
        let removed = std::mem::take(&mut self.lay.removed);
        for slot in &removed {
            self.lay.engine.remove_node(*slot);
        }
        self.lay.removed = removed;
        self.lay.removed.clear();
        if self.root == NONE {
            self.lay.engine.clear();
            return Ok(stats);
        }
        let density = self.ctx.density();
        if self.lay.density != Some(density) {
            self.lay.density = Some(density);
            for i in 0..self.live.len() {
                if self.live[i] {
                    self.mark(i, Dirty::LAYOUT);
                }
            }
        }
        self.sync_dirty(density.space_shift(), &mut stats)?;
        if stats.synced > 0 && self.has_absolute() {
            self.resync_all(density.space_shift(), &mut stats)?;
        }
        if stats.synced > 0 {
            self.compute_layout(measure)?;
            stats.computed = true;
        }
        if stats.synced > 0 || self.lay.full_read {
            self.read_back(&mut stats);
            self.lay.full_read = false;
        }
        Ok(stats)
    }

    /// Gives one node (its style, children and visibility) to the engine.
    fn sync_node(&mut self, i: usize, shift: i8) -> Result<()> {
        self.lay.children.clear();
        let mut child = self.first_child[i];
        while child != NONE {
            self.lay.children.push(child);
            child = self.next[child as usize];
        }
        // The root fills the surface.
        let mut owned = None;
        if i == self.root as usize {
            let mut style = self.lay.style[i].clone();
            let safe = self.lay.surface.safe_area;
            style.width = Len::Px((self.lay.surface.width - safe.start - safe.end).max(0.0));
            style.height = Len::Px((self.lay.surface.height - safe.top - safe.bottom).max(0.0));
            owned = Some(style);
        }
        let spec = NodeSpec {
            style: owned.as_ref().unwrap_or(&self.lay.style[i]),
            shift,
            children: &self.lay.children,
            hidden: !self.visible[i],
        };
        self.lay.engine.set_node(i as u32, &spec)
    }

    /// Gives every node with `LAYOUT` to the engine and clears the bit.
    fn sync_dirty(&mut self, shift: i8, stats: &mut LayoutStats) -> Result<()> {
        let mut stack = std::mem::take(&mut self.lay.stack);
        stack.clear();
        stack.push(self.root);
        let mut outcome = Ok(());
        while let Some(n) = stack.pop() {
            let i = n as usize;
            let bits = self.dirty[i];
            if bits.contains(Dirty::LAYOUT) {
                outcome = self.sync_node(i, shift);
                if outcome.is_err() {
                    break;
                }
                self.dirty[i] = bits.without(Dirty::LAYOUT);
                stats.synced += 1;
            }
            if bits.contains(Dirty::CHILDREN) {
                let mut child = self.first_child[i];
                while child != NONE {
                    stack.push(child);
                    child = self.next[child as usize];
                }
            }
        }
        self.lay.stack = stack;
        outcome
    }

    /// Whether a live node is out of flow.
    fn has_absolute(&self) -> bool {
        (0..self.live.len())
            .any(|i| self.live[i] && !matches!(self.lay.style[i].position, Position::Flow))
    }

    /// Starts the engine over and gives it every live node. The engine keeps state for
    /// out-of-flow boxes that marking dirty does not reset (the fuzz test found an incremental
    /// layout that differs from one from scratch), so a tree with such a node is laid out again
    /// whole whenever anything changed (limitation L-ui-12).
    fn resync_all(&mut self, shift: i8, stats: &mut LayoutStats) -> Result<()> {
        self.lay.engine.clear();
        stats.synced = 0;
        for i in 0..self.live.len() {
            if self.live[i] {
                self.sync_node(i, shift)?;
                self.dirty[i] = self.dirty[i].without(Dirty::LAYOUT);
                stats.synced += 1;
            }
        }
        Ok(())
    }

    fn compute_layout(&mut self, measure: &mut dyn Measure) -> Result<()> {
        let Self {
            lay,
            kind,
            text,
            generation,
            root,
            ..
        } = self;
        let safe = lay.surface.safe_area;
        let available = [
            Avail::Definite((lay.surface.width - safe.start - safe.end).max(0.0)),
            Avail::Definite((lay.surface.height - safe.top - safe.bottom).max(0.0)),
        ];
        lay.engine
            .compute(*root, available, &mut |slot, constraint| {
                let i = slot as usize;
                measure.measure(&MeasureCall {
                    node: UiNode {
                        index: slot,
                        generation: generation[i],
                    },
                    kind: kind[i],
                    text: &text[i],
                    constraint: *constraint,
                })
            })
    }

    /// Reads the engine results of every node into the columns, depth first from the root.
    /// Every node is read, not only the paths that changed: the engine may lay a subtree out
    /// again under new constraints without its own rectangle changing (found by the fuzz test
    /// that compares an incremental layout with one from scratch). The physical rectangle is
    /// recomputed only for a node that moved or resized, or after a new scale.
    fn read_back(&mut self, stats: &mut LayoutStats) {
        let surface = self.lay.surface;
        let full = self.lay.full_read;
        let mut stack = std::mem::take(&mut self.lay.stack);
        stack.clear();
        stack.push(self.root);
        while let Some(n) = stack.pop() {
            let i = n as usize;
            let p = self.parent[i];
            let mut rel = self.lay.engine.layout(n).unwrap_or_default();
            if let Position::Anchor(anchor) = self.lay.style[i].position {
                rel.x -= anchor.pivot[0] * rel.w;
                rel.y -= anchor.pivot[1] * rel.h;
            }
            let origin = if p == NONE {
                let safe = surface.safe_area;
                rel.x = if surface.direction == Direction::Rtl {
                    safe.end
                } else {
                    safe.start
                };
                rel.y = safe.top;
                Rect::default()
            } else {
                let parent = &self.lay.rel[p as usize];
                if surface.direction == Direction::Rtl {
                    rel.x = parent.w - rel.x - rel.w;
                }
                self.lay.abs[p as usize]
            };
            let abs = Rect {
                x: origin.x + rel.x,
                y: origin.y + rel.y,
                w: rel.w,
                h: rel.h,
            };
            let moved = abs.bits() != self.lay.abs[i].bits();
            self.lay.rel[i] = rel;
            self.lay.abs[i] = abs;
            if moved || full {
                self.lay.phys[i] = snap(abs, surface.scale);
            }
            stats.read += 1;
            let mut child = self.first_child[i];
            while child != NONE {
                stack.push(child);
                child = self.next[child as usize];
            }
        }
        self.lay.stack = stack;
    }
}

/// Rounds the edges (not the sizes) of a logical rectangle to the physical pixel grid, so two
/// neighbours that share an edge keep sharing it.
fn snap(r: Rect, scale: f32) -> PhysRect {
    let edge = |v: f32| -> i32 {
        let px = (v * scale).round().clamp(-EDGE_LIMIT, EDGE_LIMIT);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "clamped to the range of an i32 above"
        )]
        {
            px as i32
        }
    };
    let (x0, y0) = (edge(r.x), edge(r.y));
    PhysRect {
        x: x0,
        y: y0,
        w: edge(r.x + r.w) - x0,
        h: edge(r.y + r.h) - y0,
    }
}

/// Far beyond any screen; keeps the cast to `i32` exact.
const EDGE_LIMIT: f32 = 1.0e9; // fixed: a physical coordinate never reaches a billion pixels
