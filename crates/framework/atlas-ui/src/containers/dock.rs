//! The docking model (design 6.5): a dock tree of splits (an axis, children, weights) whose
//! leaves are tab stacks of panels named by a stable slot id, plus floating windows. It is plain
//! data changed only by the operations below, so keyboard, palette and MCP commands share them.
//!
//! The form is canonical after every operation: no empty stack, no split with fewer than two
//! children, no split directly inside a split of the same axis (it is merged, its weights scaled
//! to the slot it takes), no panel twice. An operation that fails changes nothing. `dock` also
//! opens a panel that is not in the layout yet.
//!
//! A closed panel ([`DockTree::hide`]) keeps its place in the tree and is not shown: a stack with
//! no shown tab takes no room, and [`DockTree::show`] brings the panel back where it was. The
//! sizes of the panes in pixels: `dock_size`. Text form: `dock_text`. Translation to UI nodes:
//! `dock_ui`.

use std::collections::BTreeSet;

use atlas_core::{err, AtlasError, Result};

use crate::errors::INVALID_CONSTRAINT;
use crate::layout::Axis;

/// The deepest nesting of splits the model and its text accept.
pub(crate) const MAX_DEPTH: usize = 64; // fixed: far beyond any real workspace, bounds recursion

/// Where a panel goes relative to its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockSide {
    /// A new pane before the target, side by side.
    Left,
    /// A new pane after the target, side by side.
    Right,
    /// A new pane above the target.
    Top,
    /// A new pane below the target.
    Bottom,
    /// A new tab of the target's stack.
    Center,
}

/// What a panel is docked against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockTarget<'a> {
    /// The stack that holds this panel.
    Panel(&'a str),
    /// The whole window (its first stack for `Center`).
    Root,
}

/// The tabs of a stack and the active one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabStack {
    /// Panel ids in tab order.
    pub tabs: Vec<String>,
    /// Index of the active tab.
    pub active: usize,
}

/// A node of the dock tree.
#[derive(Clone, Debug, PartialEq)]
pub enum DockNode {
    /// Panes side by side or one above the other, sized by weights.
    Split {
        /// The axis the children run along.
        axis: Axis,
        /// One weight per child.
        weights: Vec<f32>,
        /// At least two children.
        children: Vec<DockNode>,
    },
    /// A leaf: tabs.
    Stack(TabStack),
}

/// A window of its own holding one stack.
#[derive(Clone, Debug, PartialEq)]
pub struct FloatingWindow {
    /// `[x, y, width, height]` in logical pixels of the monitor.
    pub rect: [f32; 4],
    /// The panels of the window.
    pub stack: TabStack,
}

/// The dock tree of a workspace.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DockTree {
    pub(crate) root: Option<DockNode>,
    pub(crate) floating: Vec<FloatingWindow>,
    /// The panels in the tree that the person closed.
    pub(crate) closed: BTreeSet<String>,
    /// The panels in the tree that the host does not have.
    pub(crate) absent: BTreeSet<String>,
    /// The panel that fills the dock (not part of the text form).
    pub(crate) maximised: Option<String>,
    /// The panel whose panes take the free room (not part of the text form).
    pub(crate) main: Option<String>,
    /// The weights are logical pixels.
    pub(crate) pixels: bool,
}

pub(crate) fn bad(reason: &str) -> AtlasError {
    err!(INVALID_CONSTRAINT, reason = reason)
}

/// A panel id is a token: not empty, no space or control character.
pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub(crate) fn stack_has(node: &DockNode, id: &str) -> bool {
    match node {
        DockNode::Stack(s) => s.tabs.iter().any(|t| t == id),
        DockNode::Split { children, .. } => children.iter().any(|c| stack_has(c, id)),
    }
}

fn find_stack<'a>(node: &'a mut DockNode, id: &str) -> Option<&'a mut TabStack> {
    match node {
        DockNode::Stack(s) => s.tabs.iter().any(|t| t == id).then_some(s),
        DockNode::Split { children, .. } => children.iter_mut().find_map(|c| find_stack(c, id)),
    }
}

