//! Splits (design 6.5): panes separated by dividers. The node's children alternate pane,
//! divider, pane, divider, pane. The weights live in the view state of the split node (they
//! survive a reconcile and belong to the user's layout), the panes are flex items that grow by
//! weight from a zero basis with a minimum size, and the dividers are fixed. Pane edges snap to
//! physical pixels like every other rectangle, so panes and dividers always add up to the split
//! exactly. A drag is [`UiTree::resize_divider`]: it moves one divider in whole physical
//! pixels, never below a minimum, and stores the new pane sizes as the weights.

use atlas_core::err;

use crate::errors::INVALID_CONSTRAINT;
use crate::layout::{Align, Axis, Container, Justify, LayoutInputError, Len, Stack};
use crate::tree::{UiNode, UiTree};

/// What a caller says about a split each frame.
#[derive(Clone, Debug, PartialEq)]
pub struct SplitSpec {
    /// The axis the panes run along.
    pub axis: Axis,
    /// The thickness of a divider in logical pixels.
    pub divider: f32,
    /// The smallest size of each pane in logical pixels; its length is the number of panes.
    pub min: Vec<f32>,
}

fn invalid(reason: &str) -> LayoutInputError {
    LayoutInputError::Invalid(err!(INVALID_CONSTRAINT, reason = reason))
}

/// The pane sizes after moving divider `divider` (between panes `divider` and `divider + 1`) by
/// `delta` physical pixels: the move is clamped so that neither neighbour goes under its
/// minimum (a pane already under it is not pushed further), the sum never changes, and the
/// result is the new weights. A divider that does not exist moves nothing.
#[must_use]
pub fn resize_weights(sizes: &[i32], mins: &[i32], divider: usize, delta: i32) -> Vec<f32> {
    let mut out = sizes.to_vec();
    if divider + 1 < out.len() {
        let min = |i: usize| mins.get(i).copied().unwrap_or(0);
        let lowest = (min(divider) - out[divider]).min(0);
        let highest = (out[divider + 1] - min(divider + 1)).max(0);
        let moved = delta.clamp(lowest, highest);
        out[divider] += moved;
        out[divider + 1] -= moved;
    }
    out.into_iter().map(|s| s as f32).collect()
}

/// The shrink of a pane that gives its room before the flexible one of its column.
const YIELDS: f32 = 1000.0; // fixed: the flexible pane gives a thousandth of what the other does

impl UiTree {
    /// The weights stored for a split node (empty: equal panes).
    #[must_use]
    pub fn split_weights(&self, node: UiNode) -> Option<Vec<f32>> {
        let i = self.slot(node).ok()?;
        Some(
            self.store
                .peek(self.key[i])
                .map_or_else(Vec::new, |s| s.split.clone()),
        )
    }

    /// Stores the weights of a split node.
    ///
    /// # Errors
    /// The handle is stale, or a weight is negative or not a number (`ATL-UI-0004`).
    pub fn set_split_weights(
        &mut self,
        node: UiNode,
        weights: &[f32],
    ) -> Result<(), LayoutInputError> {
        if weights.iter().any(|w| !w.is_finite() || *w < 0.0) {
            return Err(invalid("a split weight is negative or not a number"));
        }
        let state = self
            .view_state(node)
            .ok_or(LayoutInputError::Stale(crate::StaleNode))?;
        state.split = weights.to_vec();
        Ok(())
    }

    /// Gives the panes and dividers of a split node their layout styles from the stored weights.
    /// The size of the node itself is the caller's.
    ///
    /// # Errors
    /// The handle is stale, the spec is invalid, or the children are not
    /// pane, divider, pane, ... for the panes of the spec (`ATL-UI-0004`).
    pub fn apply_split(&mut self, node: UiNode, spec: &SplitSpec) -> Result<(), LayoutInputError> {
        let weights = self
            .split_weights(node)
            .ok_or(LayoutInputError::Stale(crate::StaleNode))?;
        self.apply_split_weights(node, spec, &weights)
    }

    /// As `apply_split` with the weights given (the dock tree keeps its own).
    pub(crate) fn apply_split_weights(
        &mut self,
        node: UiNode,
        spec: &SplitSpec,
        weights: &[f32],
    ) -> Result<(), LayoutInputError> {
        self.apply_split_sized(node, spec, weights, None)
    }

