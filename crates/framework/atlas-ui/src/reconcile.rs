//! The declare-and-reconcile step: a frame declares a tree and the runtime diffs it by key
//! against the retained one.
//!
//! Same key and kind keeps the node (and its state), a missing key removes it, a changed kind
//! replaces it, and a reorder is a move. An anchored node ([`Decl::anchored`]) is found wherever
//! it was and moved with everything under it. The whole declaration is checked first, so a
//! refused one (`ATL-UI-0003`, two siblings or two anchored nodes with one key) changes nothing,
//! not even the frame counter.

use atlas_core::{err, Result};

use crate::decl::Decl;
use crate::dirty::Dirty;
use crate::errors::DUPLICATE_KEY;
use crate::key::WidgetKey;
use crate::layout::LayoutStyle;
use crate::tree::{StaleNode, UiNode, UiTree, NONE};

/// What one reconcile step did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReconcileStats {
    /// Nodes created.
    pub created: u32,
    /// Nodes removed, with their descendants.
    pub removed: u32,
    /// Kept nodes that changed place among their siblings.
    pub moved: u32,
    /// Kept nodes whose declared text, component, variant or overrides changed.
    pub updated: u32,
}

impl UiTree {
    /// Makes the retained tree equal to the declared one, keeping what has the same key.
    ///
    /// # Errors
    /// `ATL-UI-0003` when two siblings (or two anchored nodes) of the declaration share a key;
    /// the tree is unchanged.
    pub fn reconcile(&mut self, declared: &Decl) -> Result<ReconcileStats> {
        self.validate(declared)?;
        self.advance_frame();
        self.stamp += 1;
        let mut stats = ReconcileStats::default();

        let key = WidgetKey::root(declared.local, declared.kind);
        if self.root != NONE && self.key[self.root as usize] != key {
            self.remove_subtree(self.root as usize, &mut stats);
        }
        if self.root == NONE {
            let i = self.create_node(key, declared);
            self.root = i as u32;
            self.seen[i] = self.stamp;
            self.mark(i, Dirty::OWN);
            stats.created += 1;
        } else {
            let root = self.root as usize;
            self.seen[root] = self.stamp;
            self.update_props(root, declared, &mut stats);
        }

        self.reconcile_under(self.root, declared, &mut stats);
        Ok(stats)
    }

    /// Counts a frame and drops the view state whose grace period ended. [`Self::reconcile`] does
    /// it; a frame that only reconciles parts does it once, whatever their number.
    pub fn advance_frame(&mut self) {
        self.frame += 1;
        self.store.sweep(self.frame);
    }

    /// Makes the node `key` and what is under it equal to `declared`, as [`Self::reconcile`]
    /// does for the whole tree, and leaves every other node alone; `None` when no node has that
    /// key. The node keeps its key and its place: the local key and the kind of `declared` are not
    /// read. An anchored node it declares moves here from wherever it was. It counts no frame
    /// ([`Self::advance_frame`]).
    ///
    /// # Errors
    /// `ATL-UI-0003` as for [`Self::reconcile`]; the tree is unchanged.
    pub fn reconcile_part(
        &mut self,
        key: WidgetKey,
        declared: &Decl,
    ) -> Result<Option<ReconcileStats>> {
        let Some(node) = self.index.get(&key).copied() else {
            return Ok(None);
        };
        self.validate(declared)?;
        self.stamp += 1;
        let mut stats = ReconcileStats::default();
        self.update_props(node as usize, declared, &mut stats);
        self.reconcile_under(node, declared, &mut stats);
        Ok(Some(stats))
    }

    /// Makes everything under `node` equal to what is under `declared`.
    fn reconcile_under(&mut self, node: u32, declared: &Decl, stats: &mut ReconcileStats) {
        let mut order = std::mem::take(&mut self.scratch_order);
        let mut stack = vec![(declared, node)];
        while let Some((decl, node)) = stack.pop() {
            self.reconcile_children(node as usize, decl, &mut order, &mut stack, stats);
        }
        self.scratch_order = order;
    }

