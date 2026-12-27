//! The dock model: operations, collapse rules, the text form and its translation to UI nodes.

#![expect(
    clippy::float_cmp,
    reason = "the expected rectangles are whole pixels and sums of 1/64: exact on purpose"
)]

use crate::containers::{DockLayout, DockSide, DockTarget, DockTree};
use crate::errors::{INVALID_CONSTRAINT, LAYOUT_DOCUMENT_DAMAGED, LAYOUT_DOCUMENT_NEWER};
use crate::layout::test_support::{abs, at};
use crate::layout::{LayoutSurface, NoMeasure};
use crate::UiTree;

fn dock(tree: &mut DockTree, panel: &str, target: &str, side: DockSide) {
    tree.dock(panel, DockTarget::Panel(target), side).unwrap();
}

/// A stack of `a` with `b` to its right.
fn ab() -> DockTree {
    let mut tree = DockTree::new();
    tree.dock("a", DockTarget::Root, DockSide::Center).unwrap();
    dock(&mut tree, "b", "a", DockSide::Right);
    tree
}

#[test]
fn docking_a_panel_next_to_another_makes_a_split() {
    let tree = ab();
    assert_eq!(
        tree.to_text(),
        "atlas-dock 2\ndocked\n  split row 1 1\n    stack 0 a\n    stack 0 b\n"
    );
    let mut left = DockTree::new();
    left.dock("a", DockTarget::Root, DockSide::Center).unwrap();
    dock(&mut left, "b", "a", DockSide::Left);
    assert!(left.to_text().contains("stack 0 b\n    stack 0 a\n"));
    let mut top = DockTree::new();
    top.dock("a", DockTarget::Root, DockSide::Center).unwrap();
    dock(&mut top, "b", "a", DockSide::Top);
    assert!(top
        .to_text()
        .contains("split column 1 1\n    stack 0 b\n    stack 0 a"));
}

#[test]
fn docking_on_the_same_axis_joins_the_split_and_halves_the_weight() {
    let mut tree = ab();
    tree.set_weights(&[], &[1.0, 3.0]).unwrap();
    dock(&mut tree, "c", "a", DockSide::Right);
    assert_eq!(
        tree.to_text(),
        "atlas-dock 2\ndocked\n  split row 0.5 0.5 3\n    stack 0 a\n    stack 0 c\n    stack 0 b\n"
    );
}

#[test]
fn docking_on_the_other_axis_nests_a_split_in_the_same_slot() {
    let mut tree = ab();
    tree.set_weights(&[], &[1.0, 3.0]).unwrap();
    dock(&mut tree, "c", "b", DockSide::Bottom);
    assert_eq!(
        tree.to_text(),
        "atlas-dock 2\ndocked\n  split row 1 3\n    stack 0 a\n    split column 1 1\n      stack 0 b\n      stack 0 c\n"
    );
}

#[test]
fn docking_in_the_centre_adds_a_tab_and_activates_it() {
    let mut tree = ab();
    dock(&mut tree, "c", "a", DockSide::Center);
    assert!(tree.to_text().contains("stack 1 a c\n"));
    // Docking on the edge of the whole window.
    tree.dock("d", DockTarget::Root, DockSide::Bottom).unwrap();
    assert!(tree
        .to_text()
        .starts_with("atlas-dock 2\ndocked\n  split column 1 1\n    split row"));
    tree.validate().unwrap();
}

#[test]
fn closing_the_last_tab_collapses_the_stack() {
    let mut tree = ab();
    tree.close("b").unwrap();
    assert_eq!(tree.to_text(), "atlas-dock 2\ndocked\n  stack 0 a\n");
    tree.close("a").unwrap();
    assert_eq!(tree.to_text(), "atlas-dock 2\n");
    assert!(tree.root().is_none());
    assert_eq!(tree.close("a").unwrap_err().code(), INVALID_CONSTRAINT.code);
}

