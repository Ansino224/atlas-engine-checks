//! The tab strip with roving focus, and the header of a panel (the chrome of a dock stack): a
//! title or a tab strip, and a close button.

use atlas_ui_style::Component;

use super::controls::{icon_button, label, Choice};
use super::spec::{stack, Access, Behavior, Metrics, Role, Widget};
use crate::input::NodeProps;
use crate::layout::{Align, Axis, Len};
use crate::{Decl, NodeKind};

/// A tab strip: one tab stop (the selected tab); arrows, `Home` and `End` move the selection.
/// `selected` is the first selection; afterwards the selection lives in the view state of the
/// strip.
#[must_use]
pub fn tabs(
    name: &str,
    m: &Metrics,
    name_key: &str,
    items: &[Choice<'_>],
    selected: usize,
) -> Widget {
    let mut strip = Widget::new(Decl::named(name, NodeKind::Container));
    let root = strip.root();
    root.layout = Some(stack(Axis::Row, 0.0, Align::Stretch));
    root.behavior = Some(Behavior::TabList { selected });
    root.access = Some(Access::new(Role::TabList, name_key));
    for (i, c) in items.iter().enumerate() {
        let mut tab = Widget::new(
            Decl::named(c.id, NodeKind::Button)
                .component(Component::Tab)
                .text(c.name_key),
        );
        let mut access = Access::new(Role::Tab, c.name_key);
        access.selected = Some(i == selected);
        let mut layout = stack(Axis::Row, m.gap, Align::Center);
        layout.min_height = Len::Px(m.control);
        layout.min_width = Len::Px(m.control);
        let e = tab.root();
        e.layout = Some(layout);
        e.props = Some(NodeProps::new().tab_index(if i == selected { 0 } else { -1 }));
        e.behavior = Some(Behavior::Tab);
        e.access = Some(access);
        strip = strip.child(tab);
    }
    strip
}

/// The header of a panel: a title when it holds one panel, a tab strip when it holds several,
/// and a close button that runs `close_command` when given.
#[must_use]
pub fn panel_chrome(
    name: &str,
    m: &Metrics,
    title_key: &str,
    panels: &[Choice<'_>],
    active: usize,
    close_command: Option<&str>,
) -> Widget {
    let decl = Decl::named(name, NodeKind::Container).component(Component::DockTab);
    let mut header = Widget::new(decl);
    let mut layout = stack(Axis::Row, m.gap, Align::Center);
    layout.min_height = Len::Px(m.control);
    let root = header.root();
    root.layout = Some(layout);
    root.access = Some(Access::new(Role::PanelHeader, title_key));
    let lead = if panels.len() > 1 {
        let mut t = tabs("tabs", m, title_key, panels, active);
        t.root().layout = {
            let mut l = stack(Axis::Row, 0.0, Align::Stretch);
            l.grow = 1.0;
            Some(l)
        };
        t
    } else {
        let mut t = label("title", title_key);
        let mut l = stack(Axis::Row, 0.0, Align::Center);
        l.grow = 1.0;
        t.root().layout = Some(l);
        t
    };
    let mut header = header.child(lead);
    if let Some(cmd) = close_command {
        header = header.child(icon_button(
            "close",
            m,
            "close",
            "panel.close",
            Some((cmd, atlas_reflect::Value::Struct(Vec::new()))),
        ));
    }
    header
}
