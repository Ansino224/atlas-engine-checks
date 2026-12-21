//! The layout columns of the tree: the input style and the result rectangles of every slot, the
//! surface (size, scale, direction) and the engine with its cache. Everything belongs to one
//! `UiTree`: no global state.

use atlas_ui_style::tokens::Density;

use crate::layout::anchor::SafeArea;
use crate::layout::engine::LayoutEngine;
use crate::layout::style::LayoutStyle;
use crate::layout::taffy_engine::TaffyLayout;
use crate::layout::types::{PhysRect, Rect};

/// The reading direction of a surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    /// Left to right.
    #[default]
    Ltr,
    /// Right to left: rows, grid columns and the start and end sides mirror.
    Rtl,
}

/// The room a tree is laid out in, stored with the surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutSurface {
    /// Width in logical pixels.
    pub width: f32,
    /// Height in logical pixels.
    pub height: f32,
    /// Physical pixels per logical pixel (1.25 for 125 percent).
    pub scale: f32,
    /// The reading direction.
    pub direction: Direction,
    /// Room kept empty at the sides; the root lies inside it.
    pub safe_area: SafeArea,
}

impl Default for LayoutSurface {
    fn default() -> Self {
        Self {
            width: 0.0,
            height: 0.0,
            scale: 1.0,
            direction: Direction::Ltr,
            safe_area: SafeArea::default(),
        }
    }
}

/// Per-slot columns and the engine.
#[derive(Debug)]
pub(crate) struct LayoutColumns {
    pub(crate) style: Vec<LayoutStyle>,
    /// Relative to the parent, logical, mirrored when the surface is right-to-left.
    pub(crate) rel: Vec<Rect>,
    /// Relative to the surface, logical.
    pub(crate) abs: Vec<Rect>,
    /// Relative to the surface, on the physical pixel grid.
    pub(crate) phys: Vec<PhysRect>,
    /// Slots released since the last pass.
    pub(crate) removed: Vec<u32>,
    pub(crate) engine: Box<dyn LayoutEngine>,
    pub(crate) surface: LayoutSurface,
    /// The surface changed: every result is read back again.
    pub(crate) full_read: bool,
    /// The density the engine was last given spacing tokens under.
    pub(crate) density: Option<Density>,
    pub(crate) children: Vec<u32>,
    pub(crate) stack: Vec<u32>,
}

impl LayoutColumns {
    pub(crate) fn new() -> Self {
        Self {
            style: Vec::new(),
            rel: Vec::new(),
            abs: Vec::new(),
            phys: Vec::new(),
            removed: Vec::new(),
            engine: Box::new(TaffyLayout::new()),
            surface: LayoutSurface::default(),
            full_read: true,
            density: None,
            children: Vec::new(),
            stack: Vec::new(),
        }
    }

    /// A new blank slot.
    pub(crate) fn push(&mut self) {
        self.style.push(LayoutStyle::default());
        self.rel.push(Rect::default());
        self.abs.push(Rect::default());
        self.phys.push(PhysRect::default());
    }

    /// A slot taken from the free list.
    pub(crate) fn reset(&mut self, i: usize) {
        self.style[i] = LayoutStyle::default();
        self.rel[i] = Rect::default();
        self.abs[i] = Rect::default();
        self.phys[i] = PhysRect::default();
    }
}
