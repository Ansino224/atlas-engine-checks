//! The layer order of a see-through node (a 3D view under the interface): the interface around
//! it, then its transparent box, then its own marks clipped to it, then the overlays above all.

use atlas_ui_style::Rgba;

use crate::layout::{Edges, LayoutStyle, Len, Position};
use crate::paint::surface::{Surface, UiPainter};
use crate::paint::tests_pass::{build, child, colored, paint, settle};
use crate::paint::tests_soft::painter;
use crate::paint::PaintState;
use crate::{NodeKind, UiNode, UiTree};

const BACK: Rgba = Rgba::rgb(60, 50, 40);
const MENU: Rgba = Rgba::rgb(20, 40, 200);
/// A translucent mark: what a box selection fills with.
const MARK: Rgba = Rgba {
    r: 255,
    g: 154,
    b: 60,
    a: 46,
};

fn place(tree: &mut UiTree, node: UiNode, x: f32, y: f32, w: f32, h: f32) {
    let mut style = LayoutStyle::column().sized(Len::Px(w), Len::Px(h));
    style.position = Position::Absolute(Edges {
        start: Len::Px(x),
        end: Len::Auto,
        top: Len::Px(y),
        bottom: Len::Auto,
    });
    tree.set_layout_style(node, style).expect("a valid style");
}

/// A 100x60 interface: a see-through view at (0, 0, 60, 40) holding a translucent mark at
/// (40, 20, 40, 10) that reaches past the view's right edge, a popup at (10, 5, 20, 10) declared
/// before the view, and a panel declared after it at (70, 0, 30, 60).
fn scene(see_through: bool) -> Surface {
    let mut view = colored("view", NodeKind::Container, Rgba::rgb(90, 90, 90)).child(colored(
        "mark",
        NodeKind::Container,
        MARK,
    ));
    if see_through {
        view = view.see_through();
    }
    let decl = colored("root", NodeKind::Panel, BACK)
        .child(colored("menu", NodeKind::Popup, MENU))
        .child(view)
        .child(colored("panel", NodeKind::Container, BACK));
    let mut tree = build(&decl, 100.0, 60.0, 1.0);
    let root = tree.root().expect("root");
    let (menu, view, panel) = (
        child(&tree, root, "menu"),
        child(&tree, root, "view"),
        child(&tree, root, "panel"),
    );
    let mark = child(&tree, view, "mark");
    place(&mut tree, menu, 10.0, 5.0, 20.0, 10.0);
    place(&mut tree, view, 0.0, 0.0, 60.0, 40.0);
    place(&mut tree, mark, 40.0, 20.0, 40.0, 10.0);
    place(&mut tree, panel, 70.0, 0.0, 30.0, 60.0);
    settle(&mut tree);
    let frame = paint(&mut tree, &mut PaintState::new());
    let mut s = Surface::new(100, 60, 1.0);
    let b = s.bounds();
    painter().paint(&frame.list, &mut s, &[b]);
    s
}

#[test]
fn a_see_through_node_is_transparent_and_its_marks_blend_inside_it() {
    let s = scene(true);
    assert_eq!(
        s.pixel(5, 35),
        [0, 0, 0, 0],
        "the view's box is transparent"
    );
    let mark = s.pixel(45, 25);
    assert_eq!(mark[3], MARK.a, "the mark keeps its alpha over the hole");
    assert!(mark[0] <= MARK.a, "premultiplied: {mark:?}");
    assert_eq!(
        s.pixel(65, 25),
        s.pixel(65, 50),
        "the mark is clipped to the view: past its edge the interface shows"
    );
    assert_eq!(
        s.pixel(65, 50)[3],
        255,
        "the interface around the view is opaque"
    );
}

#[test]
fn overlays_paint_above_a_see_through_node() {
    let s = scene(true);
    assert_eq!(
        s.pixel(15, 8),
        [MENU.r, MENU.g, MENU.b, 255],
        "a popup declared before the view still paints over it"
    );
}

#[test]
fn a_plain_node_stays_opaque() {
    let s = scene(false);
    assert_eq!(s.pixel(5, 35), [90, 90, 90, 255]);
}

