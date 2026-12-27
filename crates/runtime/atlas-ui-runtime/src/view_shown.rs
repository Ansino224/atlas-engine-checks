//! The view textures the last frame of the interface shows (SCP-6): where the host draws each
//! under the picture, which is transparent there.

use atlas_ui::layout::{PhysRect, Rect};
use atlas_ui::paint::geom::{intersect, snap_rect};
use atlas_ui::{NodeKind, UiNode};

use super::{root_key, GameUiView};
use crate::images::Shown;

/// An image element that shows a view texture in the last frame: the interface is transparent
/// there, and the host draws the texture under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownView {
    /// The name of the view texture (without `view:`).
    pub name: String,
    /// Where the whole picture goes, in physical pixels.
    pub rect: PhysRect,
    /// The part of the window it shows in: its scrolls cut it.
    pub clip: PhysRect,
}

impl GameUiView {
    /// The view textures the last frame shows, in the order their elements are declared: the
    /// picture is transparent in each rectangle, except for what is drawn over it.
    #[must_use]
    pub fn views(&self) -> Vec<ShownView> {
        let mut out = Vec::new();
        let is_view = |(_, shown): &(usize, Shown)| matches!(shown, Shown::View(_));
        let tree = self.host.tree();
        if !self.app.image_nodes.values().any(is_view) {
            return out;
        }
        let (Some(root), Some((width, height))) = (tree.find(root_key()), self.size) else {
            return out;
        };
        let whole = PhysRect {
            x: 0,
            y: 0,
            w: i32::try_from(width).unwrap_or(i32::MAX),
            h: i32::try_from(height).unwrap_or(i32::MAX),
        };
        self.views_under(root, [0.0; 2], whole, &mut out);
        out
    }

    /// The views `node` and its descendants show, scrolled by `off` and cut by `clip` as the
    /// paint pass places them.
    fn views_under(
        &self,
        node: UiNode,
        mut off: [f32; 2],
        mut clip: PhysRect,
        out: &mut Vec<ShownView>,
    ) {
        let tree = self.host.tree();
        let Some(at) = tree.layout_abs_rect(node) else {
            return;
        };
        let moved = Rect {
            x: at.x - off[0],
            y: at.y - off[1],
            ..at
        };
        #[expect(clippy::cast_possible_truncation, reason = "a window scale is small")]
        let rect = snap_rect(moved, self.host.scale() as f32);
        if let Some((_, Shown::View(name))) = self.app.image_nodes.get(&node) {
            if intersect(rect, clip).is_some() {
                out.push(ShownView {
                    name: name.clone(),
                    rect,
                    clip,
                });
            }
        }
        let scrolls = matches!(tree.kind(node), Some(NodeKind::Scroll | NodeKind::List));
        if let Some(scroll) = tree.scroll_offset(node).filter(|_| scrolls) {
            off = [off[0] + scroll[0], off[1] + scroll[1]];
            let Some(inside) = intersect(rect, clip) else {
                return;
            };
            clip = inside;
        }
        for child in tree.children(node) {
            self.views_under(child, off, clip, out);
        }
    }
}
