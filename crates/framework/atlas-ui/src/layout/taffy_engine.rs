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
use taffy::{geometry, style_helpers, DetailedLayoutInfo, TraversePartialTree};

use crate::errors::INVALID_CONSTRAINT;
use crate::layout::engine::{LayoutEngine, MeasureFn, NodeSpec};
use crate::layout::style::{Align, Axis, Container, Justify, LayoutStyle, Place, Position, Track};
use crate::layout::types::{Avail, Constraint, Edges, Len, Rect, Size};

/// Answers of a measured leaf the adapter remembers; a leaf with this many is laid out again
/// without asking.
const ANSWERS: usize = 16; // fixed: more than the constraints one layout asks a leaf

/// What the adapter knows of one slot.
#[derive(Debug)]
struct Known {
    id: NodeId,
    /// The slot was given with [`LayoutEngine::set_node`], not only named as a child.
    given: bool,
    /// Its least or greatest height is a part of its parent's.
    part_of_parent: bool,
    /// What the measure hook answered since the engine last forgot this leaf: every size the
    /// engine's caches hold of it is one of these.
    answers: Vec<(Constraint, Size)>,
}

/// The Taffy engine: one tree per surface, with its own per-node cache.
///
/// A node given again as it was is not laid out again. A measured leaf given again (its text or
/// font changed, which the engine cannot see) is asked the constraints it was asked before: when
/// every answer is the old one, nothing computed from them can differ.
#[derive(Debug)]
pub struct TaffyLayout {
    tree: TaffyTree<u32>,
    slots: Vec<Option<Known>>,
    /// Measured leaves given again as they were.
    asked_again: Vec<u32>,
    /// A node changed since the last computation.
    changed: bool,
    last: Option<(u32, [Avail; 2])>,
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
            slots: Vec::new(),
            asked_again: Vec::new(),
            changed: true,
            last: None,
        }
    }

    /// How many answers of a measured leaf are remembered.
    #[cfg(test)]
    pub(crate) fn answers(&self, slot: u32) -> usize {
        self.known(slot).map_or(0, |k| k.answers.len())
    }

    fn known(&self, slot: u32) -> Option<&Known> {
        self.slots.get(slot as usize)?.as_ref()
    }

    fn id_of(&self, slot: u32) -> Option<NodeId> {
        self.known(slot).map(|k| k.id)
    }

    fn new_node(&mut self) -> Result<NodeId> {
        self.tree
            .new_leaf(Style::default())
            .map_err(|_| refused("the layout engine could not create a node"))
    }

    fn ensure(&mut self, slot: u32) -> Result<NodeId> {
        if let Some(id) = self.id_of(slot) {
            return Ok(id);
        }
        let id = self.new_node()?;
        let at = slot as usize;
        if self.slots.len() <= at {
            self.slots.resize_with(at + 1, || None);
        }
        self.slots[at] = Some(Known {
            id,
            given: false,
            part_of_parent: false,
            answers: Vec::new(),
        });
        Ok(id)
    }

    /// Taffy never forgets the tracks of a grid: a node that became a stack would still place
    /// its out-of-flow children in them. Such a node gets a new Taffy node in its place.
    fn renew(&mut self, slot: u32, id: NodeId) -> Result<NodeId> {
        let fail = |_| refused("the layout engine could not replace a node");
        let new = self.new_node()?;
        if let Some(parent) = self.tree.parent(id) {
            if let Some(at) = self.tree.child_ids(parent).position(|c| c == id) {
                self.tree
                    .replace_child_at_index(parent, at, new)
                    .map_err(fail)?;
            }
        }
        self.tree.remove(id).map_err(fail)?;
        if let Some(Some(known)) = self.slots.get_mut(slot as usize) {
            known.id = new;
            known.given = false;
        }
        Ok(new)
    }

    /// Marks a node and every ancestor for layout. Taffy stops marking at the first node whose
    /// cache is already empty, and a node it never cached (hidden, out of flow) looks empty
    /// although its ancestors are valid: mark every ancestor by hand so a change is never missed.
    fn mark(&mut self, id: NodeId) -> Result<()> {
        self.changed = true;
        let mut at = Some(id);
        while let Some(node) = at {
            self.tree
                .mark_dirty(node)
                .map_err(|_| refused("the layout engine refused a node"))?;
            at = self.tree.parent(node);
        }
        Ok(())
    }

    /// Taffy keeps the measured sizes of a node without the height of its parent in the key: a
    /// node whose least or greatest height is a part of that height would keep the size it had
    /// under the old one. Such nodes are measured again whenever anything is.
    fn forget_parts(&mut self) -> Result<()> {
        for at in 0..self.slots.len() {
            if let Some(known) = self.slots[at].as_ref().filter(|k| k.part_of_parent) {
                self.mark(known.id)?;
            }
        }
        Ok(())
    }

    /// Asks each leaf given again what it answered before, and marks the ones whose answer is
    /// another now.
    fn ask_again(&mut self, measure: &mut MeasureFn<'_>) -> Result<()> {
        while let Some(slot) = self.asked_again.pop() {
            let Some(Some(known)) = self.slots.get_mut(slot as usize) else {
                continue;
            };
            let same = known.answers.len() < ANSWERS
                && known
                    .answers
                    .iter()
                    .all(|(c, s)| same_size(measure(slot, c), *s));
            if !same {
                known.answers.clear();
                let id = known.id;
                self.mark(id)?;
            }
        }
        Ok(())
    }
}