#[test]
fn batching_paints_a_see_through_node_like_the_list() {
    let decl = colored("root", NodeKind::Panel, BACK).child(
        colored("view", NodeKind::Container, Rgba::rgb(90, 90, 90))
            .see_through()
            .child(colored("mark", NodeKind::Container, MARK)),
    );
    let mut tree = build(&decl, 100.0, 60.0, 1.0);
    let root = tree.root().expect("root");
    let view = child(&tree, root, "view");
    let mark = child(&tree, view, "mark");
    place(&mut tree, view, 0.0, 0.0, 60.0, 40.0);
    place(&mut tree, mark, 40.0, 20.0, 40.0, 10.0);
    settle(&mut tree);
    let frame = paint(&mut tree, &mut PaintState::new());
    let mut listed = Surface::new(100, 60, 1.0);
    let b = listed.bounds();
    painter().paint(&frame.list, &mut listed, &[b]);
    let mut batched = Surface::new(100, 60, 1.0);
    let mut p = painter();
    p.set_batching(true);
    p.paint(&frame.list, &mut batched, &[b]);
    assert_eq!(batched.data, listed.data);
    assert_eq!(listed.pixel(5, 35), [0, 0, 0, 0]);
    // A repaint of part of the hole gives the same pixels as the whole paint.
    let part = crate::layout::PhysRect {
        x: 30,
        y: 10,
        w: 20,
        h: 20,
    };
    let mut again = listed.clone();
    painter().paint(&frame.list, &mut again, &[part]);
    assert_eq!(again.data, listed.data);
}

/// A mark that moves across the edge of the view damages only the view: the panels around it
/// are not repainted for it.
#[test]
fn a_moving_mark_damages_only_inside_its_see_through_node() {
    let decl = colored("root", NodeKind::Panel, BACK).child(
        colored("view", NodeKind::Container, Rgba::rgb(90, 90, 90))
            .see_through()
            .child(colored("mark", NodeKind::Container, MARK)),
    );
    let mut tree = build(&decl, 100.0, 60.0, 1.0);
    let root = tree.root().expect("root");
    let view = child(&tree, root, "view");
    let mark = child(&tree, view, "mark");
    place(&mut tree, view, 0.0, 0.0, 60.0, 40.0);
    place(&mut tree, mark, 40.0, 20.0, 40.0, 10.0);
    settle(&mut tree);
    let mut state = PaintState::new();
    let _ = paint(&mut tree, &mut state);
    place(&mut tree, mark, 30.0, 25.0, 50.0, 10.0);
    settle(&mut tree);
    let frame = paint(&mut tree, &mut state);
    assert!(!frame.damage.is_empty(), "the move damages");
    for d in &frame.damage {
        assert!(
            d.x >= 0 && d.y >= 0 && d.x + d.w <= 60 && d.y + d.h <= 40,
            "{d:?} leaves the view"
        );
    }
}

/// A stack of the dock is a rounded card: a panel that fills it is cut to its corners, so the
/// app tone shows at the corners and the panel's fill everywhere else.
#[test]
fn a_tab_group_keeps_its_panels_inside_its_corners() {
    let fill = Rgba::rgb(30, 160, 90);
    let decl = colored("root", NodeKind::Panel, BACK).child(
        colored("stack", NodeKind::TabGroup, Rgba::rgb(90, 90, 90))
            .component(atlas_ui_style::Component::DockPanel)
            .child(colored("panel", NodeKind::Panel, fill)),
    );
    let mut tree = build(&decl, 100.0, 60.0, 1.0);
    let root = tree.root().expect("root");
    let stack = child(&tree, root, "stack");
    let panel = child(&tree, stack, "panel");
    place(&mut tree, stack, 10.0, 10.0, 60.0, 40.0);
    place(&mut tree, panel, 0.0, 0.0, 60.0, 40.0);
    settle(&mut tree);
    let frame = paint(&mut tree, &mut PaintState::new());
    let mut s = Surface::new(100, 60, 1.0);
    let b = s.bounds();
    painter().paint(&frame.list, &mut s, &[b]);
    assert_eq!(
        s.pixel(10, 10),
        [BACK.r, BACK.g, BACK.b, 255],
        "the corner shows what is under the card"
    );
    assert_eq!(s.pixel(40, 30), [fill.r, fill.g, fill.b, 255]);
    assert_eq!(
        s.pixel(40, 11),
        [fill.r, fill.g, fill.b, 255],
        "straight along the edge, inside it"
    );
    assert_ne!(
        s.pixel(40, 10),
        s.pixel(40, 11),
        "the card's edge stays drawn"
    );
}