#[test]
fn a_split_left_with_one_child_is_replaced_and_equal_axes_merge() {
    // row [a, column [b, row [c, d]]]
    let mut tree = ab();
    dock(&mut tree, "c", "b", DockSide::Bottom);
    dock(&mut tree, "d", "c", DockSide::Right);
    tree.set_weights(&[], &[1.0, 2.0]).unwrap();
    assert!(tree.to_text().contains("split row 1 2\n    stack 0 a\n    split column 1 1\n      stack 0 b\n      split row 1 1\n"));
    tree.close("b").unwrap();
    // The column keeps one child (the inner row), takes its place and merges into the outer row.
    assert_eq!(
        tree.to_text(),
        "atlas-dock 2\ndocked\n  split row 1 1 1\n    stack 0 a\n    stack 0 c\n    stack 0 d\n"
    );
    tree.validate().unwrap();
}

#[test]
fn closing_a_tab_keeps_the_active_one_right() {
    let mut tree = DockTree::new();
    for p in ["a", "b", "c", "d"] {
        tree.dock(p, DockTarget::Root, DockSide::Center).unwrap();
    }
    assert!(tree.to_text().contains("stack 3 a b c d"));
    tree.activate_tab("b").unwrap();
    tree.close("a").unwrap();
    assert!(tree.to_text().contains("stack 0 b c d"));
    tree.close("b").unwrap();
    assert!(tree.to_text().contains("stack 0 c d"));
    tree.activate_tab("d").unwrap();
    tree.close("d").unwrap();
    assert!(tree.to_text().contains("stack 0 c\n"));
}

#[test]
fn move_tab_reorders_and_moves_between_stacks() {
    let mut tree = DockTree::new();
    for p in ["a", "b", "c"] {
        tree.dock(p, DockTarget::Root, DockSide::Center).unwrap();
    }
    tree.move_tab("a", "c", 2).unwrap();
    assert!(tree.to_text().contains("stack 2 b c a\n"));
    tree.move_tab("a", "b", 0).unwrap();
    assert!(tree.to_text().contains("stack 0 a b c\n"));
    dock(&mut tree, "x", "a", DockSide::Right);
    tree.move_tab("b", "x", 9).unwrap();
    assert!(tree.to_text().contains("stack 0 a c\n    stack 1 x b\n"));
    assert_eq!(
        tree.move_tab("zz", "a", 0).unwrap_err().code(),
        INVALID_CONSTRAINT.code
    );
}

#[test]
fn floating_a_panel_leaves_the_tree_and_docking_brings_it_back() {
    let mut tree = ab();
    tree.float("b").unwrap();
    assert_eq!(
        tree.to_text(),
        "atlas-dock 2\ndocked\n  stack 0 a\nfloat 0 0 0 0\n  stack 0 b\n"
    );
    tree.set_float_rect("b", [10.0, 20.5, 300.0, 200.0])
        .unwrap();
    assert!(tree.to_text().contains("float 10 20.5 300 200\n"));
    dock(&mut tree, "b", "a", DockSide::Center);
    assert!(tree.floating().is_empty());
    tree.float("a").unwrap();
    assert!(tree.root().is_some());
    tree.validate().unwrap();
}

#[test]
fn a_panel_cannot_be_docked_on_itself_and_an_id_must_be_a_token() {
    let mut tree = ab();
    let err = tree
        .dock("a", DockTarget::Panel("a"), DockSide::Left)
        .unwrap_err();
    assert_eq!(err.code(), INVALID_CONSTRAINT.code);
    for bad in ["", "two words", "line\nbreak"] {
        assert!(tree
            .dock(bad, DockTarget::Panel("a"), DockSide::Left)
            .is_err());
    }
    assert!(tree
        .dock("x", DockTarget::Panel("nobody"), DockSide::Left)
        .is_err());
    assert_eq!(tree.panels().len(), 2);
}