    /// Refuses a declaration in which two siblings share a local key or two anchored nodes share
    /// a key; keeps the keys of the anchored ones.
    fn validate(&mut self, declared: &Decl) -> Result<()> {
        let mut anchors = std::mem::take(&mut self.anchors);
        anchors.clear();
        let mut keys = std::mem::take(&mut self.scratch_keys);
        let mut stack = vec![declared];
        let mut outcome = Ok(());
        while let Some(decl) = stack.pop() {
            if decl.anchored {
                anchors.push(WidgetKey::anchored(decl.local, decl.kind));
            }
            if decl.children.len() > 1 {
                keys.clear();
                keys.extend(decl.children.iter().map(|c| c.local.raw()));
                keys.sort_unstable();
                if let Some(at) = keys.windows(2).position(|w| w[0] == w[1]) {
                    outcome = Err(err!(
                        DUPLICATE_KEY,
                        key = format!("{:#x}", keys[at]),
                        parent = format!("{:#x}", decl.local.raw())
                    ));
                    break;
                }
            }
            stack.extend(&decl.children);
        }
        self.scratch_keys = keys;
        anchors.sort_unstable();
        if let Some(twice) = anchors.windows(2).find(|w| w[0] == w[1]) {
            outcome = Err(err!(
                DUPLICATE_KEY,
                key = format!("{:#x}", twice[0].raw()),
                parent = "the whole tree (anchored)"
            ));
        }
        self.anchors = anchors;
        outcome
    }

    fn reconcile_children<'a>(
        &mut self,
        p: usize,
        decl: &'a Decl,
        order: &mut Vec<u32>,
        stack: &mut Vec<(&'a Decl, u32)>,
        stats: &mut ReconcileStats,
    ) {
        // Match every declared child to a node, creating the ones that are new.
        order.clear();
        let parent_key = self.key[p];
        for child in &decl.children {
            let key = if child.anchored {
                WidgetKey::anchored(child.local, child.kind)
            } else {
                parent_key.child(child.local, child.kind)
            };
            let node = if let Some(n) = self.index.get(&key).copied() {
                self.update_props(n as usize, child, stats);
                n as usize
            } else {
                stats.created += 1;
                self.create_node(key, child)
            };
            self.seen[node] = self.stamp;
            order.push(node as u32);
            stack.push((child, node as u32));
        }

        // Remove the retained children that were not declared.
        let mut structure = false;
        let mut at = self.first_child[p];
        while at != NONE {
            let next = self.next[at as usize];
            if self.seen[at as usize] != self.stamp {
                if self.claimed(at as usize) {
                    self.unlink(at as usize);
                } else {
                    self.remove_subtree(at as usize, stats);
                }
                structure = true;
            }
            at = next;
        }

        // Put the children in declared order: a node already in place is skipped, a node out of
        // place is moved before the cursor, a new node is linked there.
        let mut cursor = self.first_child[p];
        for &n in order.iter() {
            let node = n as usize;
            if self.parent[node] == NONE {
                self.link_before(p, node, cursor);
                self.mark(node, Dirty::OWN);
                structure = true;
            } else if n == cursor {
                cursor = self.next[node];
            } else {
                let from = self.parent[node] as usize;
                self.unlink(node);
                self.link_before(p, node, cursor);
                if from != p {
                    let bits = Dirty::STRUCTURE.with(Dirty::LAYOUT).with(Dirty::PAINT);
                    self.mark(from, bits);
                    self.mark(node, Dirty::OWN);
                }
                stats.moved += 1;
                structure = true;
            }
        }
        if structure {
            self.mark(p, Dirty::STRUCTURE.with(Dirty::LAYOUT).with(Dirty::PAINT));
        }
    }

    /// Puts these children of `parent` last among its children, in this order (the last one is
    /// painted over and hit before the others), with no declaration: a declaration of the parent
    /// puts them back in the order it gives. A node that is no child of `parent` is left alone;
    /// nothing changes when they are there already.
    ///
    /// # Errors
    /// A handle is stale; nothing changed.
    pub fn raise_children(
        &mut self,
        parent: UiNode,
        order: &[UiNode],
    ) -> std::result::Result<(), StaleNode> {
        let p = self.slot(parent)?;
        let mut slots = Vec::with_capacity(order.len());
        for &node in order {
            slots.push(self.slot(node)?);
        }
        slots.retain(|&n| self.parent[n] == p as u32);
        let mut last = self.last_child[p];
        let there = slots.iter().rev().all(|&n| {
            let same = n as u32 == last;
            last = if same { self.prev[n] } else { NONE };
            same
        });
        if there {
            return Ok(());
        }
        for &n in &slots {
            self.unlink(n);
            self.link_before(p, n, NONE);
        }
        self.mark(p, Dirty::STRUCTURE.with(Dirty::LAYOUT).with(Dirty::PAINT));
        Ok(())
    }

