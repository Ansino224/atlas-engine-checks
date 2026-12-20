//! `TaffyLayout`: the [`LayoutEngine`] over the `taffy` crate (pinned, ADR 0014; see
//! `docs/dependencies.md`). Only this file names Taffy. Sizes are border-box. Right-to-left is
//! not asked of Taffy: the tree mirrors the finished geometry (see the layout pass), so this
//! adapter lays out as left-to-right with `start` as left and `end` as right.

use atlas_core::{err, Result};
use taffy::prelude::{NodeId, TaffyTree};
use taffy::style::{
    AlignContent, AlignItems, AvailableSpace, Dimension, Display, FlexDirection, FlexWrap,
    GridPlacement, GridTemplateComponent, JustifyContent, LengthPercentage, LengthPercentageAuto,
    Position as TaffyPosition, Style,
};
use taffy::{geometry, style_helpers};

use crate::errors::INVALID_CONSTRAINT;
use crate::layout::engine::{LayoutEngine, MeasureFn, NodeSpec};
use crate::layout::style::{Align, Axis, Container, Justify, LayoutStyle, Place, Position, Track};
use crate::layout::types::{Avail, Constraint, Edges, Len, Rect};

/// The Taffy engine: one tree per surface, with its own per-node cache.
#[derive(Debug)]
pub struct TaffyLayout {
    tree: TaffyTree<u32>,
    ids: Vec<Option<NodeId>>,
}

impl Default for TaffyLayout {
    fn default() -> Self {
        Self::new()
    }
}

fn refused(what: &str) -> atlas_core::AtlasError {
    err!(INVALID_CONSTRAINT, reason = what)
}

impl TaffyLayout {
    /// An empty engine. Rounding is off: the tree snaps to the physical pixel itself.
    #[must_use]
    pub fn new() -> Self {
        let mut tree = TaffyTree::new();
        tree.disable_rounding();
        Self {
            tree,
            ids: Vec::new(),
        }
    }

    /// How many answers of a measured leaf are remembered.
    #[cfg(test)]
    pub(crate) fn answers(&self, _slot: u32) -> usize {
        0
    }

    fn id_of(&self, slot: u32) -> Option<NodeId> {
        self.ids.get(slot as usize).copied().flatten()
    }

    fn ensure(&mut self, slot: u32) -> Result<NodeId> {
        let at = slot as usize;
        if self.ids.len() <= at {
            self.ids.resize(at + 1, None);
        }
        if let Some(id) = self.ids[at] {
            return Ok(id);
        }
        let id = self
            .tree
            .new_leaf(Style::default())
            .map_err(|_| refused("the layout engine could not create a node"))?;
        self.ids[at] = Some(id);
        Ok(id)
    }
}

impl LayoutEngine for TaffyLayout {
    fn set_node(&mut self, slot: u32, spec: &NodeSpec<'_>) -> Result<()> {
        let id = self.ensure(slot)?;
        let mut children = Vec::with_capacity(spec.children.len());
        for child in spec.children {
            children.push(self.ensure(*child)?);
        }
        let fail = |_| refused("the layout engine refused a node");
        self.tree
            .set_style(id, convert(spec.style, spec.shift, spec.hidden))
            .map_err(fail)?;
        self.tree
            .set_node_context(id, spec.style.measured.then_some(slot))
            .map_err(fail)?;
        let old = self.tree.children(id).map_err(fail)?;
        if old != children {
            // `set_children` unlinks the old children from this parent; one that another parent
            // already adopted in this pass must be linked to it again afterwards.
            let adopters: Vec<NodeId> = old
                .iter()
                .filter(|c| !children.contains(c))
                .filter_map(|c| self.tree.parent(*c).filter(|p| *p != id))
                .collect();
            self.tree.set_children(id, &children).map_err(fail)?;
            for adopter in adopters {
                let kept = self.tree.children(adopter).map_err(fail)?;
                self.tree.set_children(adopter, &kept).map_err(fail)?;
            }
        }
        // Taffy stops marking at the first node whose cache is already empty, and a node it
        // never cached (hidden, out of flow) looks empty although its ancestors are valid:
        // mark every ancestor by hand so a change is never missed.
        let mut at = id;
        self.tree.mark_dirty(at).map_err(fail)?;
        while let Some(parent) = self.tree.parent(at) {
            self.tree.mark_dirty(parent).map_err(fail)?;
            at = parent;
        }
        Ok(())
    }