    /// As `apply_split_weights`; with `flexible` the weights are logical pixels, that pane takes
    /// the free room and the others keep their size while it has its minimum in a row and three
    /// times it in a column (a pane as low as its header shows nothing); with less room in a row
    /// they all shrink, in a column the others first, never under their minimum.
    pub(crate) fn apply_split_sized(
        &mut self,
        node: UiNode,
        spec: &SplitSpec,
        weights: &[f32],
        flexible: Option<usize>,
    ) -> Result<(), LayoutInputError> {
        let panes = spec.min.len();
        let bad = |v: &f32| !v.is_finite() || *v < 0.0;
        if panes == 0 || bad(&spec.divider) || spec.min.iter().any(bad) {
            return Err(invalid("a split needs panes and sizes of zero or more"));
        }
        let kids: Vec<UiNode> = self.children(node).collect();
        if kids.len() != 2 * panes - 1 {
            return Err(invalid(
                "the children of a split are not its panes and dividers",
            ));
        }
        let equal = weights.len() != panes || weights.iter().sum::<f32>() <= 0.0;
        let mut style = self
            .layout_style(node)
            .cloned()
            .ok_or(LayoutInputError::Stale(crate::StaleNode))?;
        style.container = Container::Stack(Stack {
            axis: spec.axis,
            wrap: false,
            gap: Len::ZERO,
            align: Align::Stretch,
            justify: Justify::Start,
        });
        self.set_layout_style(node, style)?;
        for (n, kid) in kids.into_iter().enumerate() {
            let mut style = self.layout_style(kid).cloned().unwrap_or_default();
            let (size, min) = match spec.axis {
                Axis::Row => (&mut style.width, &mut style.min_width),
                Axis::Column => (&mut style.height, &mut style.min_height),
            };
            if n % 2 == 0 {
                let pane = n / 2;
                *size = Len::Auto;
                *min = Len::Px(spec.min[pane]);
                let (basis, grow) = match flexible {
                    Some(f) if f == pane => match spec.axis {
                        Axis::Row => (spec.min[pane], 1.0),
                        Axis::Column => (3.0 * spec.min[pane], 1.0),
                    },
                    Some(_) if !equal => (weights[pane], 0.0),
                    _ => (0.0, if equal { 1.0 } else { weights[pane] }),
                };
                style.basis = Len::Px(basis);
                style.grow = grow;
                let yields = flexible.is_some_and(|f| f != pane) && spec.axis == Axis::Column;
                style.shrink = if yields { YIELDS } else { 1.0 };
            } else {
                *size = Len::Px(spec.divider);
                *min = Len::Auto;
                style.basis = Len::Auto;
                style.grow = 0.0;
                style.shrink = 0.0;
            }
            self.set_layout_style(kid, style)?;
        }
        Ok(())
    }

    /// Moves a divider by `delta` logical pixels (a drag), in whole physical pixels and never
    /// under a minimum, stores the new pane sizes as the weights, applies them and returns them.
    /// The sizes are read from the last layout pass.
    ///
    /// # Errors
    /// As `apply_split`.
    pub fn resize_divider(
        &mut self,
        node: UiNode,
        spec: &SplitSpec,
        divider: usize,
        delta: f32,
    ) -> Result<Vec<f32>, LayoutInputError> {
        let sizes = self.pane_sizes(node, spec.axis);
        self.resize_divider_from(node, spec, divider, &sizes, delta)
    }

    /// The physical sizes of a split's panes along `axis`, from the last layout pass.
    pub(crate) fn pane_sizes(&self, node: UiNode, axis: Axis) -> Vec<i32> {
        self.children(node)
            .step_by(2)
            .map(|k| {
                self.physical_rect(k).map_or(0, |r| match axis {
                    Axis::Row => r.w,
                    Axis::Column => r.h,
                })
            })
            .collect()
    }

    /// As [`UiTree::resize_divider`] from the pane sizes given: those at the start of a drag,
    /// with the whole way the pointer went since, so the divider stays under it however many
    /// moves a frame has and however far past a minimum it was.
    pub(crate) fn resize_divider_from(
        &mut self,
        node: UiNode,
        spec: &SplitSpec,
        divider: usize,
        sizes: &[i32],
        delta: f32,
    ) -> Result<Vec<f32>, LayoutInputError> {
        let scale = self.lay.surface.scale;
        if sizes.len() != spec.min.len().max(1)
            || self.children(node).count() != 2 * sizes.len() - 1
        {
            return Err(invalid(
                "the children of a split are not its panes and dividers",
            ));
        }
        let mins: Vec<i32> = spec.min.iter().map(|m| (m * scale).ceil() as i32).collect();
        let moved = if delta.is_finite() {
            (delta * scale).round() as i32
        } else {
            0
        };
        // The panes that are not shown take no part: the divider is between the nearest shown
        // ones.
        let shown: Vec<usize> = self
            .children(node)
            .step_by(2)
            .enumerate()
            .filter(|(_, n)| self.is_visible(*n) == Some(true))
            .map(|(i, _)| i)
            .collect();
        let pick = |of: &[i32]| shown.iter().map(|i| of[*i]).collect::<Vec<i32>>();
        let Some(place) = shown.iter().rposition(|i| *i <= divider) else {
            return Err(invalid("there is no shown pane before the divider"));
        };
        let moved = resize_weights(&pick(sizes), &pick(&mins), place, moved);
        let mut weights: Vec<f32> = sizes.iter().map(|s| *s as f32).collect();
        for (i, w) in shown.iter().zip(moved) {
            weights[*i] = w;
        }
        self.set_split_weights(node, &weights)?;
        self.apply_split_weights(node, spec, &weights)?;
        Ok(weights)
    }
}
