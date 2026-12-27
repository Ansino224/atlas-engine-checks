//! Scroll viewports: clamping, snapping, state kept by key, scroll into view, clipping.

#![expect(
    clippy::float_cmp,
    reason = "the expected rectangles are whole pixels and sums of 1/64: exact on purpose"
)]

use crate::layout::test_support::{abs, at, boxed, set, tree_in};
use crate::layout::{LayoutSurface, Len, NoMeasure, Rect, Size};
use crate::{Decl, LayoutStyle, NodeKind, UiTree};

/// A 100x100 viewport holding three 60 px rows (content 100x180) in a 200x200 surface.
pub(super) fn scroll_tree(scale: f32, rows: &[&str]) -> UiTree {
    let mut tree = UiTree::new();
    frame(&mut tree, scale, rows);
    tree
}

pub(super) fn frame(tree: &mut UiTree, scale: f32, rows: &[&str]) {
    let decl = boxed("root")
        .child(Decl::named("scroll", NodeKind::Scroll).children(rows.iter().map(|r| boxed(r))));
    tree.reconcile(&decl).unwrap();
    tree.set_layout_surface(LayoutSurface {
        width: 200.0,
        height: 200.0,
        scale,
        ..LayoutSurface::default()
    })
    .unwrap();
    set(
        tree,
        &["root", "scroll"],
        LayoutStyle::column().sized(Len::Px(100.0), Len::Px(100.0)),
    );
    for r in rows {
        let mut row = LayoutStyle::column().sized(Len::Auto, Len::Px(60.0));
        row.shrink = 0.0;
        set(tree, &["root", "scroll", r], row);
    }
    tree.layout_pass(&mut NoMeasure).unwrap();
}

#[test]
fn the_content_is_the_extent_of_the_children() {
    let tree = scroll_tree(1.0, &["a", "b", "c"]);
    let node = at(&tree, &["root", "scroll"]);
    assert_eq!(tree.scroll_content(node), Some(Size { w: 100.0, h: 180.0 }));
    assert_eq!(tree.scroll_max(node), Some([0.0, 80.0]));
}

#[test]
fn scroll_offset_is_clamped_to_the_content() {
    let mut tree = scroll_tree(1.0, &["a", "b", "c"]);
    let node = at(&tree, &["root", "scroll"]);
    assert_eq!(tree.scroll_to(node, [0.0, 500.0]), Some([0.0, 80.0]));
    assert_eq!(tree.scroll_to(node, [-5.0, -9.0]), Some([0.0, 0.0]));
    assert_eq!(tree.scroll_to(node, [30.0, 40.0]), Some([0.0, 40.0]));
    assert_eq!(tree.scroll_by(node, [0.0, 100.0]), Some([0.0, 80.0]));
    assert_eq!(tree.scroll_by(node, [0.0, -30.0]), Some([0.0, 50.0]));
    assert_eq!(tree.scroll_offset(node), Some([0.0, 50.0]));
}

#[test]
fn the_offset_is_snapped_to_a_physical_pixel() {
    let mut tree = scroll_tree(1.5, &["a", "b", "c"]);
    let node = at(&tree, &["root", "scroll"]);
    assert_eq!(tree.scroll_to(node, [0.0, 10.1]), Some([0.0, 10.0]));
    assert_eq!(tree.scroll_to(node, [0.0, 10.4]), Some([0.0, 16.0 / 1.5]));
    // The end of the content is not always on the grid: the offset never passes it.
    let max = tree.scroll_max(node).unwrap()[1];
    let end = tree.scroll_to(node, [0.0, 1.0e6]).unwrap()[1];
    assert!(end <= max && max - end < 1.0 / 1.5, "{end} of {max}");
}

#[test]
fn scroll_state_survives_a_reconcile_by_key() {
    let mut tree = scroll_tree(1.0, &["a", "b", "c"]);
    let node = at(&tree, &["root", "scroll"]);
    tree.scroll_to(node, [0.0, 50.0]);
    frame(&mut tree, 1.0, &["c", "a", "b"]);
    let node = at(&tree, &["root", "scroll"]);
    assert_eq!(tree.scroll_offset(node), Some([0.0, 50.0]));
}