#[test]
fn dock_tree_text_round_trip_is_exact() {
    let mut tree = ab();
    dock(&mut tree, "c", "b", DockSide::Bottom);
    dock(&mut tree, "d", "a", DockSide::Center);
    tree.dock("e", DockTarget::Root, DockSide::Left).unwrap();
    tree.set_weights(&[2], &[1.0, 1.0 / 3.0]).unwrap();
    tree.float("c").unwrap();
    tree.set_float_rect("c", [0.1, 2.0, 3.25, 4.0e3]).unwrap();
    let text = tree.to_text();
    let back = DockTree::from_text(&text).unwrap();
    assert_eq!(back, tree);
    assert_eq!(back.to_text(), text);
    let empty = DockTree::new();
    assert_eq!(DockTree::from_text(&empty.to_text()).unwrap(), empty);
}

#[test]
fn a_newer_layout_version_is_refused_with_a_coded_error() {
    let err = DockTree::from_text("atlas-dock 3\n").unwrap_err();
    assert_eq!(err.code(), LAYOUT_DOCUMENT_NEWER.code);
}

#[test]
fn damaged_text_is_refused_with_a_coded_error() {
    let cases = [
        "",
        "nonsense",
        "atlas-dock x\n",
        "atlas-dock 1\ndocked\n",
        "atlas-dock 1\ndocked\n  stack 0\n",
        "atlas-dock 1\ndocked\n  stack 2 a b\n",
        "atlas-dock 1\ndocked\n  split row 1\n    stack 0 a\n",
        "atlas-dock 1\ndocked\n  split row 1 1\n    stack 0 a\n",
        "atlas-dock 1\ndocked\n  split row 1 -1\n    stack 0 a\n    stack 0 b\n",
        "atlas-dock 1\ndocked\n  split row 1 NaN\n    stack 0 a\n    stack 0 b\n",
        "atlas-dock 1\ndocked\n  split row 1 1\n    stack 0 a\n    stack 0 a\n",
        "atlas-dock 1\ndocked\n  stack 0 a\ndocked\n  stack 0 b\n",
        "atlas-dock 1\nfloat 1 2 3\n  stack 0 a\n",
        "atlas-dock 1\ndocked\n  stack 0 a\n  stack 0 b\n",
    ];
    for text in cases {
        let err = DockTree::from_text(text).unwrap_err();
        assert_eq!(err.code(), LAYOUT_DOCUMENT_DAMAGED.code, "{text:?}");
    }
    // Deep nesting is refused, not recursed into without bound.
    let mut deep = String::from("atlas-dock 1\ndocked\n");
    for i in 0..500 {
        deep.push_str(&" ".repeat(2 + 2 * i));
        deep.push_str("split row 1 1\n");
    }
    assert!(DockTree::from_text(&deep).is_err());
}

#[test]
fn the_dock_tree_becomes_ui_nodes_and_rectangles() {
    let mut dock_tree = ab();
    dock_tree.set_weights(&[], &[1.0, 3.0]).unwrap();
    dock(&mut dock_tree, "x", "a", DockSide::Center);
    let mut tree = UiTree::new();
    tree.reconcile(&dock_tree.decl("dock").unwrap()).unwrap();
    tree.set_layout_surface(LayoutSurface {
        width: 1000.0,
        height: 600.0,
        ..LayoutSurface::default()
    })
    .unwrap();
    dock_tree
        .apply(
            &mut tree,
            &DockLayout {
                divider: 4.0,
                min_pane: 96.0,
                min_height: 96.0,
                inset: 0.0,
            },
        )
        .unwrap();
    tree.layout_pass(&mut NoMeasure).unwrap();
    let r = |path: &[&str]| {
        let r = abs(&tree, path);
        [r.x, r.y, r.w, r.h]
    };
    assert_eq!(r(&["dock", "p0"]), [0.0, 0.0, 249.0, 600.0]);
    assert_eq!(r(&["dock", "d0"]), [249.0, 0.0, 4.0, 600.0]);
    assert_eq!(r(&["dock", "p1"]), [253.0, 0.0, 747.0, 600.0]);
    // The active tab fills its stack; the other one is hidden.
    assert_eq!(r(&["dock", "p0", "x"]), [0.0, 0.0, 249.0, 600.0]);
    assert!(!tree.is_visible(at(&tree, &["dock", "p0", "a"])).unwrap());
    assert!(tree.is_visible(at(&tree, &["dock", "p0", "x"])).unwrap());
    // Floating windows have their own declaration.
    assert!(dock_tree.floating_decl(0, "float").is_none());
}

