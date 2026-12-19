//! Focus: one focused node per surface, focus scopes, the tab order and spatial navigation.
//!
//! The focused node is kept by [`WidgetKey`], so it survives a reconcile that keeps the node;
//! when the node goes (or is hidden, disabled, or stops taking focus) [`InputRouter::after_reconcile`]
//! moves focus to the fallback of the active scope and reports it. A scope is a subtree that
//! traps `Tab`: it remembers the focus it replaced (none included) and gives it back when it
//! closes. A node the host focused by a call (a rename field) that goes gives the focus back too.
//!
//! The ring shows after keyboard input and not after a pointer press: the router keeps the
//! `visible` bit and sets the `FOCUSED` flag when it is true, and always on a text input.

use atlas_core::{err, Result};
use atlas_ui_style::component::StateFlags;

use crate::errors::FOCUS_TARGET_MISSING;
use crate::input::event::{Action, FocusReason};
use crate::input::props::is_focusable;
use crate::input::router::{InputRouter, NavDir};
use crate::key::WidgetKey;
use crate::kind::NodeKind;
use crate::tree::{UiTree, NONE};

/// An open focus scope.
#[derive(Clone, Copy, Debug)]
pub(super) struct Scope {
    key: WidgetKey,
    restore: Option<WidgetKey>,
    fallback: Option<WidgetKey>,
}

/// The focus state of a surface.
#[derive(Debug)]
pub(super) struct FocusState {
    pub(super) focused: Option<WidgetKey>,
    pub(super) visible: bool,
    scopes: Vec<Scope>,
    root_fallback: Option<WidgetKey>,
    /// The node the host gave the focus with [`InputRouter::focus`], and what had it before; gone
    /// once the focus moves in another way.
    called: Option<(WidgetKey, Option<WidgetKey>)>,
}

impl Default for FocusState {
    fn default() -> Self {
        Self {
            focused: None,
            visible: true,
            scopes: Vec::new(),
            root_fallback: None,
            called: None,
        }
    }
}

fn missing(key: WidgetKey) -> atlas_core::AtlasError {
    err!(FOCUS_TARGET_MISSING, key = format!("0x{:x}", key.raw()))
}

/// Visits a node and its usable descendants in document order; a hidden or disabled node hides
/// its subtree.
fn walk(tree: &UiTree, start: usize, mut visit: impl FnMut(usize)) {
    let usable = |n: u32| {
        n != NONE
            && tree.visible[n as usize]
            && !tree.flags[n as usize].contains(StateFlags::DISABLED)
    };
    let first_usable = |mut c: u32| {
        while c != NONE && !usable(c) {
            c = tree.next[c as usize];
        }
        c
    };
    if !usable(start as u32) {
        return;
    }
    let mut n = start;
    loop {
        visit(n);
        let child = first_usable(tree.first_child[n]);
        if child != NONE {
            n = child as usize;
            continue;
        }
        loop {
            if n == start {
                return;
            }
            let sibling = first_usable(tree.next[n]);
            if sibling != NONE {
                n = sibling as usize;
                break;
            }
            n = tree.parent[n] as usize;
        }
    }
}

impl InputRouter {
    /// The focused node.
    #[must_use]
    pub fn focused(&self) -> Option<WidgetKey> {
        self.focus.focused
    }

    /// Whether the focus ring shows (keyboard focus) or not (pointer focus).
    #[must_use]
    pub fn focus_visible(&self) -> bool {
        self.focus.visible
    }

    /// The innermost open focus scope.
    #[must_use]
    pub fn active_scope(&self) -> Option<WidgetKey> {
        self.focus.scopes.last().map(|s| s.key)
    }

