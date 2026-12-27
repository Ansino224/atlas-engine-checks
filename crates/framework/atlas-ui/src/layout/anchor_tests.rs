//! Anchors and the safe-area insets of the surface.

use crate::errors::INVALID_CONSTRAINT;
use crate::layout::test_support::{abs, assert_rect, at, boxed};
use crate::layout::{
    Anchor, Direction, LayoutInputError, LayoutStyle, LayoutSurface, Len, NoMeasure, Position,
    SafeArea,
};
use crate::{Decl, UiTree};

fn hud(anchor: Anchor, w: f32, h: f32, surface: LayoutSurface) -> UiTree {
    let decl = boxed("root").child(boxed("flow")).child(boxed("hud"));
    let mut tree = UiTree::new();
    tree.reconcile(&decl).unwrap();
    tree.set_layout_surface(surface).unwrap();
    let mut style = LayoutStyle::column().sized(Len::Px(w), Len::Px(h));
    style.position = Position::Anchor(anchor);
    if w == 0.0 {
        style.width = Len::Auto;
    }
    let node = at(&tree, &["root", "hud"]);
    tree.set_layout_style(node, style).unwrap();
    let flow = at(&tree, &["root", "flow"]);
    tree.set_layout_style(flow, LayoutStyle::column().grow(1.0))
        .unwrap();
    tree.layout_pass(&mut NoMeasure).unwrap();
    tree
}

fn surface() -> LayoutSurface {
    LayoutSurface {
        width: 400.0,
        height: 300.0,
        ..LayoutSurface::default()
    }
}

#[test]
fn anchors_resolve_against_the_parent_and_the_safe_area() {
    let tree = hud(
        Anchor::at(Len::Px(10.0), Len::Px(20.0)),
        50.0,
        30.0,
        surface(),
    );
    assert_rect(abs(&tree, &["root", "hud"]), [10.0, 20.0, 50.0, 30.0]);
    // Pinned to the bottom right corner.
    let corner = Anchor::corner(Len::Px(10.0), Len::Px(10.0));
    let tree = hud(corner, 80.0, 40.0, surface());
    assert_rect(abs(&tree, &["root", "hud"]), [310.0, 250.0, 80.0, 40.0]);
    // Both sides set: the width is what is left.
    let mut both = Anchor::at(Len::Px(10.0), Len::Px(0.0));
    both.end = Len::Px(10.0);
    let tree = hud(both, 0.0, 20.0, surface());
    assert_rect(abs(&tree, &["root", "hud"]), [10.0, 0.0, 380.0, 20.0]);
    // A safe area moves the root and with it every anchor.
    let safe = LayoutSurface {
        safe_area: SafeArea {
            start: 20.0,
            end: 10.0,
            top: 30.0,
            bottom: 0.0,
        },
        ..surface()
    };
    let tree = hud(Anchor::at(Len::Px(0.0), Len::Px(0.0)), 50.0, 30.0, safe);
    assert_rect(abs(&tree, &["root"]), [20.0, 30.0, 370.0, 270.0]);
    assert_rect(abs(&tree, &["root", "hud"]), [20.0, 30.0, 50.0, 30.0]);
    let tree = hud(Anchor::corner(Len::Px(0.0), Len::Px(0.0)), 50.0, 30.0, safe);
    assert_rect(abs(&tree, &["root", "hud"]), [340.0, 270.0, 50.0, 30.0]);
}

#[test]
fn a_fraction_and_a_pivot_centre_a_node() {
    let tree = hud(Anchor::centered(), 100.0, 60.0, surface());
    assert_rect(abs(&tree, &["root", "hud"]), [150.0, 120.0, 100.0, 60.0]);
    let bottom_centre = Anchor::at(Len::Pct(0.5), Len::Pct(1.0)).pivot(0.5, 1.0);
    let tree = hud(bottom_centre, 100.0, 60.0, surface());
    assert_rect(abs(&tree, &["root", "hud"]), [150.0, 240.0, 100.0, 60.0]);
}

#[test]
fn an_anchored_node_takes_no_room_from_its_siblings() {
    let tree = hud(
        Anchor::at(Len::Px(10.0), Len::Px(20.0)),
        50.0,
        30.0,
        surface(),
    );
    assert_rect(abs(&tree, &["root", "flow"]), [0.0, 0.0, 400.0, 300.0]);
}

#[test]
fn start_and_the_safe_area_follow_the_reading_direction() {
    let rtl = LayoutSurface {
        direction: Direction::Rtl,
        safe_area: SafeArea {
            start: 20.0,
            end: 10.0,
            top: 0.0,
            bottom: 0.0,
        },
        ..surface()
    };
    let tree = hud(Anchor::at(Len::Px(5.0), Len::Px(0.0)), 50.0, 30.0, rtl);
    // The start side is the right one: the safe area of 20 is on the right, the root is 10..380.
    assert_rect(abs(&tree, &["root"]), [10.0, 0.0, 370.0, 300.0]);
    assert_rect(abs(&tree, &["root", "hud"]), [325.0, 0.0, 50.0, 30.0]);
    // The pivot is applied before the mirror.
    let tree = hud(
        Anchor::at(Len::Px(100.0), Len::Px(0.0)).pivot(1.0, 0.0),
        50.0,
        30.0,
        LayoutSurface {
            direction: Direction::Rtl,
            ..surface()
        },
    );
    assert_rect(abs(&tree, &["root", "hud"]), [300.0, 0.0, 50.0, 30.0]);
}

#[test]
fn an_anchor_that_is_not_valid_is_refused() {
    let mut tree = UiTree::new();
    tree.reconcile(&Decl::named("root", crate::NodeKind::Container))
        .unwrap();
    let root = tree.root().unwrap();
    let mut style = LayoutStyle::column();
    style.position = Position::Anchor(Anchor::at(Len::Px(0.0), Len::Px(0.0)).pivot(f32::NAN, 0.0));
    match tree.set_layout_style(root, style) {
        Err(LayoutInputError::Invalid(e)) => assert_eq!(e.code(), INVALID_CONSTRAINT.code),
        other => panic!("{other:?}"),
    }
    let bad = LayoutSurface {
        safe_area: SafeArea {
            start: -1.0,
            ..SafeArea::default()
        },
        ..surface()
    };
    assert!(tree.set_layout_surface(bad).is_err());
}
