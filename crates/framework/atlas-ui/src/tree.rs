//! The tree: a generational arena owned by one surface, stored in columns.
//!
//! A [`UiNode`] is an index plus the generation of its slot; removing a node bumps the
//! generation, so a handle kept past the removal (or past the reuse of the slot) is rejected
//! instead of reaching another node. The arena is the crate's own and not
//! `atlas_handles::HandleTable`: the nodes live in parallel columns indexed by slot (a pass
//! touches only its columns), and the intrusive child lists need the raw slot index; a table of
//! `T` values would force one struct per node and a second index on top of it.

use std::collections::HashMap; // api-style: allow(hash) key lookups and an order-free retain, never iterated for output with a keyed hasher without a seed
use std::fmt;

use atlas_ui_style::component::{StateFlags, StyleValues};
use atlas_ui_style::Component;

use crate::dirty::Dirty;
use crate::key::{KeyBuild, LocalKey, WidgetKey};
use crate::kind::NodeKind;
use crate::layout::columns::LayoutColumns;
use crate::state::{StateStore, ViewState};
use crate::style::{StyleContext, StyleOverrides, Variant};

/// "No node" in the index columns.
pub(crate) const NONE: u32 = u32::MAX; // fixed: the sentinel index of "no node"

/// A handle to a node: slot index and generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UiNode {
    pub(crate) index: u32,
    pub(crate) generation: u32,
}

impl UiNode {
    /// The slot index.
    #[must_use]
    pub fn index(self) -> u32 {
        self.index
    }

    /// The generation of the slot when the handle was made.
    #[must_use]
    pub fn generation(self) -> u32 {
        self.generation
    }
}

/// The handle names a node that was removed (or whose slot was reused).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaleNode;

impl fmt::Display for StaleNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the node was removed")
    }
}

impl std::error::Error for StaleNode {}

/// The children of a node in display order.
pub struct Children<'a> {
    tree: &'a UiTree,
    next: u32,
}

impl Iterator for Children<'_> {
    type Item = UiNode;

    fn next(&mut self) -> Option<UiNode> {
        if self.next == NONE {
            return None;
        }
        let node = self.tree.handle(self.next);
        self.next = self.tree.next[self.next as usize];
        Some(node)
    }
}

/// The user interface tree of one surface.
#[derive(Debug)]
pub struct UiTree {
    // Arena.
    pub(crate) generation: Vec<u32>,
    pub(crate) live: Vec<bool>,
    pub(crate) free: Vec<u32>,
    pub(crate) live_count: usize,
    // Structure: parent and intrusive child list (O(1) move).
    pub(crate) parent: Vec<u32>,
    pub(crate) first_child: Vec<u32>,
    pub(crate) last_child: Vec<u32>,
    pub(crate) next: Vec<u32>,
    pub(crate) prev: Vec<u32>,
    // Identity and declared data.
    pub(crate) key: Vec<WidgetKey>,
    pub(crate) local: Vec<LocalKey>,
    pub(crate) kind: Vec<NodeKind>,
    pub(crate) text: Vec<String>,
    pub(crate) persistent: Vec<bool>,
    pub(crate) see_through: Vec<bool>,
    pub(crate) seen: Vec<u64>,
    // Style input.
    pub(crate) component: Vec<Component>,
    pub(crate) variant: Vec<Option<Variant>>,
    pub(crate) overrides: Vec<Option<StyleOverrides>>,
    pub(crate) flags: Vec<StateFlags>,
    pub(crate) visible: Vec<bool>,
    // Resolved style.
    pub(crate) style: Vec<Option<StyleValues>>,
    pub(crate) style_version: Vec<u64>,
    // Invalidation.
    pub(crate) dirty: Vec<Dirty>,
    // Layout input, result and engine.
    pub(crate) lay: LayoutColumns,
    // Surface state.
    pub(crate) root: u32,
    pub(crate) index: HashMap<WidgetKey, u32, KeyBuild>,
    pub(crate) store: StateStore,
    pub(crate) frame: u64,
    /// The reconcile steps so far: what a step declared has its number in `seen`.
    pub(crate) stamp: u64,
    pub(crate) ctx: StyleContext,
    pub(crate) last_pass_version: u64,
    pub(crate) scratch_nodes: Vec<u32>,
    pub(crate) scratch_keys: Vec<u64>,
    pub(crate) scratch_order: Vec<u32>,
    /// The keys of the anchored nodes of the declaration being reconciled, sorted.
    pub(crate) anchors: Vec<WidgetKey>,
    /// The nodes whose style was resolved or whose layout style was set since the last
    /// [`UiTree::take_touched`], while a host tracks them.
    pub(crate) touched: Option<Vec<UiNode>>,
}