fn same_size(a: Size, b: Size) -> bool {
    (a.w.to_bits(), a.h.to_bits()) == (b.w.to_bits(), b.h.to_bits())
}

impl LayoutEngine for TaffyLayout {
    fn set_node(&mut self, slot: u32, spec: &NodeSpec<'_>) -> Result<()> {
        let mut id = self.ensure(slot)?;
        let style = convert(spec.style, spec.shift, spec.hidden);
        let gridded = matches!(
            self.tree.detailed_layout_info(id),
            DetailedLayoutInfo::Grid(_)
        );
        if gridded && style.display != Display::Grid {
            id = self.renew(slot, id)?;
        }
        let mut children = Vec::with_capacity(spec.children.len());
        for child in spec.children {
            children.push(self.ensure(*child)?);
        }
        let fail = |_| refused("the layout engine refused a node");
        let same_children = self.tree.child_ids(id).eq(children.iter().copied());
        let measured = self.tree.get_node_context(id).is_some();
        if self.known(slot).is_some_and(|k| k.given)
            && same_children
            && measured == spec.style.measured
            && *self.tree.style(id).map_err(fail)? == style
        {
            if measured {
                self.asked_again.push(slot);
            }
            return Ok(());
        }
        if let Some(Some(known)) = self.slots.get_mut(slot as usize) {
            known.given = true;
            known.part_of_parent = [spec.style.min_height, spec.style.max_height]
                .iter()
                .any(|l| matches!(l, Len::Pct(_)));
            known.answers.clear();
        }
        self.tree.set_style(id, style).map_err(fail)?;
        self.tree
            .set_node_context(id, spec.style.measured.then_some(slot))
            .map_err(fail)?;
        if !same_children {
            // A child that comes from another parent leaves it: that one is laid out again too.
            for child in &children {
                if let Some(from) = self.tree.parent(*child).filter(|p| *p != id) {
                    self.mark(from)?;
                }
            }
            // `set_children` unlinks the old children from this parent; one that another parent
            // already adopted in this pass must be linked to it again afterwards.
            let old = self.tree.children(id).map_err(fail)?;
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
        self.mark(id)
    }

    fn remove_node(&mut self, slot: u32) {
        if let Some(id) = self.id_of(slot) {
            // The id is ours and live; a failure could only mean it was already gone.
            let _ = self.mark(id);
            let _ = self.tree.remove(id);
            self.slots[slot as usize] = None;
        }
    }

    fn clear(&mut self) {
        self.tree.clear();
        self.slots.clear();
        self.asked_again.clear();
        self.changed = true;
    }

    fn compute(
        &mut self,
        root: u32,
        available: [Avail; 2],
        measure: &mut MeasureFn<'_>,
    ) -> Result<bool> {
        self.ask_again(measure)?;
        if !self.changed && self.last == Some((root, available)) {
            return Ok(false);
        }
        self.forget_parts()?;
        let id = self
            .id_of(root)
            .ok_or_else(|| refused("the layout root is not known to the engine"))?;
        let space = geometry::Size {
            width: space(available[0]),
            height: space(available[1]),
        };
        let slots = &mut self.slots;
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
                            if let Some(Some(known)) = slots.get_mut(*slot as usize) {
                                let new = known.answers.iter().all(|(asked, _)| *asked != c);
                                if new && known.answers.len() < ANSWERS {
                                    known.answers.push((c, s));
                                }
                            }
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
        self.changed = false;
        self.last = Some((root, available));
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