    fn remove_node(&mut self, slot: u32) {
        if let Some(id) = self.id_of(slot) {
            // The id is ours and live; a failure could only mean it was already gone.
            let _ = self.tree.remove(id);
            self.ids[slot as usize] = None;
        }
    }

    fn clear(&mut self) {
        self.tree.clear();
        self.ids.clear();
    }

    fn compute(
        &mut self,
        root: u32,
        available: [Avail; 2],
        measure: &mut MeasureFn<'_>,
    ) -> Result<bool> {
        let id = self
            .id_of(root)
            .ok_or_else(|| refused("the layout root is not known to the engine"))?;
        let space = geometry::Size {
            width: space(available[0]),
            height: space(available[1]),
        };
        self.tree
            .compute_layout_with_measure(id, space, |inputs, _node, context, style| {
                taffy::compute_leaf_layout(
                    inputs,
                    style,
                    |_, _| 0.0,
                    |known, avail| match context {
                        Some(slot) => {
                            let c = Constraint {
                                known_w: known.width,
                                known_h: known.height,
                                avail_w: back(avail.width),
                                avail_h: back(avail.height),
                            };
                            let s = measure(*slot, &c);
                            geometry::Size {
                                width: finite(s.w),
                                height: finite(s.h),
                            }
                        }
                        None => geometry::Size::ZERO,
                    },
                )
            })
            .map_err(|_| refused("the layout engine failed to compute"))?;
        Ok(true)
    }

    fn layout(&self, slot: u32) -> Option<Rect> {
        let id = self.id_of(slot)?;
        let l = self.tree.unrounded_layout(id);
        Some(Rect {
            x: l.location.x,
            y: l.location.y,
            w: l.size.width,
            h: l.size.height,
        })
    }
}

/// A measured size the engine can use: not negative, not a number becomes zero.
fn finite(v: f32) -> f32 {
    if v.is_finite() {
        v.max(0.0)
    } else {
        0.0
    }
}

fn space(a: Avail) -> AvailableSpace {
    match a {
        Avail::Definite(v) => AvailableSpace::Definite(v),
        Avail::MinContent => AvailableSpace::MinContent,
        Avail::MaxContent => AvailableSpace::MaxContent,
    }
}

fn back(a: AvailableSpace) -> Avail {
    match a {
        AvailableSpace::Definite(v) => Avail::Definite(v),
        AvailableSpace::MinContent => Avail::MinContent,
        AvailableSpace::MaxContent => Avail::MaxContent,
    }
}

fn dimension(len: Len, shift: i8) -> Dimension {
    match len {
        Len::Auto => Dimension::auto(),
        Len::Pct(v) => Dimension::percent(v),
        other => Dimension::length(other.px(shift).unwrap_or(0.0)),
    }
}

fn auto_len(len: Len, shift: i8) -> LengthPercentageAuto {
    match len {
        Len::Auto => LengthPercentageAuto::auto(),
        Len::Pct(v) => LengthPercentageAuto::percent(v),
        other => LengthPercentageAuto::length(other.px(shift).unwrap_or(0.0)),
    }
}

fn plain_len(len: Len, shift: i8) -> LengthPercentage {
    match len {
        Len::Pct(v) => LengthPercentage::percent(v),
        other => LengthPercentage::length(other.px(shift).unwrap_or(0.0)),
    }
}

fn sides<T>(edges: Edges, f: impl Fn(Len) -> T) -> geometry::Rect<T> {
    geometry::Rect {
        left: f(edges.start),
        right: f(edges.end),
        top: f(edges.top),
        bottom: f(edges.bottom),
    }
}

fn align(a: Align) -> AlignItems {
    match a {
        Align::Start => AlignItems::FLEX_START,
        Align::End => AlignItems::FLEX_END,
        Align::Center => AlignItems::CENTER,
        Align::Stretch => AlignItems::STRETCH,
    }
}