impl Default for UiTree {
    fn default() -> Self {
        Self::new()
    }
}

impl UiTree {
    /// An empty tree with the dark theme at compact density.
    #[must_use]
    pub fn new() -> Self {
        Self {
            generation: Vec::new(),
            live: Vec::new(),
            free: Vec::new(),
            live_count: 0,
            parent: Vec::new(),
            first_child: Vec::new(),
            last_child: Vec::new(),
            next: Vec::new(),
            prev: Vec::new(),
            key: Vec::new(),
            local: Vec::new(),
            kind: Vec::new(),
            text: Vec::new(),
            persistent: Vec::new(),
            see_through: Vec::new(),
            seen: Vec::new(),
            component: Vec::new(),
            variant: Vec::new(),
            overrides: Vec::new(),
            flags: Vec::new(),
            visible: Vec::new(),
            style: Vec::new(),
            style_version: Vec::new(),
            dirty: Vec::new(),
            lay: LayoutColumns::new(),
            root: NONE,
            index: HashMap::default(),
            store: StateStore::new(),
            frame: 0,
            stamp: 0,
            ctx: StyleContext::new(),
            last_pass_version: 0,
            scratch_nodes: Vec::new(),
            scratch_keys: Vec::new(),
            scratch_order: Vec::new(),
            anchors: Vec::new(),
            touched: None,
        }
    }

    // ---- arena -------------------------------------------------------------------------------

    /// The slot of a live handle.
    pub(crate) fn slot(&self, node: UiNode) -> Result<usize, StaleNode> {
        let i = node.index as usize;
        match (self.live.get(i), self.generation.get(i)) {
            (Some(true), Some(g)) if *g == node.generation => Ok(i),
            _ => Err(StaleNode),
        }
    }

    pub(crate) fn handle(&self, i: u32) -> UiNode {
        UiNode {
            index: i,
            generation: self.generation[i as usize],
        }
    }

    /// A free slot, from the free list or a new one, with its columns reset to a blank node.
    pub(crate) fn alloc(&mut self) -> usize {
        let i = if let Some(i) = self.free.pop() {
            i as usize
        } else {
            self.generation.push(0);
            self.live.push(false);
            self.parent.push(NONE);
            self.first_child.push(NONE);
            self.last_child.push(NONE);
            self.next.push(NONE);
            self.prev.push(NONE);
            self.key
                .push(WidgetKey::root(LocalKey::from_id(0), NodeKind::Panel));
            self.local.push(LocalKey::from_id(0));
            self.kind.push(NodeKind::Panel);
            self.text.push(String::new());
            self.persistent.push(false);
            self.see_through.push(false);
            self.seen.push(0);
            self.component.push(Component::Panel);
            self.variant.push(None);
            self.overrides.push(None);
            self.flags.push(StateFlags::NONE);
            self.visible.push(true);
            self.style.push(None);
            self.style_version.push(0);
            self.dirty.push(Dirty::NONE);
            self.lay.push();
            self.generation.len() - 1
        };
        self.live[i] = true;
        self.live_count += 1;
        self.parent[i] = NONE;
        self.first_child[i] = NONE;
        self.last_child[i] = NONE;
        self.next[i] = NONE;
        self.prev[i] = NONE;
        self.flags[i] = StateFlags::NONE;
        self.visible[i] = true;
        self.style[i] = None;
        self.style_version[i] = 0;
        self.dirty[i] = Dirty::NONE;
        self.lay.reset(i);
        i
    }

