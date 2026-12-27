//! The dock tree as UI nodes: the declaration a frame reconciles and the layout styles the
//! layout pass then lays out. The tree stays data; nothing here changes it.
//!
//! A split is a node of kind `Split` whose children are `p0`, `d0`, `p1`, `d1`, ...: panes and
//! dividers. A stack is a `TabGroup` whose children are its panels, named by their ids; the
//! active one fills the stack and the others are hidden. The tab strip is the host's (the
//! Studio declares it in each panel). A stack keeps its panels `inset` pixels inside its edges,
//! so a stack drawn as a card with an edge (the Studio's) keeps that edge in sight. A panel is an
//! anchored node (`Decl::anchored`): moved to another stack it keeps its key, its nodes and their
//! state. A pane that shows nothing, and every pane beside the maximised one, is hidden with the
//! divider before it; the node names do not change.

use atlas_core::err;

use crate::containers::dock::{DockNode, DockTree};
use crate::containers::split::SplitSpec;
use crate::errors::INVALID_CONSTRAINT;
use crate::layout::{Axis, LayoutInputError};
use crate::{Decl, NodeKind, UiNode, UiTree};

/// Sizes of the dock chrome in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DockLayout {
    /// Thickness of a divider.
    pub divider: f32,
    /// Smallest width of a pane.
    pub min_pane: f32,
    /// Smallest height of a pane.
    pub min_height: f32,
    /// Room between a stack's edges and its panels.
    pub inset: f32,
}

impl Default for DockLayout {
    fn default() -> Self {
        Self {
            divider: 4.0,     // tunable: the divider thickness of the density table
            min_pane: 96.0,   // tunable: the smallest dock pane
            min_height: 96.0, // tunable: the smallest dock pane
            inset: 0.0,
        }
    }
}

/// The declaration of a node; `hidden` says which panels are not shown.
fn node_decl(node: &DockNode, name: &str, hidden: &dyn Fn(&str) -> bool) -> Decl {
    match node {
        DockNode::Stack(s) => Decl::named(name, NodeKind::TabGroup).children(
            s.tabs
                .iter()
                .filter(|t| !hidden(t))
                .map(|t| Decl::named(t, NodeKind::Panel).anchored()),
        ),
        DockNode::Split { children, .. } => {
            let mut split = Decl::named(name, NodeKind::Split);
            for (i, child) in children.iter().enumerate() {
                if i > 0 {
                    split = split.child(Decl::named(&format!("d{}", i - 1), NodeKind::Container));
                }
                split = split.child(node_decl(child, &format!("p{i}"), hidden));
            }
            split
        }
    }
}

/// A split of a dock as UI nodes ([`DockTree::splits`]).
#[derive(Clone, Debug, PartialEq)]
pub struct DockSplit {
    /// Where it is in the dock tree ([`DockTree::set_weights`]).
    pub path: Vec<usize>,
    /// Its node; the dividers are its odd children.
    pub node: UiNode,
    /// What a drag of its dividers needs.
    pub spec: SplitSpec,
}

fn mismatch() -> LayoutInputError {
    LayoutInputError::Invalid(err!(
        INVALID_CONSTRAINT,
        reason = "the dock tree and the UI nodes do not match"
    ))
}

fn apply_stack(
    tabs: &[(&str, bool)],
    tree: &mut UiTree,
    kids: Vec<UiNode>,
    layout: DockLayout,
) -> Result<(), LayoutInputError> {
    if kids.len() != tabs.len() {
        return Err(mismatch());
    }
    for ((_, active), kid) in tabs.iter().zip(kids) {
        let mut style = tree.layout_style(kid).cloned().unwrap_or_default();
        style.grow = 1.0;
        // A margin, not the stack's padding: the stack's share of its split stays its weight's.
        style.margin = crate::layout::Edges::all(crate::layout::Len::Px(layout.inset));
        tree.set_layout_style(kid, style)?;
        tree.set_visible(kid, *active)
            .map_err(LayoutInputError::Stale)?;
    }
    Ok(())
}

impl DockTree {
    /// The smallest size of a node of the dock along `axis`: a split that runs along it needs the
    /// room of all its laid out panes and their dividers; a node that is not laid out needs none.
    pub(crate) fn least(&self, node: &DockNode, axis: Axis, layout: DockLayout) -> f32 {
        if !self.laid_out(node) {
            return 0.0;
        }
        let DockNode::Split {
            axis: own,
            children,
            ..
        } = node
        else {
            return match axis {
                Axis::Row => layout.min_pane,
                Axis::Column => layout.min_height,
            };
        };
        let each = children
            .iter()
            .filter(|c| self.laid_out(c))
            .map(|c| self.least(c, axis, layout));
        if *own == axis {
            let gaps = each.clone().count().saturating_sub(1) as f32;
            each.sum::<f32>() + layout.divider * gaps
        } else {
            each.fold(0.0, f32::max)
        }
    }

    fn split_spec(&self, axis: Axis, children: &[DockNode], layout: DockLayout) -> SplitSpec {
        SplitSpec {
            axis,
            divider: layout.divider,
            min: children
                .iter()
                .map(|c| self.least(c, axis, layout))
                .collect(),
        }
    }

