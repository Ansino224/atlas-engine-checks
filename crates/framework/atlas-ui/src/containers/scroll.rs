//! Scroll viewports (design 6.6). Any node can scroll: its children are laid out as usual (they
//! must not shrink, so a column of rows needs `shrink = 0`), the content is the extent of those
//! children, and the offset lives in the view state under the key of the node, so it survives a
//! reconcile. The offset is clamped to the content on every read and write and snapped to the
//! physical pixel grid. Layout rectangles are not scrolled: a painter translates by
//! [`UiTree::scrolled_rect`] and clips to [`UiTree::clip_rect`].
//!
//! Horizontal scroll measures from the left edge, also on a right-to-left surface.

use crate::layout::{Len, Rect, Size};
use crate::tree::{UiNode, UiTree, NONE};

/// Clamps to `0..=max`, then rounds to a physical pixel without passing `max`.
fn settle(value: f32, max: f32, scale: f32) -> f32 {
    let value = if value.is_finite() { value } else { 0.0 };
    let snapped = (value.clamp(0.0, max) * scale).round() / scale;
    if snapped > max {
        (max * scale).floor() / scale
    } else {
        snapped
    }
}

impl UiTree {
    /// The size of the content of a node: the far edge of its visible children plus the end
    /// padding, per axis.
    #[must_use]
    pub fn scroll_content(&self, node: UiNode) -> Option<Size> {
        let slot = self.slot(node).ok()?;
        let shift = self.ctx.density().space_shift();
        let pad = |len: Len| len.px(shift).unwrap_or(0.0);
        let padding = self.lay.style[slot].padding;
        let (mut wide, mut high) = (0.0f32, 0.0f32);
        let mut child = self.first_child[slot];
        while child != NONE {
            let kid = child as usize;
            if self.visible[kid] {
                let rect = self.lay.rel[kid];
                wide = wide.max(rect.x + rect.w);
                high = high.max(rect.y + rect.h);
            }
            child = self.next[kid];
        }
        Some(Size {
            w: wide + pad(padding.end),
            h: high + pad(padding.bottom),
        })
    }

    /// The largest offset of a node: content minus viewport, never negative.
    #[must_use]
    pub fn scroll_max(&self, node: UiNode) -> Option<[f32; 2]> {
        let content = self.scroll_content(node)?;
        let view = self.lay.rel[self.slot(node).ok()?];
        Some([(content.w - view.w).max(0.0), (content.h - view.h).max(0.0)])
    }

    /// The scroll offset of a node, within the content as it is now.
    #[must_use]
    pub fn scroll_offset(&self, node: UiNode) -> Option<[f32; 2]> {
        let max = self.scroll_max(node)?;
        let i = self.slot(node).ok()?;
        let stored = self.store.peek(self.key[i]).map_or([0.0; 2], |s| s.scroll);
        let scale = self.lay.surface.scale;
        Some([
            settle(stored[0], max[0], scale),
            settle(stored[1], max[1], scale),
        ])
    }

    /// Scrolls to an offset, clamped to the content and snapped to a physical pixel; returns the
    /// offset that was set, `None` for a stale handle.
    pub fn scroll_to(&mut self, node: UiNode, offset: [f32; 2]) -> Option<[f32; 2]> {
        let max = self.scroll_max(node)?;
        let scale = self.lay.surface.scale;
        let set = [
            settle(offset[0], max[0], scale),
            settle(offset[1], max[1], scale),
        ];
        self.view_state(node)?.scroll = set;
        Some(set)
    }

    /// Scrolls by a distance from the current offset.
    pub fn scroll_by(&mut self, node: UiNode, delta: [f32; 2]) -> Option<[f32; 2]> {
        let now = self.scroll_offset(node)?;
        self.scroll_to(node, [now[0] + delta[0], now[1] + delta[1]])
    }

    /// Scrolls the least that shows `child` whole in the viewport of `node`; a child larger than
    /// the viewport is aligned to its start. `None` when `child` is not a descendant of `node`.
    pub fn scroll_into_view(&mut self, node: UiNode, child: UiNode) -> Option<[f32; 2]> {
        let (n, c) = (self.slot(node).ok()?, self.slot(child).ok()?);
        let mut up = self.parent[c];
        while up != NONE && up as usize != n {
            up = self.parent[up as usize];
        }
        if up == NONE {
            return None;
        }
        let (view, now) = (self.lay.rel[n], self.scroll_offset(node)?);
        let (origin, rect) = (self.lay.abs[n], self.lay.abs[c]);
        let fit = |lo: f32, size: f32, now: f32, view: f32| {
            let hi = lo + size;
            if lo < now {
                lo
            } else if hi > now + view {
                (hi - view).min(lo)
            } else {
                now
            }
        };
        let target = [
            fit(rect.x - origin.x, rect.w, now[0], view.w),
            fit(rect.y - origin.y, rect.h, now[1], view.h),
        ];
        self.scroll_to(node, target)
    }

    /// The rectangle that clips the children of a node: its own, relative to the surface.
    #[must_use]
    pub fn clip_rect(&self, node: UiNode) -> Option<Rect> {
        self.layout_abs_rect(node)
    }

    /// Where a node is drawn: its layout rectangle moved by the scroll offsets of its ancestors.
    #[must_use]
    pub fn scrolled_rect(&self, node: UiNode) -> Option<Rect> {
        let mut rect = self.layout_abs_rect(node)?;
        let mut up = self.parent[self.slot(node).ok()?];
        while up != NONE {
            let ancestor = self.handle(up);
            if let Some(offset) = self.scroll_offset(ancestor) {
                rect.x -= offset[0];
                rect.y -= offset[1];
            }
            up = self.parent[up as usize];
        }
        Some(rect)
    }
}