    /// Frees a slot: the generation grows, so every handle to it becomes stale.
    pub(crate) fn release(&mut self, i: usize) {
        self.live[i] = false;
        // A free slot keeps no memory: the longest text of each slot would stay for good.
        self.text[i] = String::new();
        self.generation[i] = self.generation[i].wrapping_add(1);
        self.live_count -= 1;
        self.free.push(i as u32);
        self.lay.removed.push(i as u32);
    }

    // ---- invalidation ------------------------------------------------------------------------

    /// Sets `bits` on the node and the `CHILDREN` summary on its ancestors, nothing else. The
    /// climb stops at the first ancestor that already has the summary: its own ancestors have it
    /// too, because the summary is only ever cleared for the whole tree at once.
    pub(crate) fn mark(&mut self, i: usize, bits: Dirty) {
        self.dirty[i] = self.dirty[i].with(bits);
        let mut p = self.parent[i];
        while p != NONE && !self.dirty[p as usize].contains(Dirty::CHILDREN) {
            self.dirty[p as usize] = self.dirty[p as usize].with(Dirty::CHILDREN);
            p = self.parent[p as usize];
        }
    }

    /// Marks a node for repainting: a paint hook whose answer for it changed (a text field's
    /// run) calls this.
    ///
    /// # Errors
    /// The handle is stale.
    pub fn mark_paint(&mut self, node: UiNode) -> Result<(), StaleNode> {
        let i = self.slot(node)?;
        self.mark(i, Dirty::PAINT);
        Ok(())
    }

    /// Starts (`true`) or stops keeping the list of nodes whose style was resolved or whose
    /// layout style was set, for a host that keeps data derived from them (the text style and
    /// padding of a text node) and wants to visit only what changed. Off by default: nothing is
    /// kept.
    pub fn track_touched(&mut self, on: bool) {
        self.touched = on.then(Vec::new);
    }

    /// Moves the nodes touched since the last call into `out` (emptied first). A node may be
    /// listed more than once, and a handle may be stale by now (the node was removed).
    pub fn take_touched(&mut self, out: &mut Vec<UiNode>) {
        out.clear();
        if let Some(touched) = self.touched.as_mut() {
            std::mem::swap(touched, out);
        }
    }

    /// Lists slot `i` as touched when a host tracks it.
    pub(crate) fn touch(&mut self, i: usize) {
        if let Some(touched) = self.touched.as_mut() {
            touched.push(UiNode {
                index: i as u32,
                generation: self.generation[i],
            });
        }
    }

    /// The invalidation bits of a node, `None` for a stale handle.
    #[must_use]
    pub fn dirty(&self, node: UiNode) -> Option<Dirty> {
        self.slot(node).ok().map(|i| self.dirty[i])
    }

    /// Clears every bit of every node (the end of a frame).
    pub fn clear_dirty_all(&mut self) {
        self.dirty.fill(Dirty::NONE);
    }

    /// Clears these bits on one node. The `CHILDREN` summary is not cleared this way: an
    /// ancestor must keep it while any descendant is marked.
    ///
    /// # Errors
    /// The handle is stale.
    pub fn clear_dirty(&mut self, node: UiNode, bits: Dirty) -> Result<(), StaleNode> {
        let i = self.slot(node)?;
        self.dirty[i] = self.dirty[i].without(bits.own());
        Ok(())
    }

    // ---- read access -------------------------------------------------------------------------

    /// The root node, if a tree was declared.
    #[must_use]
    pub fn root(&self) -> Option<UiNode> {
        (self.root != NONE).then(|| self.handle(self.root))
    }