/// The panels of a node, in tree order.
pub(crate) fn ids_of<'a>(node: &'a DockNode, out: &mut Vec<&'a str>) {
    match node {
        DockNode::Stack(s) => out.extend(s.tabs.iter().map(String::as_str)),
        DockNode::Split { children, .. } => children.iter().for_each(|c| ids_of(c, out)),
    }
}

/// Makes the active tab of every stack a shown one, when it has one.
fn settle_active(node: &mut DockNode, hidden: &dyn Fn(&str) -> bool) {
    match node {
        DockNode::Split { children, .. } => {
            for c in children {
                settle_active(c, hidden);
            }
        }
        DockNode::Stack(s) => {
            let shown = |i: &usize| s.tabs.get(*i).is_some_and(|t| !hidden(t));
            if !shown(&s.active) {
                // The next shown tab, as when a tab is taken out, else the one before.
                let next = (s.active..s.tabs.len()).find(shown);
                let before = (0..s.active).rev().find(shown);
                s.active = next.or(before).unwrap_or(s.active);
            }
        }
    }
}

fn take_tab(stack: &mut TabStack, id: &str) -> bool {
    let Some(at) = stack.tabs.iter().position(|t| t == id) else {
        return false;
    };
    stack.tabs.remove(at);
    if at < stack.active {
        stack.active -= 1;
    }
    stack.active = stack.active.min(stack.tabs.len().saturating_sub(1));
    true
}

fn remove_from(node: &mut DockNode, id: &str) -> bool {
    match node {
        DockNode::Stack(s) => take_tab(s, id),
        DockNode::Split { children, .. } => children.iter_mut().any(|c| remove_from(c, id)),
    }
}

/// Drops empty stacks and single-child splits and merges nested splits of one axis.
fn normalize(node: DockNode) -> Option<DockNode> {
    match node {
        DockNode::Stack(s) => (!s.tabs.is_empty()).then_some(DockNode::Stack(s)),
        DockNode::Split {
            axis,
            weights,
            children,
        } => {
            let (mut kids, mut ws) = (Vec::new(), Vec::new());
            for (child, w) in children.into_iter().zip(weights) {
                match normalize(child) {
                    None => {}
                    Some(DockNode::Split {
                        axis: inner,
                        weights: inner_w,
                        children: inner_kids,
                    }) if inner == axis => {
                        let sum: f32 = inner_w.iter().sum();
                        let share = inner_kids.len() as f32;
                        for (kid, iw) in inner_kids.into_iter().zip(inner_w) {
                            ws.push(if sum > 0.0 { w * iw / sum } else { w / share });
                            kids.push(kid);
                        }
                    }
                    Some(other) => {
                        kids.push(other);
                        ws.push(w);
                    }
                }
            }
            match kids.len() {
                0 => None,
                1 => kids.pop(),
                _ => Some(DockNode::Split {
                    axis,
                    weights: ws,
                    children: kids,
                }),
            }
        }
    }
}

/// Splits the stack that holds `target`: the new stack goes before or after it.
fn split_at(node: &mut DockNode, target: &str, new: &str, axis: Axis, before: bool) -> bool {
    let fresh = || {
        DockNode::Stack(TabStack {
            tabs: vec![new.to_string()],
            active: 0,
        })
    };
    match node {
        DockNode::Stack(s) if s.tabs.iter().any(|t| t == target) => {
            let old = std::mem::replace(node, fresh());
            let children = if before {
                vec![node.clone(), old]
            } else {
                vec![old, node.clone()]
            };
            *node = DockNode::Split {
                axis,
                weights: vec![1.0, 1.0],
                children,
            };
            true
        }
        DockNode::Stack(_) => false,
        DockNode::Split {
            axis: own,
            weights,
            children,
        } => {
            for i in 0..children.len() {
                let holds = matches!(&children[i], DockNode::Stack(s) if s.tabs.iter().any(|t| t == target));
                if holds && *own == axis {
                    let half = weights[i] / 2.0;
                    weights[i] = half;
                    let at = if before { i } else { i + 1 };
                    weights.insert(at, half);
                    children.insert(at, fresh());
                    return true;
                }
                if split_at(&mut children[i], target, new, axis, before) {
                    return true;
                }
            }
            false
        }
    }
}