#[test]
fn a_shrinking_content_pulls_the_offset_back() {
    let mut tree = scroll_tree(1.0, &["a", "b", "c"]);
    let node = at(&tree, &["root", "scroll"]);
    tree.scroll_to(node, [0.0, 80.0]);
    frame(&mut tree, 1.0, &["a", "b"]);
    let node = at(&tree, &["root", "scroll"]);
    assert_eq!(tree.scroll_max(node), Some([0.0, 20.0]));
    assert_eq!(tree.scroll_offset(node), Some([0.0, 20.0]));
}

#[test]
fn scroll_into_view_brings_a_child_into_the_viewport() {
    let mut tree = scroll_tree(1.0, &["a", "b", "c"]);
    let node = at(&tree, &["root", "scroll"]);
    let (a, b, c) = (
        at(&tree, &["root", "scroll", "a"]),
        at(&tree, &["root", "scroll", "b"]),
        at(&tree, &["root", "scroll", "c"]),
    );
    // c is at 120..180 in a viewport of 100: the end of the child meets the end of the viewport.
    assert_eq!(tree.scroll_into_view(node, c), Some([0.0, 80.0]));
    // b (60..120) is inside 80..180 only in part: its start meets the start of the viewport.
    assert_eq!(tree.scroll_into_view(node, b), Some([0.0, 60.0]));
    // Already visible: nothing moves.
    assert_eq!(tree.scroll_into_view(node, b), Some([0.0, 60.0]));
    assert_eq!(tree.scroll_into_view(node, a), Some([0.0, 0.0]));
    tree.scroll_to(node, [0.0, 0.0]);
    assert_eq!(tree.scroll_into_view(node, b), Some([0.0, 20.0]));
    // A node that is not inside the viewport node is refused.
    let root = tree.root().unwrap();
    assert_eq!(tree.scroll_into_view(node, root), None);
}

#[test]
fn the_clip_is_the_viewport_and_children_move_with_the_offset() {
    let mut tree = scroll_tree(1.0, &["a", "b", "c"]);
    let node = at(&tree, &["root", "scroll"]);
    let b = at(&tree, &["root", "scroll", "b"]);
    tree.scroll_to(node, [0.0, 50.0]);
    assert_eq!(
        tree.clip_rect(node),
        Some(Rect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0
        })
    );
    assert_eq!(
        tree.scrolled_rect(b),
        Some(Rect {
            x: 0.0,
            y: 10.0,
            w: 100.0,
            h: 60.0
        })
    );
    // The layout rectangle itself is the unscrolled one.
    assert_eq!(abs(&tree, &["root", "scroll", "b"]).y, 60.0);
}

#[test]
fn a_surface_of_zero_size_scrolls_nowhere() {
    let decl = boxed("root").child(Decl::named("scroll", NodeKind::Scroll));
    let mut tree = tree_in(&decl, 0.0, 0.0);
    tree.layout_pass(&mut NoMeasure).unwrap();
    let node = at(&tree, &["root", "scroll"]);
    assert_eq!(tree.scroll_to(node, [9.0, 9.0]), Some([0.0, 0.0]));
}

/// A 100x100 viewport holding rows of these heights.
fn tall_tree(heights: &[f32]) -> UiTree {
    let names = ["a", "b", "c"];
    let mut tree = scroll_tree(1.0, &names[..heights.len()]);
    for (name, h) in names.iter().zip(heights) {
        let mut row = LayoutStyle::column().sized(Len::Auto, Len::Px(*h));
        row.shrink = 0.0;
        set(&mut tree, &["root", "scroll", name], row);
    }
    tree.layout_pass(&mut NoMeasure).unwrap();
    tree
}

#[test]
fn the_offset_never_passes_an_end_that_is_not_on_the_pixel_grid() {
    let mut tree = tall_tree(&[60.5, 60.5, 60.5]);
    let node = at(&tree, &["root", "scroll"]);
    assert_eq!(tree.scroll_max(node), Some([0.0, 81.5]));
    // 81.5 rounds up to 82 on the grid; the offset stops at the last whole pixel inside.
    assert_eq!(tree.scroll_to(node, [0.0, 81.5]), Some([0.0, 81.0]));
}

#[test]
fn a_child_taller_than_the_viewport_is_aligned_to_its_start() {
    let mut tree = tall_tree(&[60.0, 150.0]);
    let node = at(&tree, &["root", "scroll"]);
    let b = at(&tree, &["root", "scroll", "b"]);
    assert_eq!(tree.scroll_into_view(node, b), Some([0.0, 60.0]));
}
