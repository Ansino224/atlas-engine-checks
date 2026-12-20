//! The shape of the mouse pointer (L-studio-60): resize over the strips between the panels, the
//! beam over text fields, the hand over links, the move arrows over a panel's grip and while a
//! panel or a gizmo is dragged, the barred circle while a row is dragged where it cannot go, else
//! the system's arrow. A pressed node that holds the pointer keeps its shape wherever the pointer goes.

use atlas_platform::CursorShape;
use atlas_ui::input::InputRouter;
use atlas_ui::layout::{Axis, Container};
use atlas_ui::{LocalKey, NodeKind, UiNode, UiTree};
use atlas_ui_style::Component;

use super::Studio;

/// The shape `node` asks for; `None` asks for nothing, so what holds it decides.
fn shape_of(tree: &UiTree, node: UiNode) -> Option<CursorShape> {
    let parent = tree.parent(node);
    if let Some(split) = parent.filter(|p| tree.kind(*p) == Some(NodeKind::Split)) {
        // The dock lays a split out as panel, strip, panel, ... (`DockTree`).
        let strip = tree.children(split).position(|c| c == node);
        if strip.is_some_and(|i| i % 2 == 1) {
            let Container::Stack(stack) = &tree.layout_style(split)?.container else {
                return None;
            };
            return Some(match stack.axis {
                Axis::Row => CursorShape::ResizeColumn,
                Axis::Column => CursorShape::ResizeRow,
            });
        }
    }
    if tree.local_key(node) == Some(LocalKey::named(crate::look::GRIP)) {
        return Some(CursorShape::Move);
    }
    match tree.component(node)? {
        Component::TextField | Component::NumberField | Component::SearchField => {
            Some(CursorShape::Text)
        }
        Component::Breadcrumb => Some(CursorShape::Pointer),
        _ => None,
    }
}

impl Studio {
    /// The shape of the mouse pointer after the last frame.
    #[must_use]
    pub fn cursor(&self) -> CursorShape {
        if self.shared.view.gizmo().active.is_some() || self.panels.dragged().is_some() {
            CursorShape::Move
        } else if self.panels.dragging().refused {
            CursorShape::NotAllowed
        } else {
            self.cursor
        }
    }

    /// Reads the shape from the nodes the pointer is over; while a pressed node holds it they
    /// stay those of the press.
    pub(super) fn find_cursor(&mut self, tree: &UiTree, router: &InputRouter) {
        let mut nodes = router.hovered().iter().filter_map(|k| tree.find(*k));
        self.cursor = nodes.find_map(|n| shape_of(tree, n)).unwrap_or_default();
    }
}