impl DockTree {
    /// An empty layout.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The docked tree, if any panel is docked.
    #[must_use]
    pub fn root(&self) -> Option<&DockNode> {
        self.root.as_ref()
    }

    /// The floating windows.
    #[must_use]
    pub fn floating(&self) -> &[FloatingWindow] {
        &self.floating
    }

    /// Every shown panel id: docked ones in tree order, then floating ones.
    #[must_use]
    pub fn panels(&self) -> Vec<&str> {
        let mut out = self.all_panels();
        out.retain(|id| !self.is_hidden(id));
        out
    }

    /// Every panel id with a place in the layout, the closed ones included.
    #[must_use]
    pub fn all_panels(&self) -> Vec<&str> {
        let mut out = Vec::new();
        if let Some(root) = &self.root {
            ids_of(root, &mut out);
        }
        for window in &self.floating {
            out.extend(window.stack.tabs.iter().map(String::as_str));
        }
        out
    }

    /// Whether the panel is shown (docked or floating).
    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.holds(id) && !self.is_hidden(id)
    }

    /// Whether the panel has a place in the layout, shown or closed.
    #[must_use]
    pub fn holds(&self, id: &str) -> bool {
        self.root.as_ref().is_some_and(|r| stack_has(r, id))
            || self
                .floating
                .iter()
                .any(|w| w.stack.tabs.iter().any(|t| t == id))
    }

    /// Whether a panel in the tree is not shown.
    pub(crate) fn is_hidden(&self, id: &str) -> bool {
        self.closed.contains(id) || self.absent.contains(id)
    }

    /// Whether a node shows any panel.
    pub(crate) fn shows(&self, node: &DockNode) -> bool {
        match node {
            DockNode::Stack(s) => s.tabs.iter().any(|t| !self.is_hidden(t)),
            DockNode::Split { children, .. } => children.iter().any(|c| self.shows(c)),
        }
    }

    /// Puts the active tabs on shown panels after one was hidden.
    fn settle(&mut self) {
        let Some(mut root) = self.root.take() else {
            return;
        };
        settle_active(&mut root, &|id| self.is_hidden(id));
        self.root = Some(root);
    }

    /// Closes a panel and keeps its place: [`DockTree::show`] brings it back there. A floating
    /// panel is taken out.
    ///
    /// # Errors
    /// `ATL-UI-0004` when the panel is not shown.
    pub fn hide(&mut self, panel: &str) -> Result<()> {
        if !self.contains(panel) {
            return Err(bad("the panel is not in the layout"));
        }
        if !self.root.as_ref().is_some_and(|r| stack_has(r, panel)) {
            return self.close(panel);
        }
        self.closed.insert(panel.to_owned());
        self.maximised = None;
        self.settle();
        Ok(())
    }

    /// Shows a closed panel where it was, in front; `false` when the layout has no place for it
    /// (it was never in it, or it is shown).
    pub fn show(&mut self, panel: &str) -> bool {
        if !self.closed.remove(panel) {
            return false;
        }
        self.maximised = None;
        self.settle();
        let _ = self.activate_tab(panel);
        true
    }

    /// Says which panels of the layout the host does not have: they keep their places and are
    /// not shown.
    pub fn set_absent(&mut self, absent: impl IntoIterator<Item = String>) {
        self.absent = absent.into_iter().collect();
        self.settle();
    }

    /// The panel that fills the dock, if one does.
    #[must_use]
    pub fn maximised(&self) -> Option<&str> {
        self.maximised.as_deref()
    }

    /// Fills the dock with a panel; the rest keeps its place and state until
    /// [`DockTree::restore`], or until the layout changes. Not part of the text form.
    ///
    /// # Errors
    /// `ATL-UI-0004` when the panel is not docked and shown.
    pub fn maximise(&mut self, panel: &str) -> Result<()> {
        if !self.contains(panel) || !self.root.as_ref().is_some_and(|r| stack_has(r, panel)) {
            return Err(bad("the panel is not docked"));
        }
        self.activate_tab(panel)?;
        self.maximised = Some(panel.to_owned());
        Ok(())
    }

    /// Ends [`DockTree::maximise`].
    pub fn restore(&mut self) {
        self.maximised = None;
    }

    /// Takes a panel out wherever it is and restores the canonical form.
    fn detach(&mut self, id: &str) -> bool {
        self.maximised = None;
        self.closed.remove(id);
        let mut found = false;
        if let Some(root) = self.root.as_mut() {
            found = remove_from(root, id);
        }
        self.root = self.root.take().and_then(normalize);
        for window in &mut self.floating {
            if take_tab(&mut window.stack, id) {
                found = true;
            }
        }
        self.floating.retain(|w| !w.stack.tabs.is_empty());
        self.settle();
        found
    }

    /// Docks a panel against a target (opening it if it was not in the layout). A floating
    /// window can only receive tabs (`Center`).
    ///
    /// # Errors
    /// `ATL-UI-0004` when the id is not a token, the target is the panel itself or does not
    /// exist, or a side is asked of a floating window; the layout is unchanged.
    pub fn dock(&mut self, panel: &str, target: DockTarget<'_>, side: DockSide) -> Result<()> {
        if !valid_id(panel) {
            return Err(bad("a panel id is empty or holds a space"));
        }
        if let DockTarget::Panel(t) = target {
            if t == panel {
                return Err(bad("a panel cannot be docked against itself"));
            }
            if !self.contains(t) {
                return Err(bad("the dock target is not in the layout"));
            }
        }
        let mut next = self.clone();
        next.detach(panel);
        next.place(panel, target, side)?;
        *self = next;
        Ok(())
    }

    fn place(&mut self, panel: &str, target: DockTarget<'_>, side: DockSide) -> Result<()> {
        let stack = || {
            DockNode::Stack(TabStack {
                tabs: vec![panel.to_string()],
                active: 0,
            })
        };
        let (axis, before) = match side {
            DockSide::Left => (Axis::Row, true),
            DockSide::Top => (Axis::Column, true),
            DockSide::Bottom => (Axis::Column, false),
            DockSide::Right | DockSide::Center => (Axis::Row, false),
        };
        match target {
            DockTarget::Panel(t) if side == DockSide::Center => {
                let found = self
                    .root
                    .as_mut()
                    .and_then(|r| find_stack(r, t))
                    .or_else(|| {
                        self.floating.iter_mut().find_map(|w| {
                            w.stack.tabs.iter().any(|x| x == t).then_some(&mut w.stack)
                        })
                    });
                let found = found.ok_or_else(|| bad("the dock target is not in the layout"))?;
                found.tabs.push(panel.to_string());
                found.active = found.tabs.len() - 1;
            }
            DockTarget::Panel(t) => {
                let root = self.root.as_mut().filter(|r| stack_has(r, t));
                let root = root.ok_or_else(|| bad("a floating window cannot be split"))?;
                split_at(root, t, panel, axis, before);
            }
            DockTarget::Root => match self.root.take() {
                None => self.root = Some(stack()),
                Some(mut root) if side == DockSide::Center && self.shows(&root) => {
                    let mut ids = Vec::new();
                    ids_of(&root, &mut ids);
                    let shown = ids.into_iter().find(|id| !self.is_hidden(id));
                    let shown = shown.map(str::to_owned);
                    if let Some(first) = shown.and_then(|id| find_stack(&mut root, &id)) {
                        first.tabs.push(panel.to_string());
                        first.active = first.tabs.len() - 1;
                    }
                    self.root = Some(root);
                }
                Some(DockNode::Split {
                    axis: own,
                    mut weights,
                    mut children,
                }) if own == axis => {
                    let mean = weights.iter().sum::<f32>() / weights.len() as f32;
                    let at = if before { 0 } else { children.len() };
                    weights.insert(at, mean);
                    children.insert(at, stack());
                    self.root = Some(DockNode::Split {
                        axis: own,
                        weights,
                        children,
                    });
                }
                Some(root) => {
                    let children = if before {
                        vec![stack(), root]
                    } else {
                        vec![root, stack()]
                    };
                    self.root = Some(DockNode::Split {
                        axis,
                        weights: vec![1.0, 1.0],
                        children,
                    });
                }
            },
        }
        Ok(())
    }

    /// Moves a panel into a window of its own (a panel that is alone in its window stays).
    ///
    /// # Errors
    /// `ATL-UI-0004` when the panel is not in the layout.
    pub fn float(&mut self, panel: &str) -> Result<()> {
        if !self.contains(panel) {
            return Err(bad("the panel is not in the layout"));
        }
        if self.floating.iter().any(|w| w.stack.tabs == [panel]) {
            return Ok(());
        }
        self.detach(panel);
        self.floating.push(FloatingWindow {
            rect: [0.0; 4],
            stack: TabStack {
                tabs: vec![panel.to_string()],
                active: 0,
            },
        });
        Ok(())
    }

    /// Sets the rectangle of the floating window that holds the panel.
    ///
    /// # Errors
    /// `ATL-UI-0004` when the panel is not floating or a number is not finite.
    pub fn set_float_rect(&mut self, panel: &str, rect: [f32; 4]) -> Result<()> {
        if !rect.iter().all(|v| v.is_finite()) {
            return Err(bad("a window rectangle holds a number that is not finite"));
        }
        let window = self
            .floating
            .iter_mut()
            .find(|w| w.stack.tabs.iter().any(|t| t == panel))
            .ok_or_else(|| bad("the panel is not in a floating window"))?;
        window.rect = rect;
        Ok(())
    }

    /// Removes a panel and its place from the layout ([`DockTree::hide`] keeps the place);
    /// emptied stacks and splits collapse.
    ///
    /// # Errors
    /// `ATL-UI-0004` when the panel is not in the layout.
    pub fn close(&mut self, panel: &str) -> Result<()> {
        if self.detach(panel) {
            Ok(())
        } else {
            Err(bad("the panel is not in the layout"))
        }
    }

    /// Moves a panel into the stack that holds `to`, at tab position `index` (counted without
    /// the panel, clamped), and makes it the active tab.
    ///
    /// # Errors
    /// `ATL-UI-0004` when a panel is not in the layout or both are the same.
    pub fn move_tab(&mut self, panel: &str, to: &str, index: usize) -> Result<()> {
        if panel == to || !self.contains(panel) || !self.contains(to) {
            return Err(bad("both panels must be in the layout and different"));
        }
        let mut next = self.clone();
        next.detach(panel);
        let stack = next
            .root
            .as_mut()
            .and_then(|r| find_stack(r, to))
            .or_else(|| {
                next.floating
                    .iter_mut()
                    .find_map(|w| w.stack.tabs.iter().any(|x| x == to).then_some(&mut w.stack))
            })
            .ok_or_else(|| bad("the target is not in the layout"))?;
        let at = index.min(stack.tabs.len());
        stack.tabs.insert(at, panel.to_string());
        stack.active = at;
        *self = next;
        Ok(())
    }

    /// Makes a panel the active tab of its stack; a panel behind the maximised one comes to the
    /// front (as a tab of the same stack it takes its place, else the layout is restored).
    ///
    /// # Errors
    /// `ATL-UI-0004` when the panel is not shown.
    pub fn activate_tab(&mut self, panel: &str) -> Result<()> {
        if !self.contains(panel) {
            return Err(bad("the panel is not in the layout"));
        }
        let maximised = self.maximised.take();
        let stack = self
            .root
            .as_mut()
            .and_then(|r| find_stack(r, panel))
            .or_else(|| {
                self.floating.iter_mut().find_map(|w| {
                    w.stack
                        .tabs
                        .iter()
                        .any(|x| x == panel)
                        .then_some(&mut w.stack)
                })
            })
            .ok_or_else(|| bad("the panel is not in the layout"))?;
        stack.active = stack.tabs.iter().position(|t| t == panel).unwrap_or(0);
        let beside = maximised.is_some_and(|m| stack.tabs.contains(&m));
        self.maximised = beside.then(|| panel.to_owned());
        Ok(())
    }

    /// Sets the weights of the split at `path` (child indices from the root; empty is the root).
    ///
    /// # Errors
    /// `ATL-UI-0004` when the path is not a split, the count differs from its children, or a
    /// weight is negative or not a number or all are zero.
    pub fn set_weights(&mut self, path: &[usize], weights: &[f32]) -> Result<()> {
        let mut node = self.root.as_mut();
        for step in path {
            node = match node {
                Some(DockNode::Split { children, .. }) => children.get_mut(*step),
                _ => None,
            };
        }
        let Some(DockNode::Split {
            weights: own,
            children,
            ..
        }) = node
        else {
            return Err(bad("there is no split at that path"));
        };
        let ok = weights.len() == children.len()
            && weights.iter().all(|w| w.is_finite() && *w >= 0.0)
            && weights.iter().sum::<f32>() > 0.0;
        if !ok {
            return Err(bad("the weights do not fit the split"));
        }
        own.copy_from_slice(weights);
        Ok(())
    }

    /// Checks the canonical form.
    ///
    /// # Errors
    /// `ATL-UI-0004` naming the first rule that does not hold.
    pub fn validate(&self) -> Result<()> {
        fn check(node: &DockNode, parent: Option<Axis>, depth: usize) -> Result<()> {
            if depth > MAX_DEPTH {
                return Err(bad("the dock tree is nested too deep"));
            }
            match node {
                DockNode::Stack(s) => check_stack(s),
                DockNode::Split {
                    axis,
                    weights,
                    children,
                } => {
                    if children.len() < 2 || weights.len() != children.len() {
                        return Err(bad("a split needs two children and one weight each"));
                    }
                    if parent == Some(*axis) {
                        return Err(bad("a split sits directly in a split of the same axis"));
                    }
                    let sum: f32 = weights.iter().sum();
                    if weights.iter().any(|w| !w.is_finite() || *w < 0.0) || sum <= 0.0 {
                        return Err(bad("a split weight is negative, not a number or all zero"));
                    }
                    children
                        .iter()
                        .try_for_each(|c| check(c, Some(*axis), depth + 1))
                }
            }
        }
        fn check_stack(s: &TabStack) -> Result<()> {
            if s.tabs.is_empty() || s.active >= s.tabs.len() {
                return Err(bad("a stack is empty or its active tab does not exist"));
            }
            if !s.tabs.iter().all(|t| valid_id(t)) {
                return Err(bad("a panel id is empty or holds a space"));
            }
            Ok(())
        }
        if let Some(root) = &self.root {
            check(root, None, 0)?;
        }
        for window in &self.floating {
            check_stack(&window.stack)?;
            if !window.rect.iter().all(|v| v.is_finite()) {
                return Err(bad("a window rectangle holds a number that is not finite"));
            }
        }
        if let Some(root) = &self.root {
            self.check_hidden(root)?;
        }
        let panels = self.all_panels();
        if let Some(stray) = self.closed.iter().find(|c| !panels.contains(&c.as_str())) {
            return Err(bad(&format!("the closed panel {stray} has no place")));
        }
        let mut sorted = panels.clone();
        sorted.sort_unstable();
        sorted.dedup();
        if sorted.len() != panels.len() {
            return Err(bad("a panel is in the layout twice"));
        }
        Ok(())
    }

    /// Checks that a stack that shows a tab shows its active one.
    fn check_hidden(&self, node: &DockNode) -> Result<()> {
        match node {
            DockNode::Split { children, .. } => {
                children.iter().try_for_each(|c| self.check_hidden(c))
            }
            DockNode::Stack(s) => {
                let front = s.tabs.get(s.active).is_some_and(|t| !self.is_hidden(t));
                if self.shows(node) && !front {
                    return Err(bad("the active tab of a stack is closed"));
                }
                Ok(())
            }
        }
    }
}
