//! The layer of the view's marks (UIA-7): the icons, the name labels and the box of a box
//! selection are drawn from the camera of the frame into one canvas over the picture. They are
//! [`Stamp`]s, no nodes, so an orbit, a hover and a box drag declare nothing; a mark is found
//! under the pointer by the view itself ([`icons`]). The canvas is in the view's layer, under the
//! view's bar, the axis gizmo and every popup, and clipped to the picture.

use atlas_ui::input::HitMode;
use atlas_ui::layout::{Edges, LayoutStyle, Len, Position};
use atlas_ui::paint::Stamp;
use atlas_ui::widgets::Widget;
use atlas_ui::{Decl, NodeKind, NodeProps, StyleOverrides};
use atlas_ui_style::{Component, Rgba};

use super::super::icons;
use super::super::labels::{marquee, name_labels, Box4};
use super::super::overlay as bar;
use super::{Viewport, VIEW};
use crate::panel::PanelView;

/// The canvas of the marks under the view node.
const MARKS: &str = "marks"; // fixed: the name of a node
/// Where it is under the panel's content.
pub(super) const PATH: [&str; 2] = [VIEW, MARKS]; // fixed: the names the view declares

/// The canvas: it fills the view, draws nothing of its own and takes no pointer.
pub(super) fn canvas() -> Widget {
    let mut style = LayoutStyle::column();
    style.position = Position::Absolute(Edges::all(Len::Px(0.0)));
    style.padding = Edges::all(Len::Px(0.0));
    let clear = Some(Rgba {
        a: 0,
        ..Rgba::rgb(0, 0, 0)
    });
    let decl = Decl::named(MARKS, NodeKind::Canvas)
        .component(Component::Panel)
        .overrides(StyleOverrides {
            bg: clear,
            border: clear,
            ..StyleOverrides::NONE
        });
    Widget::new(decl)
        .with_layout(style)
        .with_props(NodeProps::new().hit(HitMode::Pass))
}

impl Viewport {
    /// The marks of this frame, where the layout has the view; none while it shows nowhere.
    pub(super) fn stamps(&self, view: &PanelView<'_>) -> Vec<Stamp> {
        let node = view.node.and_then(|n| view.tree.at(n, &[VIEW]));
        let laid = node.and_then(|n| Some((n, view.tree.layout_abs_rect(n)?)));
        let Some((node, r)) = laid.filter(|(_, r)| r.w > 0.0 && r.h > 0.0) else {
            return Vec::new();
        };
        let taken: Vec<Box4> = [bar::BAR, bar::AXES, bar::STATS]
            .into_iter()
            .filter_map(|name| view.tree.at(node, &[name]))
            .filter_map(|part| view.tree.layout_abs_rect(part))
            .map(|p| (p.x - r.x, p.y - r.y, p.w, p.h))
            .collect();
        let mut out = icons::stamps(view, r);
        out.extend(name_labels(view, r, &taken));
        if let Some(press) = self.press.filter(|p| p.boxes()) {
            out.push(marquee(press.from, self.last, view.tree.style_context()));
        }
        out
    }
}