    fn collect_splits(
        &self,
        node: &DockNode,
        tree: &UiTree,
        ui: UiNode,
        layout: DockLayout,
        path: &[usize],
        out: &mut Vec<DockSplit>,
    ) {
        let DockNode::Split { axis, children, .. } = node else {
            return;
        };
        out.push(DockSplit {
            path: path.to_vec(),
            node: ui,
            spec: self.split_spec(*axis, children, layout),
        });
        for (i, (child, kid)) in children
            .iter()
            .zip(tree.children(ui).step_by(2))
            .enumerate()
        {
            let mut at = path.to_vec();
            at.push(i);
            self.collect_splits(child, tree, kid, layout, &at, out);
        }
    }

    fn apply_node(
        &self,
        node: &DockNode,
        tree: &mut UiTree,
        ui: UiNode,
        layout: DockLayout,
    ) -> Result<(), LayoutInputError> {
        let kids: Vec<UiNode> = tree.children(ui).collect();
        match node {
            DockNode::Stack(s) => {
                let tabs: Vec<(&str, bool)> = s
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| !self.is_hidden(t))
                    .map(|(i, t)| (t.as_str(), i == s.active))
                    .collect();
                apply_stack(&tabs, tree, kids, layout)?;
            }
            DockNode::Split {
                axis,
                weights,
                children,
            } => {
                if kids.len() != 2 * children.len() - 1 {
                    return Err(mismatch());
                }
                let spec = self.split_spec(*axis, children, layout);
                tree.apply_split_sized(ui, &spec, weights, self.flexible(children))?;
                let mut before = false;
                for (i, child) in children.iter().enumerate() {
                    let shown = self.laid_out(child);
                    let mut show = |kid: UiNode, on: bool| {
                        tree.set_visible(kid, on).map_err(LayoutInputError::Stale)
                    };
                    show(kids[2 * i], shown)?;
                    if i > 0 {
                        show(kids[2 * i - 1], shown && before)?;
                    }
                    before |= shown;
                    self.apply_node(child, tree, kids[2 * i], layout)?;
                }
            }
        }
        Ok(())
    }

    /// The declaration of the docked tree under a root named `name`; `None` when nothing is
    /// docked and shown.
    #[must_use]
    pub fn decl(&self, name: &str) -> Option<Decl> {
        let root = self.root.as_ref().filter(|r| self.shows(r))?;
        Some(node_decl(root, name, &|id| self.is_hidden(id)))
    }

    /// The declaration of a floating window (its own surface), `None` for no such window.
    #[must_use]
    pub fn floating_decl(&self, index: usize, name: &str) -> Option<Decl> {
        let window = self.floating.get(index)?;
        let stack = DockNode::Stack(window.stack.clone());
        Some(node_decl(&stack, name, &|id| self.is_hidden(id)))
    }

    /// Gives the nodes of the root of `tree` (declared with `decl`) their layout styles and
    /// visibility.
    ///
    /// # Errors
    /// The tree has no root, or its nodes are not the ones `decl` declares (`ATL-UI-0004`).
    pub fn apply(&self, tree: &mut UiTree, layout: &DockLayout) -> Result<(), LayoutInputError> {
        let (Some(root), Some(ui)) = (&self.root, tree.root()) else {
            return Err(mismatch());
        };
        self.apply_node(root, tree, ui, *layout)
    }

    /// As `apply` for a dock declared with `decl` at `node` of `tree` (not its root).
    ///
    /// # Errors
    /// Nothing is docked, or the nodes under `node` are not the ones `decl` declares
    /// (`ATL-UI-0004`).
    pub fn apply_at(
        &self,
        tree: &mut UiTree,
        node: UiNode,
        layout: &DockLayout,
    ) -> Result<(), LayoutInputError> {
        let Some(root) = &self.root else {
            return Err(mismatch());
        };
        self.apply_node(root, tree, node, *layout)
    }

    /// The splits of a dock declared with `decl` at `node` of `tree`, outermost first: the host
    /// binds a `widgets::split_handle` at each divider and gives the weights of a drag to
    /// [`DockTree::set_weights`].
    #[must_use]
    pub fn splits(&self, tree: &UiTree, node: UiNode, layout: &DockLayout) -> Vec<DockSplit> {
        let mut out = Vec::new();
        if let Some(root) = &self.root {
            self.collect_splits(root, tree, node, *layout, &[], &mut out);
        }
        out
    }

    /// As `apply` for the surface of floating window `index`.
    ///
    /// # Errors
    /// As `apply`; also when there is no such window.
    pub fn apply_floating(
        &self,
        index: usize,
        tree: &mut UiTree,
        layout: &DockLayout,
    ) -> Result<(), LayoutInputError> {
        let (Some(window), Some(ui)) = (self.floating.get(index), tree.root()) else {
            return Err(mismatch());
        };
        let stack = DockNode::Stack(window.stack.clone());
        self.apply_node(&stack, tree, ui, *layout)
    }
}
