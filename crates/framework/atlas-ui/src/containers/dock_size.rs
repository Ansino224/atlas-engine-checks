//! The sizes of the dock's panes in logical pixels. With a main panel ([`DockTree::set_main`])
//! the panes that hold it take the free room and the others keep their pixels, so a column stays
//! as wide as the person made it when the window grows; a split that does not show the main panel
//! shares its room by its sizes. The host gives the extent of the dock, so an operation that makes
//! a pane gives it a size that means something.

use atlas_core::Result;

use crate::containers::dock::{bad, stack_has, DockNode, DockSide, DockTarget, DockTree};
use crate::containers::dock_ui::DockLayout;
use crate::layout::Axis;

/// The share of the whole window a panel dropped on its edge takes.
const EDGE_SHARE: f32 = 0.25; // fixed: a side column; the rest stays the larger part

/// The part of an extent along an axis.
pub(crate) fn along(axis: Axis, extent: [f32; 2]) -> f32 {
    match axis {
        Axis::Row => extent[0],
        Axis::Column => extent[1],
    }
}

fn with(axis: Axis, extent: [f32; 2], size: f32) -> [f32; 2] {
    match axis {
        Axis::Row => [size, extent[1]],
        Axis::Column => [extent[0], size],
    }
}

/// Scales the weights of a node and its children to the pixels of `extent`.
fn scale(node: &mut DockNode, extent: [f32; 2], divider: f32) {
    let DockNode::Split {
        axis,
        weights,
        children,
    } = node
    else {
        return;
    };
    let gaps = divider * children.len().saturating_sub(1) as f32;
    let room = (along(*axis, extent) - gaps).max(1.0);
    let sum: f32 = weights.iter().sum();
    let count = weights.len().max(1) as f32;
    for (w, child) in weights.iter_mut().zip(children) {
        *w = if sum > 0.0 {
            room * *w / sum
        } else {
            room / count
        };
        scale(child, with(*axis, extent, *w), divider);
    }
}

/// The path of child indices to the stack that holds `id`.
fn path_to(node: &DockNode, id: &str, out: &mut Vec<usize>) -> bool {
    match node {
        DockNode::Stack(s) => s.tabs.iter().any(|t| t == id),
        DockNode::Split { children, .. } => children.iter().enumerate().any(|(i, c)| {
            out.push(i);
            let found = path_to(c, id, out);
            if !found {
                out.pop();
            }
            found
        }),
    }
}

impl DockTree {
    /// Says which panel's panes take the free room of the window.
    pub fn set_main(&mut self, panel: &str) {
        self.main = Some(panel.to_owned());
    }

    /// Whether the weights are logical pixels.
    #[must_use]
    pub fn in_pixels(&self) -> bool {
        self.pixels
    }

    /// Turns the weights into logical pixels of a dock of `extent` (a layout of shares, as
    /// version 1 of the text had, or one built by `dock`); nothing to do when they are.
    pub fn to_pixels(&mut self, extent: [f32; 2], divider: f32) {
        if self.pixels {
            return;
        }
        self.pixels = true;
        if let Some(root) = self.root.as_mut() {
            scale(root, extent, divider);
        }
    }

    /// Whether a node takes part in the layout: it shows a panel, and it holds the maximised one
    /// when there is one.
    pub(crate) fn laid_out(&self, node: &DockNode) -> bool {
        self.shows(node) && self.maximised.as_ref().is_none_or(|m| stack_has(node, m))
    }

    /// The child that takes the free room of a split: the one that shows the main panel.
    pub(crate) fn flexible(&self, children: &[DockNode]) -> Option<usize> {
        let main = self.main.as_deref().filter(|_| self.pixels)?;
        if self.is_hidden(main) {
            return None;
        }
        children
            .iter()
            .position(|c| stack_has(c, main) && self.laid_out(c))
    }

    /// The sizes of the children of a split along its axis, in a room of `extent`.
    fn sizes(&self, node: &DockNode, extent: [f32; 2], divider: f32) -> Vec<f32> {
        let DockNode::Split {
            axis,
            weights,
            children,
        } = node
        else {
            return Vec::new();
        };
        let shown: Vec<bool> = children.iter().map(|c| self.laid_out(c)).collect();
        let count = shown.iter().filter(|s| **s).count();
        let room = (along(*axis, extent) - divider * count.saturating_sub(1) as f32).max(0.0);
        let own = |i: usize| if shown[i] { weights[i] } else { 0.0 };
        let flexible = self.flexible(children);
        let sum: f32 = (0..children.len())
            .filter(|i| Some(*i) != flexible)
            .map(own)
            .sum();
        (0..children.len())
            .map(|i| match flexible {
                Some(f) if f == i => (room - sum).max(0.0),
                Some(_) => own(i),
                None if sum > 0.0 => room * own(i) / sum,
                None => room / count.max(1) as f32,
            })
            .collect()
    }

