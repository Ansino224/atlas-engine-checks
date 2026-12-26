//! A split as a widget: panes with a draggable handle between each pair.

use atlas_ui_style::Component;

use super::spec::{Access, Behavior, Role, Widget};
use crate::containers::SplitSpec;
use crate::input::{HitMode, NodeProps};
use crate::{Decl, NodeKind};

/// A split of panes along `spec.axis`; the dividers are handles that move with the pointer
/// (the host applies the split layout with `UiTree::apply_split`, the driver resizes it on drag).
#[must_use]
pub fn split(name: &str, spec: &SplitSpec, panes: Vec<Widget>) -> Widget {
    let mut w = Widget::new(Decl::named(name, NodeKind::Split));
    for (i, pane) in panes.into_iter().enumerate() {
        if i > 0 {
            w = w.child(split_handle(&format!("handle{i}"), spec, i - 1, name));
        }
        w = w.child(pane);
    }
    w
}

/// The handle of one divider of a split, a child of the split's node: a drag moves the divider
/// and is told as `WidgetEvent::Resized`. `name_key` is what a screen reader says.
#[must_use]
pub fn split_handle(name: &str, spec: &SplitSpec, divider: usize, name_key: &str) -> Widget {
    let mut handle = Widget::new(Decl::named(name, NodeKind::Panel).component(Component::Splitter));
    let e = handle.root();
    e.props = Some(NodeProps::new().hit(HitMode::Solid).capture_on_press());
    e.behavior = Some(Behavior::SplitHandle {
        spec: spec.clone(),
        divider,
    });
    e.access = Some(Access::new(Role::Splitter, name_key));
    handle
}