fn justify(j: Justify) -> JustifyContent {
    match j {
        Justify::Start => JustifyContent::FLEX_START,
        Justify::End => JustifyContent::FLEX_END,
        Justify::Center => JustifyContent::CENTER,
        Justify::SpaceBetween => JustifyContent::SPACE_BETWEEN,
        Justify::SpaceAround => JustifyContent::SPACE_AROUND,
        Justify::SpaceEvenly => JustifyContent::SPACE_EVENLY,
    }
}

fn track(t: Track) -> GridTemplateComponent<String> {
    GridTemplateComponent::Single(match t {
        Track::Px(v) => style_helpers::length(v),
        Track::Fr(v) => style_helpers::fr(v),
        Track::Auto => style_helpers::auto(),
        Track::MinContent => style_helpers::min_content(),
        Track::MaxContent => style_helpers::max_content(),
    })
}

fn placement(p: Place) -> geometry::Line<GridPlacement<String>> {
    let start = p.line.map_or(GridPlacement::Auto, style_helpers::line);
    let end = if p.span > 1 {
        GridPlacement::Span(p.span)
    } else {
        GridPlacement::Auto
    };
    geometry::Line { start, end }
}

/// Our style as a Taffy style: spacing tokens resolved by `shift`, `hidden` as `display: none`.
fn convert(s: &LayoutStyle, shift: i8, hidden: bool) -> Style {
    let mut out = Style {
        size: geometry::Size {
            width: dimension(s.width, shift),
            height: dimension(s.height, shift),
        },
        min_size: geometry::Size {
            width: auto_len(s.min_width, shift),
            height: auto_len(s.min_height, shift),
        },
        max_size: geometry::Size {
            width: auto_len(s.max_width, shift),
            height: auto_len(s.max_height, shift),
        },
        margin: sides(s.margin, |l| auto_len(l, shift)),
        padding: sides(s.padding, |l| plain_len(l, shift)),
        flex_grow: s.grow,
        flex_shrink: s.shrink,
        flex_basis: dimension(s.basis, shift),
        align_self: s.align_self.map(align),
        grid_column: placement(s.column),
        grid_row: placement(s.row),
        // Every in-flow node is a containing block, so an out-of-flow child resolves its
        // insets against its parent, as the layout style promises. Taffy's default is
        // `Static`, which hands the child to the nearest positioned ancestor (the root): its
        // `end`, `bottom` and percentages were measured against the surface. `Relative` with
        // no insets does not move the node itself.
        position: TaffyPosition::Relative,
        ..Style::default()
    };
    let inset = match s.position {
        Position::Flow => None,
        Position::Absolute(inset) => Some(inset),
        Position::Anchor(anchor) => Some(anchor.insets()),
    };
    if let Some(inset) = inset {
        out.position = TaffyPosition::Absolute;
        out.inset = sides(inset, |l| auto_len(l, shift));
    }
    match &s.container {
        Container::Stack(st) => {
            out.display = Display::Flex;
            out.flex_direction = match st.axis {
                Axis::Row => FlexDirection::Row,
                Axis::Column => FlexDirection::Column,
            };
            out.flex_wrap = if st.wrap {
                FlexWrap::Wrap
            } else {
                FlexWrap::NoWrap
            };
            let gap = plain_len(st.gap, shift);
            out.gap = geometry::Size {
                width: gap,
                height: gap,
            };
            out.align_items = align(st.align);
            out.justify_content = justify(st.justify);
            out.align_content = AlignContent::FLEX_START;
        }
        Container::Grid(g) => {
            out.display = Display::Grid;
            out.grid_template_columns = g.columns.iter().map(|t| track(*t)).collect();
            out.grid_template_rows = g.rows.iter().map(|t| track(*t)).collect();
            let gap = plain_len(g.gap, shift);
            out.gap = geometry::Size {
                width: gap,
                height: gap,
            };
            out.align_items = align(g.align);
        }
    }
    if hidden {
        out.display = Display::None;
    }
    out
}
