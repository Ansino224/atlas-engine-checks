//! The scroll a panel asks for in its declaration ([`super::PanelDecl::scroll`]): applied once,
//! after the layout that placed the declared content, so the offset is clamped to the new
//! content and not to the last frame's. And the node a panel gives the focus to that is not a
//! text field.

use atlas_ui::{LocalKey, UiNode, UiTree, WidgetKey};

use super::{path_from, PanelHost};

impl PanelHost {
    /// The node of a panel's content named `name`, the innermost (a number box the inspector
    /// gives the focus back to has the name of its row).
    #[must_use]
    pub fn named_key(&self, tree: &UiTree, panel: &str, name: &str) -> Option<WidgetKey> {
        let index = self.panels.iter().position(|p| p.id() == panel)?;
        let want = LocalKey::named(name);
        let mut found = None;
        let mut stack = vec![self.node_of(tree, index)?];
        while let Some(n) = stack.pop() {
            if tree.local_key(n) == Some(want) {
                found = tree.key(n);
            }
            stack.extend(tree.children(n));
        }
        found
    }

    /// Scrolls each node a panel asked to scroll in its last declaration, and forgets the
    /// request; `true` when one moved (the frame is laid out again).
    pub fn apply_scrolls(&mut self, tree: &mut UiTree, dock_root: Option<UiNode>) -> bool {
        let mut moved = false;
        for (i, panel) in self.panels.iter().enumerate() {
            let Some((path, y)) = self.decls[i].as_mut().and_then(|d| d.scroll.take()) else {
                continue;
            };
            let node = Self::content_node(tree, dock_root, panel.id())
                .and_then(|content| path_from(tree, content, &path));
            if let Some(node) = node {
                let before = tree.scroll_offset(node);
                let x = before.map_or(0.0, |o| o[0]);
                moved |= tree.scroll_to(node, [x, y]) != before;
            }
        }
        moved
    }
}