    /// A new unlinked node holding the declared data.
    fn create_node(&mut self, key: WidgetKey, decl: &Decl) -> usize {
        let i = self.alloc();
        self.key[i] = key;
        self.local[i] = decl.local;
        self.kind[i] = decl.kind;
        self.text[i].clear();
        self.text[i].push_str(&decl.text);
        self.persistent[i] = decl.persistent;
        self.see_through[i] = decl.see_through;
        self.component[i] = decl
            .component
            .unwrap_or_else(|| decl.kind.default_component());
        self.variant[i] = decl.variant;
        self.overrides[i] = decl.overrides;
        self.lay.style[i] = LayoutStyle::for_kind(decl.kind);
        self.index.insert(key, i as u32);
        self.store.attach(key, decl.persistent);
        i
    }

    /// Copies what changed in the declaration onto a kept node and marks what that implies.
    fn update_props(&mut self, i: usize, decl: &Decl, stats: &mut ReconcileStats) {
        let mut bits = Dirty::NONE;
        if self.text[i] != decl.text {
            self.text[i].clear();
            self.text[i].push_str(&decl.text);
            bits = bits.with(Dirty::STYLE).with(Dirty::PAINT);
            if self.lay.style[i].measured {
                // The size of a measured leaf depends on its text.
                bits = bits.with(Dirty::LAYOUT);
            }
        }
        let component = decl
            .component
            .unwrap_or_else(|| decl.kind.default_component());
        if self.component[i] != component
            || self.variant[i] != decl.variant
            || self.overrides[i] != decl.overrides
        {
            self.component[i] = component;
            self.variant[i] = decl.variant;
            self.overrides[i] = decl.overrides;
            bits = bits
                .with(Dirty::STYLE)
                .with(Dirty::PAINT)
                .with(Dirty::LAYOUT);
        }
        if self.persistent[i] != decl.persistent {
            self.persistent[i] = decl.persistent;
            self.store.set_persistent(self.key[i], decl.persistent);
        }
        if self.see_through[i] != decl.see_through {
            // The node's commands change and its children gain or lose its clip.
            self.see_through[i] = decl.see_through;
            bits = bits.with(Dirty::PAINT);
        }
        if !bits.is_empty() {
            self.mark(i, bits);
            stats.updated += 1;
        }
    }

    /// Links an unlinked node under `p` before `before` (the end when `before` is none).
    fn link_before(&mut self, p: usize, node: usize, before: u32) {
        self.parent[node] = p as u32;
        self.next[node] = before;
        if before == NONE {
            self.prev[node] = self.last_child[p];
            self.last_child[p] = node as u32;
        } else {
            self.prev[node] = self.prev[before as usize];
            self.prev[before as usize] = node as u32;
        }
        match self.prev[node] {
            NONE => self.first_child[p] = node as u32,
            before_node => self.next[before_node as usize] = node as u32,
        }
    }

    /// Takes a linked node out of its parent's child list; its own children stay.
    fn unlink(&mut self, node: usize) {
        let p = self.parent[node] as usize;
        let (prev, next) = (self.prev[node], self.next[node]);
        if prev == NONE {
            self.first_child[p] = next;
        } else {
            self.next[prev as usize] = next;
        }
        if next == NONE {
            self.last_child[p] = prev;
        } else {
            self.prev[next as usize] = prev;
        }
        self.parent[node] = NONE;
        self.prev[node] = NONE;
        self.next[node] = NONE;
    }

    /// Whether a node not seen yet is an anchored node of the declaration: it is placed later in
    /// the same step, so it is kept aside, not removed.
    fn claimed(&self, i: usize) -> bool {
        self.anchors.binary_search(&self.key[i]).is_ok()
    }

    /// Removes a node and all its descendants but the anchored ones the declaration places
    /// elsewhere; the view state of the removed ones starts its grace period.
    fn remove_subtree(&mut self, i: usize, stats: &mut ReconcileStats) {
        if self.parent[i] != NONE {
            self.unlink(i);
        }
        if self.root == i as u32 {
            self.root = NONE;
        }
        let mut nodes = std::mem::take(&mut self.scratch_nodes);
        nodes.clear();
        nodes.push(i as u32);
        let mut at = 0;
        while at < nodes.len() {
            let mut child = self.first_child[nodes[at] as usize];
            while child != NONE {
                let next = self.next[child as usize];
                if self.claimed(child as usize) {
                    self.unlink(child as usize);
                } else {
                    nodes.push(child);
                }
                child = next;
            }
            at += 1;
        }
        for &n in &nodes {
            let node = n as usize;
            self.index.remove(&self.key[node]);
            self.store.detach(self.key[node], self.frame);
            self.release(node);
            stats.removed += 1;
        }
        self.scratch_nodes = nodes;
    }
}