    /// The nodes of the open scopes, the innermost first.
    pub(super) fn open_scopes(&self) -> impl Iterator<Item = WidgetKey> + '_ {
        self.focus.scopes.iter().rev().map(|s| s.key)
    }

    /// The node that takes focus when the focused one goes and no scope is open.
    pub fn set_root_fallback(&mut self, key: Option<WidgetKey>) {
        self.focus.root_fallback = key;
    }

    /// The slot where the active scope starts: its node, or the root.
    fn scope_slot(&self, tree: &UiTree) -> Option<usize> {
        match self.focus.scopes.last() {
            Some(s) => tree.index.get(&s.key).map(|i| *i as usize),
            None => (tree.root != NONE).then_some(tree.root as usize),
        }
    }

    /// The nodes of the active scope that take focus, in document order, with their tab index.
    fn focusables(&self, tree: &UiTree, with_negative: bool) -> Vec<(usize, i32)> {
        let mut found = Vec::new();
        let Some(start) = self.scope_slot(tree) else {
            return found;
        };
        walk(tree, start, |n| {
            let props = self.props.get(&tree.key[n]);
            if is_focusable(tree.kind[n], props) {
                let tab = props.and_then(|p| p.tab_index).unwrap_or(0);
                if tab >= 0 || with_negative {
                    found.push((n, tab));
                }
            }
        });
        found
    }

    /// The `Tab` order of the active scope: positive tab indexes first in ascending order, then
    /// the rest in document order; negative tab indexes are left out.
    #[must_use]
    pub fn tab_order(&self, tree: &UiTree) -> Vec<WidgetKey> {
        let mut nodes: Vec<(bool, i32, usize, usize)> = self
            .focusables(tree, false)
            .into_iter()
            .enumerate()
            .map(|(doc, (n, tab))| (tab <= 0, tab.max(0), doc, n))
            .collect();
        nodes.sort_unstable();
        nodes.into_iter().map(|(_, _, _, n)| tree.key[n]).collect()
    }

    /// Whether a node takes focus by its kind and properties (not whether it can now).
    pub(super) fn is_focusable_key(&self, tree: &UiTree, key: WidgetKey) -> bool {
        tree.index
            .get(&key)
            .is_some_and(|i| is_focusable(tree.kind[*i as usize], self.props.get(&key)))
    }

    /// Whether the node can take focus now: it takes focus, it and its ancestors are shown and
    /// enabled, and it lies inside the active scope.
    pub(super) fn can_focus(&self, tree: &UiTree, key: WidgetKey) -> bool {
        let Some(mut n) = tree.index.get(&key).map(|i| *i as usize) else {
            return false;
        };
        if !is_focusable(tree.kind[n], self.props.get(&key)) {
            return false;
        }
        let Some(scope) = self.scope_slot(tree) else {
            return false;
        };
        let mut in_scope = n == scope;
        loop {
            if !tree.visible[n] || tree.flags[n].contains(StateFlags::DISABLED) {
                return false;
            }
            if tree.parent[n] == NONE {
                return in_scope;
            }
            n = tree.parent[n] as usize;
            in_scope |= n == scope;
        }
    }

    fn sync_focus_flag(&self, tree: &mut UiTree) {
        if let Some(f) = self.focus.focused {
            let ring = self.focus.visible
                || tree.find(f).and_then(|n| tree.kind(n)) == Some(NodeKind::TextInput);
            Self::set_flag(tree, f, StateFlags::FOCUSED, ring);
        }
    }

    /// Moves focus (no check: callers check) and reports it when the node changed.
    pub(super) fn set_focus(
        &mut self,
        tree: &mut UiTree,
        to: Option<WidgetKey>,
        visible: bool,
        reason: FocusReason,
        out: &mut Vec<Action>,
    ) {
        let from = self.focus.focused;
        let was_visible = self.focus.visible;
        self.focus.visible = visible;
        if from == to {
            if was_visible != visible {
                self.sync_focus_flag(tree);
            }
            return;
        }
        self.focus.called = match (reason, to) {
            (FocusReason::Program, Some(k)) => Some((k, from)),
            _ => None,
        };
        if let Some(f) = from {
            Self::set_flag(tree, f, StateFlags::FOCUSED, false);
        }
        self.focus.focused = to;
        self.sync_focus_flag(tree);
        out.push(Action::FocusChanged {
            from,
            to,
            visible,
            reason,
        });
    }

    /// Focuses a node by key. `Ok(false)` when it exists but cannot take focus now (hidden,
    /// disabled, not focusable, or outside the active scope).
    ///
    /// # Errors
    /// `ATL-UI-0006` when the node does not exist.
    pub fn focus(
        &mut self,
        tree: &mut UiTree,
        key: WidgetKey,
        out: &mut Vec<Action>,
    ) -> Result<bool> {
        if tree.find(key).is_none() {
            return Err(missing(key));
        }
        if !self.can_focus(tree, key) {
            return Ok(false);
        }
        self.set_focus(
            tree,
            Some(key),
            self.focus.visible,
            FocusReason::Program,
            out,
        );
        Ok(true)
    }

    /// Moves focus to a node as a key or controller move does: the ring shows, and the change
    /// is reported with the reason `Keyboard`. `Ok(false)` when it exists but cannot take focus
    /// now (as [`InputRouter::focus`]).
    ///
    /// # Errors
    /// `ATL-UI-0006` when the node does not exist.
    pub fn move_focus(
        &mut self,
        tree: &mut UiTree,
        key: WidgetKey,
        out: &mut Vec<Action>,
    ) -> Result<bool> {
        if tree.find(key).is_none() {
            return Err(missing(key));
        }
        if !self.can_focus(tree, key) {
            return Ok(false);
        }
        self.set_focus(tree, Some(key), true, FocusReason::Keyboard, out);
        Ok(true)
    }

    /// Removes focus.
    pub fn blur(&mut self, tree: &mut UiTree, out: &mut Vec<Action>) {
        self.set_focus(tree, None, self.focus.visible, FocusReason::Program, out);
    }

    /// Where focus goes when the focused node goes: the fallback of the active scope (or the
    /// root fallback), else the first node of the tab order.
    fn fallback_target(&self, tree: &UiTree) -> Option<WidgetKey> {
        let declared = match self.focus.scopes.last() {
            Some(s) => s.fallback,
            None => self.focus.root_fallback,
        };
        declared
            .filter(|k| self.can_focus(tree, *k))
            .or_else(|| self.tab_order(tree).first().copied())
    }

    /// Opens a focus scope on a node: `Tab` stays inside it, focus moves to `fallback` (or the
    /// first focusable node of the scope), and the focus it replaced comes back on
    /// [`InputRouter::pop_scope`].
    ///
    /// # Errors
    /// `ATL-UI-0006` when the scope node or the fallback does not exist; nothing changes.
    pub fn push_scope(
        &mut self,
        tree: &mut UiTree,
        scope: WidgetKey,
        fallback: Option<WidgetKey>,
        out: &mut Vec<Action>,
    ) -> Result<()> {
        for key in std::iter::once(scope).chain(fallback) {
            if tree.find(key).is_none() {
                return Err(missing(key));
            }
        }
        self.focus.scopes.push(Scope {
            key: scope,
            restore: self.focus.focused,
            fallback,
        });
        let target = fallback
            .filter(|k| self.can_focus(tree, *k))
            .or_else(|| self.tab_order(tree).first().copied());
        self.set_focus(tree, target, self.focus.visible, FocusReason::Scope, out);
        Ok(())
    }

    /// Closes the innermost scope and restores the focus it replaced: none when nothing had it,
    /// the fallback of the scope below when that node is gone. `false` when no scope is open.
    pub fn pop_scope(&mut self, tree: &mut UiTree, out: &mut Vec<Action>) -> bool {
        let Some(scope) = self.focus.scopes.pop() else {
            return false;
        };
        let target = scope.restore.and_then(|k| {
            let back = self.can_focus(tree, k).then_some(k);
            back.or_else(|| self.fallback_target(tree))
        });
        self.set_focus(tree, target, self.focus.visible, FocusReason::Scope, out);
        true
    }

    /// Brings the router in line with the tree after a reconcile: a captured or pressed node
    /// that is gone cancels its gesture, a scope that is gone closes, hover and focus flags are
    /// set again on the nodes that were kept, and focus that cannot stay moves back to what had
    /// it before [`InputRouter::focus`] gave it away, else to the fallback (reported as a
    /// `FocusChanged` with the reason `Lost`).
    pub fn after_reconcile(&mut self, tree: &mut UiTree, out: &mut Vec<Action>) {
        self.pointers_after_reconcile(tree, out);
        while self
            .focus
            .scopes
            .last()
            .is_some_and(|s| tree.find(s.key).is_none())
        {
            self.pop_scope(tree, out);
        }
        if let Some(f) = self.focus.focused {
            if self.can_focus(tree, f) {
                self.sync_focus_flag(tree);
            } else {
                let to = self
                    .focus
                    .called
                    .filter(|(k, _)| *k == f)
                    .and_then(|(_, before)| before)
                    .filter(|k| self.can_focus(tree, *k))
                    .or_else(|| self.fallback_target(tree));
                self.set_focus(tree, to, self.focus.visible, FocusReason::Lost, out);
            }
        }
    }

    /// The node `Tab` (or `Shift+Tab`) reaches from the focused one, wrapping around.
    pub(super) fn tab_target(&self, tree: &UiTree, backwards: bool) -> Option<WidgetKey> {
        let order = self.tab_order(tree);
        let here = self
            .focus
            .focused
            .and_then(|f| order.iter().position(|k| *k == f));
        let len = order.len();
        let at = match (here, backwards) {
            (None, false) => 0,
            (None, true) => len.checked_sub(1)?,
            (Some(i), false) => (i + 1) % len,
            (Some(i), true) => (i + len - 1) % len,
        };
        order.get(at).copied()
    }

    /// The focusable node nearest to `from` in a direction, by the rectangles as drawn: the
    /// centre of the candidate must lie ahead of the centre of `from`, and the nearest by the
    /// distance ahead plus twice the distance aside wins; a tie goes to the earlier node in
    /// document order.
    #[must_use]
    pub fn focus_direction(
        &self,
        tree: &UiTree,
        from: WidgetKey,
        dir: NavDir,
    ) -> Option<WidgetKey> {
        let centre = |n: usize| {
            tree.scrolled_rect(tree.handle(n as u32))
                .map(|r| [r.x + r.w / 2.0, r.y + r.h / 2.0])
        };
        let origin_slot = *tree.index.get(&from)? as usize;
        let origin = centre(origin_slot)?;
        let mut best: Option<(f32, usize)> = None;
        for (n, _) in self.focusables(tree, true) {
            if n == origin_slot {
                continue;
            }
            let Some(c) = centre(n) else { continue };
            let (dx, dy) = (c[0] - origin[0], c[1] - origin[1]);
            let (ahead, aside) = match dir {
                NavDir::Right => (dx, dy),
                NavDir::Left => (-dx, dy),
                NavDir::Down => (dy, dx),
                NavDir::Up => (-dy, dx),
            };
            if ahead <= 0.0 {
                continue;
            }
            let score = ahead * ahead + 4.0 * aside * aside;
            if best.is_none_or(|(s, _)| score < s) {
                best = Some((score, n));
            }
        }
        best.map(|(_, n)| tree.key[n])
    }
}
