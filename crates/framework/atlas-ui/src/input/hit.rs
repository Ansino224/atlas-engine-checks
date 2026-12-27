//! Hit testing: the topmost node under a point, found by descending from the root through the
//! children that contain the point, so the cost is the depth plus the children on the path and
//! the search stops at the first hit; it never walks the whole tree.
//!
//! Rules. Among siblings the overlay layer (out of the flow: absolute and anchored nodes) is
//! above the flow layer, and inside a layer the later sibling is above the earlier one, so a tie
//! is always decided the same way. A node is skipped with its whole subtree when it is hidden,
//! disabled or `Pass`; its rectangle bounds its subtree unless it has the `overflow` property.
//! A clipping node (a scroll viewport) passes hits to its children only inside its rectangle.
//! An open popup (the node of an open focus scope) is searched before the rest, the latest opened
//! first, whatever holds it: the paint pass draws popups after the whole tree and clips them to
//! nothing.
//! Layout rectangles are not scrolled, so the point is moved by the stored scroll offset of every
//! node it descends into, exactly as [`UiTree::scrolled_rect`] moves the drawing.

use atlas_ui_style::component::StateFlags;

use crate::input::props::{clips, hit_mode, HitMode};
use crate::input::router::{Hit, InputRouter};
use crate::key::WidgetKey;
use crate::kind::NodeKind;
use crate::layout::{Position, Rect};
use crate::tree::{UiTree, NONE};
use crate::UiNode;

/// The overlay layer is searched first, then the flow layer, then the node itself.
const OVERLAY: u8 = 0; // fixed: the first layer searched
const DONE: u8 = 2; // fixed: both layers searched

struct Frame {
    node: u32,
    /// The point in the space of the children of this node.
    point: [f32; 2],
    layer: u8,
    /// The next child to look at, from the last one backwards.
    next: u32,
    /// The node itself is the hit when no child is.
    solid: bool,
}

fn contains(r: Rect, p: [f32; 2]) -> bool {
    p[0] >= r.x && p[0] < r.x + r.w && p[1] >= r.y && p[1] < r.y + r.h
}

impl InputRouter {
    /// The topmost node under a point of the surface (logical pixels) and its path from the
    /// root, `None` over nothing. Needs a tree whose layout pass has run.
    #[must_use]
    pub fn hit_test(&self, tree: &UiTree, pos: [f32; 2]) -> Option<Hit> {
        let mut path = Vec::new();
        if self.hit_test_into(tree, pos, &mut path) {
            Some(Hit {
                node: *path.last()?,
                path,
            })
        } else {
            None
        }
    }

    /// As [`InputRouter::hit_test`], writing the path into a buffer the caller keeps (no
    /// allocation once the buffer is large enough). The buffer is cleared first.
    pub fn hit_test_into(&self, tree: &UiTree, pos: [f32; 2], path: &mut Vec<UiNode>) -> bool {
        path.clear();
        if tree.root == NONE {
            return false;
        }
        for popup in self.open_scopes() {
            if self.hit_popup(tree, popup, pos, path) {
                return true;
            }
        }
        match self.enter(tree, tree.root as usize, pos, None) {
            Some(root) => self.search(tree, root, path),
            None => false,
        }
    }

    /// Searches the open popup `key`, whatever holds it, writing the path from the root.
    fn hit_popup(
        &self,
        tree: &UiTree,
        key: WidgetKey,
        pos: [f32; 2],
        path: &mut Vec<UiNode>,
    ) -> bool {
        let Some(popup) = tree.find(key) else {
            return false;
        };
        if tree.kind(popup) != Some(NodeKind::Popup) {
            return false;
        }
        let mut up = tree.parent(popup);
        while let Some(n) = up {
            path.push(n);
            up = tree.parent(n);
        }
        path.reverse();
        // The popup is drawn scrolled with what holds it, and not at all in a hidden node.
        let mut point = pos;
        let mut usable = true;
        for n in path.iter() {
            usable &= tree.is_visible(*n) == Some(true)
                && !tree
                    .flags(*n)
                    .is_some_and(|f| f.contains(StateFlags::DISABLED));
            let shift = tree.scroll_offset(*n).unwrap_or([0.0; 2]);
            point = [point[0] + shift[0], point[1] + shift[1]];
        }
        let found = usable
            && tree
                .index
                .get(&key)
                .and_then(|i| self.enter(tree, *i as usize, point, None))
                .is_some_and(|frame| self.search(tree, frame, path));
        if !found {
            path.clear();
        }
        found
    }

    /// The topmost node under the point of `from` in its subtree; its path from `from` is added
    /// to `path`.
    fn search(&self, tree: &UiTree, from: Frame, path: &mut Vec<UiNode>) -> bool {
        let mut stack = vec![from];
        while let Some(top) = stack.last_mut() {
            let mut found = None;
            while top.layer < DONE {
                let c = top.next;
                if c == NONE {
                    top.layer += 1;
                    top.next = tree.last_child[top.node as usize];
                    continue;
                }
                top.next = tree.prev[c as usize];
                if let Some(f) = self.enter(tree, c as usize, top.point, Some(top.layer)) {
                    found = Some(f);
                    break;
                }
            }
            if let Some(f) = found {
                stack.push(f);
            } else if top.solid {
                path.extend(stack.iter().map(|f| tree.handle(f.node)));
                return true;
            } else {
                stack.pop();
            }
        }
        false
    }

    /// The frame of a node the point may be in, `None` when the node and its subtree cannot be
    /// hit there. `layer` is the layer being searched among the siblings (`None` for the root).
    fn enter(&self, tree: &UiTree, n: usize, p: [f32; 2], layer: Option<u8>) -> Option<Frame> {
        if !tree.visible[n] {
            return None;
        }
        let inside = contains(tree.lay.abs[n], p);
        if !inside && self.overflow_nodes == 0 {
            return None;
        }
        if let Some(layer) = layer {
            let overlay = !matches!(tree.lay.style[n].position, Position::Flow);
            if overlay != (layer == OVERLAY) {
                return None;
            }
        }
        if tree.flags[n].contains(StateFlags::DISABLED) {
            return None;
        }
        let key = tree.key[n];
        let props = self.props.get(&key);
        let mode = hit_mode(tree.kind[n], props);
        if mode == HitMode::Pass || (!inside && !props.is_some_and(|x| x.overflow)) {
            return None;
        }
        let clipped = !inside && clips(tree.kind[n], props);
        let shift = tree
            .store
            .peek(key)
            .filter(|s| s.scroll.iter().any(|v| *v > 0.0))
            .and_then(|_| tree.scroll_offset(tree.handle(n as u32)))
            .unwrap_or([0.0; 2]);
        Some(Frame {
            node: n as u32,
            point: [p[0] + shift[0], p[1] + shift[1]],
            layer: if clipped { DONE } else { OVERLAY },
            next: tree.last_child[n],
            solid: inside && mode == HitMode::Solid,
        })
    }
}
