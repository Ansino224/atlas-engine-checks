//! Splits: golden rectangles, exact physical sums, divider drags that keep the minimum sizes.

#![expect(
    clippy::float_cmp,
    reason = "the expected rectangles are whole pixels and sums of 1/64: exact on purpose"
)]

use crate::containers::split::{resize_weights, SplitSpec};
use crate::layout::test_support::{at, boxed, set};
use crate::layout::{Axis, LayoutSurface, Len, NoMeasure};
use crate::{Decl, LayoutStyle, NodeKind, UiTree};

/// A split of three panes and two dividers named a, d0, b, d1, c.
pub(super) fn split_tree(width: f32, scale: f32, spec: &SplitSpec, weights: &[f32]) -> UiTree {
    let decl = boxed("root").child(
        Decl::named("split", NodeKind::Split)
            .child(boxed("a"))
            .child(boxed("d0"))
            .child(boxed("b"))
            .child(boxed("d1"))
            .child(boxed("c")),
    );
    let mut tree = UiTree::new();
    tree.reconcile(&decl).unwrap();
    tree.set_layout_surface(LayoutSurface {
        width,
        height: 100.0,
        scale,
        ..LayoutSurface::default()
    })
    .unwrap();
    let node = at(&tree, &["root", "split"]);
    set(
        &mut tree,
        &["root", "split"],
        LayoutStyle::row().sized(Len::Px(width), Len::Px(100.0)),
    );
    if !weights.is_empty() {
        tree.set_split_weights(node, weights).unwrap();
    }
    tree.apply_split(node, spec).unwrap();
    tree.layout_pass(&mut NoMeasure).unwrap();
    tree
}

pub(super) fn spec(min: f32) -> SplitSpec {
    SplitSpec {
        axis: Axis::Row,
        divider: 4.0,
        min: vec![min; 3],
    }
}

fn xw(tree: &UiTree, name: &str) -> [f32; 2] {
    let r = tree
        .layout_abs_rect(at(tree, &["root", "split", name]))
        .unwrap();
    [r.x, r.w]
}

#[test]
fn equal_weights_share_the_room_after_the_dividers() {
    let tree = split_tree(308.0, 1.0, &spec(10.0), &[]);
    assert_eq!(xw(&tree, "a"), [0.0, 100.0]);
    assert_eq!(xw(&tree, "d0"), [100.0, 4.0]);
    assert_eq!(xw(&tree, "b"), [104.0, 100.0]);
    assert_eq!(xw(&tree, "d1"), [204.0, 4.0]);
    assert_eq!(xw(&tree, "c"), [208.0, 100.0]);
}

#[test]
fn weights_set_the_pane_sizes() {
    let tree = split_tree(308.0, 1.0, &spec(10.0), &[1.0, 2.0, 1.0]);
    assert_eq!(xw(&tree, "a"), [0.0, 75.0]);
    assert_eq!(xw(&tree, "b"), [79.0, 150.0]);
    assert_eq!(xw(&tree, "c"), [233.0, 75.0]);
}

#[test]
fn a_minimum_size_wins_over_a_small_weight() {
    let tree = split_tree(308.0, 1.0, &spec(50.0), &[1.0, 100.0, 1.0]);
    assert_eq!(xw(&tree, "a"), [0.0, 50.0]);
    assert_eq!(xw(&tree, "b"), [54.0, 200.0]);
    assert_eq!(xw(&tree, "c"), [258.0, 50.0]);
}

#[test]
fn split_weights_sum_exactly_in_physical_pixels() {
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let tree = split_tree(123.0, scale, &spec(8.0), &[1.0, 2.0, 3.0]);
        let split = tree.physical_rect(at(&tree, &["root", "split"])).unwrap();
        let mut edge = 0;
        for name in ["a", "d0", "b", "d1", "c"] {
            let r = tree
                .physical_rect(at(&tree, &["root", "split", name]))
                .unwrap();
            assert_eq!(r.x, edge, "{name} at scale {scale}");
            edge += r.w;
        }
        assert_eq!(edge, split.w, "scale {scale}");
    }
}

#[test]
fn resize_weights_never_breaks_a_minimum() {
    let (sizes, mins) = ([100, 100, 100], [50, 50, 50]);
    assert_eq!(resize_weights(&sizes, &mins, 1, -60), [100.0, 50.0, 150.0]);
    assert_eq!(resize_weights(&sizes, &mins, 1, 1000), [100.0, 150.0, 50.0]);
    assert_eq!(resize_weights(&sizes, &mins, 0, 30), [130.0, 70.0, 100.0]);
    assert_eq!(
        resize_weights(&sizes, &mins, 0, -1000),
        [50.0, 150.0, 100.0]
    );
    // No such divider: nothing moves.
    assert_eq!(resize_weights(&sizes, &mins, 2, 10), [100.0, 100.0, 100.0]);
    // A pane already under its minimum is not pushed further.
    assert_eq!(resize_weights(&[40, 160], &[50, 50], 0, -10), [40.0, 160.0]);
}

#[test]
fn resize_divider_respects_min_sizes() {
    let spec = spec(50.0);
    let mut tree = split_tree(308.0, 1.0, &spec, &[]);
    let node = at(&tree, &["root", "split"]);
    let moves = [
        (0, 30.0, [130.0, 70.0, 100.0]),
        (0, 100.0, [150.0, 50.0, 100.0]),
        (0, -200.0, [50.0, 150.0, 100.0]),
        (1, 500.0, [50.0, 200.0, 50.0]),
    ];
    for (divider, delta, expected) in moves {
        let weights = tree.resize_divider(node, &spec, divider, delta).unwrap();
        assert_eq!(weights, expected);
        assert_eq!(tree.split_weights(node).as_deref(), Some(&expected[..]));
        tree.layout_pass(&mut NoMeasure).unwrap();
        let mut x = 0.0;
        for (name, w) in ["a", "b", "c"].iter().zip(expected) {
            assert_eq!(xw(&tree, name), [x, w]);
            x += w + 4.0;
        }
    }
}

#[test]
fn resize_divider_converts_logical_deltas_at_the_surface_scale() {
    let spec = spec(10.0);
    // 308 logical px at 2.0: 616 physical, dividers 16, panes 200 each.
    let mut tree = split_tree(308.0, 2.0, &spec, &[]);
    let node = at(&tree, &["root", "split"]);
    let weights = tree.resize_divider(node, &spec, 0, 10.0).unwrap();
    assert_eq!(weights, [220.0, 180.0, 200.0]);
}

#[test]
fn a_weight_that_is_not_a_number_is_refused() {
    let spec = spec(10.0);
    let mut tree = split_tree(308.0, 1.0, &spec, &[]);
    let node = at(&tree, &["root", "split"]);
    assert!(tree.set_split_weights(node, &[1.0, f32::NAN, 1.0]).is_err());
    assert!(tree.set_split_weights(node, &[1.0, -1.0, 1.0]).is_err());
}