    /// The room of the stack that holds `panel` in a dock of `extent`.
    #[must_use]
    pub fn room(&self, panel: &str, extent: [f32; 2], divider: f32) -> Option<[f32; 2]> {
        let mut node = self.root.as_ref()?;
        let mut path = Vec::new();
        if !path_to(node, panel, &mut path) {
            return None;
        }
        let mut room = extent;
        for step in path {
            let sizes = self.sizes(node, room, divider);
            let DockNode::Split { axis, children, .. } = node else {
                return None;
            };
            room = with(*axis, room, *sizes.get(step)?);
            node = children.get(step)?;
        }
        Some(room)
    }

    /// The smallest room the shown panes need, dividers included.
    #[must_use]
    pub fn least_room(&self, layout: &DockLayout) -> [f32; 2] {
        self.root.as_ref().map_or([0.0; 2], |r| {
            [
                self.least(r, Axis::Row, *layout),
                self.least(r, Axis::Column, *layout),
            ]
        })
    }

    /// The split and the place in it of the stack that holds `panel`.
    fn slot_of(&mut self, panel: &str) -> Option<(Axis, &mut Vec<f32>, usize)> {
        let mut path = Vec::new();
        if !path_to(self.root.as_ref()?, panel, &mut path) {
            return None;
        }
        let last = path.pop()?;
        let mut node = self.root.as_mut()?;
        for step in path {
            node = match node {
                DockNode::Split { children, .. } => children.get_mut(step)?,
                DockNode::Stack(_) => return None,
            };
        }
        match node {
            DockNode::Split { axis, weights, .. } => Some((*axis, weights, last)),
            DockNode::Stack(_) => None,
        }
    }

    /// As [`DockTree::dock`] in a layout of pixels in a dock of `extent`: a pane split off a
    /// stack takes half of it, a panel at the edge of the window a quarter of the window.
    ///
    /// # Errors
    /// As [`DockTree::dock`]; the layout is unchanged.
    pub fn dock_in(
        &mut self,
        panel: &str,
        target: DockTarget<'_>,
        side: DockSide,
        extent: [f32; 2],
        divider: f32,
    ) -> Result<()> {
        let mut next = self.clone();
        next.to_pixels(extent, divider);
        let nothing_shown = !next.root.as_ref().is_some_and(|r| next.shows(r));
        let side = if nothing_shown { DockSide::Right } else { side };
        let axis = match side {
            DockSide::Left | DockSide::Right => Axis::Row,
            DockSide::Top | DockSide::Bottom => Axis::Column,
            DockSide::Center => {
                next.dock(panel, target, side)?;
                *self = next;
                return Ok(());
            }
        };
        // The room once the panel left its place: an emptied pane gave its room away.
        let mut without = next.clone();
        if without.holds(panel) {
            without.close(panel)?;
        }
        let room = match target {
            DockTarget::Panel(t) => without.room(t, extent, divider),
            DockTarget::Root => Some(extent),
        };
        next.dock(panel, target, side)?;
        let room = room.ok_or_else(|| bad("the dock target is not docked"))?;
        let space = along(axis, room);
        if let Some((_, weights, at)) = next.slot_of(panel) {
            // Before its neighbour on the left and above, after it on the right and below.
            let neighbour = match side {
                DockSide::Left | DockSide::Top => at + 1,
                _ => at.wrapping_sub(1),
            };
            let fresh = weights.len() == 2;
            let taken = match target {
                DockTarget::Panel(_) => ((space - divider) / 2.0).max(1.0),
                DockTarget::Root => (space * EDGE_SHARE).max(1.0),
            };
            weights[at] = taken;
            let shared = matches!(target, DockTarget::Panel(_));
            if let Some(w) = weights.get_mut(neighbour) {
                if shared || fresh {
                    *w = (space - divider - taken).max(1.0);
                }
            }
        }
        *self = next;
        Ok(())
    }

    /// Takes the pixel sizes a drag of a divider gave the split at `path`; a child that is not
    /// shown keeps its own.
    ///
    /// # Errors
    /// As [`DockTree::set_weights`].
    pub fn resize(&mut self, path: &[usize], sizes: &[f32]) -> Result<()> {
        let mut node = self.root.as_ref();
        for step in path {
            node = match node {
                Some(DockNode::Split { children, .. }) => children.get(*step),
                _ => None,
            };
        }
        let Some(DockNode::Split {
            weights, children, ..
        }) = node
        else {
            return Err(bad("there is no split at that path"));
        };
        let kept: Vec<f32> = children
            .iter()
            .enumerate()
            .map(|(i, c)| match sizes.get(i) {
                Some(s) if self.laid_out(c) => *s,
                _ => weights.get(i).copied().unwrap_or(1.0),
            })
            .collect();
        self.set_weights(path, &kept)
    }
}