#[test]
fn a_stack_keeps_its_panels_inside_its_inset() {
    let dock_tree = ab();
    let mut tree = UiTree::new();
    tree.reconcile(&dock_tree.decl("dock").unwrap()).unwrap();
    tree.set_layout_surface(LayoutSurface {
        width: 1000.0,
        height: 600.0,
        ..LayoutSurface::default()
    })
    .unwrap();
    let layout = DockLayout {
        divider: 4.0,
        min_pane: 96.0,
        min_height: 96.0,
        inset: 1.0,
    };
    dock_tree.apply(&mut tree, &layout).unwrap();
    tree.layout_pass(&mut NoMeasure).unwrap();
    let r = |path: &[&str]| {
        let r = abs(&tree, path);
        [r.x, r.y, r.w, r.h]
    };
    assert_eq!(r(&["dock", "p0"]), [0.0, 0.0, 498.0, 600.0]);
    assert_eq!(r(&["dock", "p0", "a"]), [1.0, 1.0, 496.0, 598.0]);
    assert_eq!(r(&["dock", "p1", "b"]), [503.0, 1.0, 496.0, 598.0]);
}

#[test]
fn applying_a_dock_tree_that_does_not_match_the_nodes_is_an_error() {
    let dock_tree = ab();
    let mut tree = UiTree::new();
    tree.reconcile(&ab().decl("dock").unwrap()).unwrap();
    let mut other = ab();
    other.close("b").unwrap();
    assert!(other.apply(&mut tree, &DockLayout::default()).is_err());
    assert!(dock_tree.apply(&mut tree, &DockLayout::default()).is_ok());
}

#[test]
fn a_dock_below_the_root_is_applied_at_its_node() {
    use crate::{Decl, NodeKind};
    let dock_tree = ab();
    let mut tree = UiTree::new();
    let root = Decl::named("window", NodeKind::Panel).child(dock_tree.decl("dock").unwrap());
    tree.reconcile(&root).unwrap();
    let dock = tree.children(tree.root().unwrap()).next().unwrap();
    let mut other = ab();
    other.close("b").unwrap();
    assert!(other
        .apply_at(&mut tree, dock, &DockLayout::default())
        .is_err());
    assert!(DockTree::new()
        .apply_at(&mut tree, dock, &DockLayout::default())
        .is_err());
    dock_tree
        .apply_at(&mut tree, dock, &DockLayout::default())
        .unwrap();
    let pane = tree.children(dock).next().unwrap();
    assert!(tree.layout_style(pane).unwrap().grow > 0.0);
}

#[test]
fn the_splits_of_a_dock_have_the_room_of_what_they_hold() {
    let mut dock = DockTree::new();
    for (panel, target, side) in [
        ("a", DockTarget::Root, DockSide::Center),
        ("b", DockTarget::Panel("a"), DockSide::Right),
        ("c", DockTarget::Panel("b"), DockSide::Bottom),
        ("d", DockTarget::Panel("c"), DockSide::Right),
    ] {
        dock.dock(panel, target, side).unwrap();
    }
    let mut tree = UiTree::new();
    tree.reconcile(&dock.decl("dock").unwrap()).unwrap();
    let layout = DockLayout {
        divider: 6.0,
        min_pane: 100.0,
        min_height: 100.0,
        inset: 0.0,
    };
    let splits = dock.splits(&tree, tree.root().unwrap(), &layout);
    let got: Vec<_> = splits
        .iter()
        .map(|s| (s.path.as_slice(), s.spec.min.as_slice()))
        .collect();
    // `b` over the row of `c` and `d`: the column needs the row's two panes and their divider.
    assert_eq!(
        got,
        [
            (&[][..], &[100.0, 206.0][..]),
            (&[1], &[100.0, 100.0]),
            (&[1, 1], &[100.0, 100.0]),
        ]
    );
    for s in splits {
        dock.set_weights(&s.path, &[1.0, 3.0]).unwrap();
    }
}