    /// The number of live nodes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.live_count
    }

    /// True when the tree has no node.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.live_count == 0
    }

    /// True when the handle names a live node.
    #[must_use]
    pub fn contains(&self, node: UiNode) -> bool {
        self.slot(node).is_ok()
    }

    /// The kind of a node.
    #[must_use]
    pub fn kind(&self, node: UiNode) -> Option<NodeKind> {
        self.slot(node).ok().map(|i| self.kind[i])
    }

    /// Whether a node is a window onto what the host draws below the interface
    /// ([`crate::Decl::see_through`]).
    #[must_use]
    pub fn is_see_through(&self, node: UiNode) -> Option<bool> {
        self.slot(node).ok().map(|i| self.see_through[i])
    }

    /// The style component of a node.
    #[must_use]
    pub fn component(&self, node: UiNode) -> Option<Component> {
        self.slot(node).ok().map(|i| self.component[i])
    }

    /// The text of a node.
    #[must_use]
    pub fn text(&self, node: UiNode) -> Option<&str> {
        self.slot(node).ok().map(|i| self.text[i].as_str())
    }

    /// The widget key of a node.
    #[must_use]
    pub fn key(&self, node: UiNode) -> Option<WidgetKey> {
        self.slot(node).ok().map(|i| self.key[i])
    }

    /// The key a node was declared with among its siblings.
    #[must_use]
    pub fn local_key(&self, node: UiNode) -> Option<LocalKey> {
        self.slot(node).ok().map(|i| self.local[i])
    }

    /// The parent of a node, `None` for the root and for a stale handle.
    #[must_use]
    pub fn parent(&self, node: UiNode) -> Option<UiNode> {
        let i = self.slot(node).ok()?;
        (self.parent[i] != NONE).then(|| self.handle(self.parent[i]))
    }

    /// The children of a node in display order (empty for a stale handle).
    #[must_use]
    pub fn children(&self, node: UiNode) -> Children<'_> {
        let next = self.slot(node).map_or(NONE, |i| self.first_child[i]);
        Children { tree: self, next }
    }

    /// The live node with this widget key.
    #[must_use]
    pub fn find(&self, key: WidgetKey) -> Option<UiNode> {
        self.index.get(&key).map(|i| self.handle(*i))
    }

    // ---- view state --------------------------------------------------------------------------

    /// The view state of a live node, created on first use.
    pub fn view_state(&mut self, node: UiNode) -> Option<&mut ViewState> {
        let i = self.slot(node).ok()?;
        Some(self.store.get_or_create(self.key[i], self.persistent[i]))
    }

    /// The view state kept under a key, also while its node is gone and inside the grace period.
    #[must_use]
    pub fn view_state_by_key(&self, key: WidgetKey) -> Option<&ViewState> {
        self.store.peek(key)
    }

    /// How many view states are kept (live nodes, the grace period and persistent ones).
    #[must_use]
    pub fn view_state_len(&self) -> usize {
        self.store.len()
    }

    /// How many frames view state outlives its node (default 8).
    pub fn set_grace_frames(&mut self, frames: u32) {
        self.store.set_grace(frames);
    }

    /// The number of successful reconcile steps so far.
    #[must_use]
    pub fn frame(&self) -> u64 {
        self.frame
    }

    // ---- tests -------------------------------------------------------------------------------

    /// The size of the key index (tests check it against the live nodes).
    #[cfg(test)]
    pub(crate) fn indexed_keys(&self) -> usize {
        self.index.len()
    }

    /// How many slots the arena ever allocated.
    #[cfg(test)]
    pub(crate) fn slot_count(&self) -> usize {
        self.generation.len()
    }

    /// Every capacity that can grow after the tree is built: while it does not change, nothing
    /// allocated.
    #[cfg(test)]
    pub(crate) fn capacity_signature(&self) -> Vec<usize> {
        vec![
            self.generation.capacity(),
            self.free.capacity(),
            self.parent.capacity(),
            self.key.capacity(),
            self.text.capacity(),
            self.text.iter().map(String::capacity).sum(),
            self.style.capacity(),
            self.dirty.capacity(),
            self.index.capacity(),
            self.store.capacity(),
            self.scratch_nodes.capacity(),
            self.scratch_keys.capacity(),
            self.scratch_order.capacity(),
            self.style_capacity(),
        ]
    }
}
