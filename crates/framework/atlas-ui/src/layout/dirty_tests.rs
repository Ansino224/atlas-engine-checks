//! The layout pass: what it recomputes, the measure hook, determinism and the coded error.

use atlas_ui_style::tokens::Space;

use crate::errors::INVALID_CONSTRAINT;
use crate::layout::test_support::{abs, assert_rect, at, boxed, rel, set, text, tree_in, FakeText};
use crate::layout::{
    Align, Container, Edges, LayoutInputError, LayoutStyle, LayoutSurface, Len, NoMeasure, Track,
};
use crate::{Decl, Dirty, UiTree};

/// Two panels of two labels each, in a column.
fn panels() -> Decl {
    let panel = |name: &str| {
        boxed(name)
            .child(text("one", "hello"))
            .child(text("two", "hello world"))
    };
    boxed("root").child(panel("left")).child(panel("right"))
}

fn start_aligned(mut style: LayoutStyle) -> LayoutStyle {
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Start;
    }
    style
}

fn laid_out(decl: &Decl) -> UiTree {
    let mut tree = tree_in(decl, 400.0, 300.0);
    set(&mut tree, &["root"], start_aligned(LayoutStyle::row()));
    for panel in ["left", "right"] {
        set(
            &mut tree,
            &["root", panel],
            start_aligned(LayoutStyle::column()),
        );
    }
    tree.layout_pass(&mut FakeText::default()).unwrap();
    tree
}

fn live_slots(tree: &UiTree) -> Vec<crate::UiNode> {
    let mut all = Vec::new();
    let mut stack: Vec<_> = tree.root().into_iter().collect();
    while let Some(n) = stack.pop() {
        all.push(n);
        stack.extend(tree.children(n));
    }
    all
}

#[test]
fn only_dirty_layout_nodes_are_recomputed_and_the_bit_is_cleared() {
    let mut tree = tree_in(&panels(), 400.0, 300.0);
    set(&mut tree, &["root"], start_aligned(LayoutStyle::row()));
    for panel in ["left", "right"] {
        set(
            &mut tree,
            &["root", panel],
            start_aligned(LayoutStyle::column()),
        );
    }
    let first = tree.layout_pass(&mut FakeText::default()).unwrap();
    assert_eq!(
        first.synced, 7,
        "every new node is given to the engine once"
    );
    assert!(first.computed);
    for node in live_slots(&tree) {
        assert!(
            !tree.dirty(node).unwrap().contains(Dirty::LAYOUT),
            "bit cleared"
        );
    }
    // Nothing changed: nothing is synced, the engine does not compute, nothing is read.
    let idle = tree.layout_pass(&mut FakeText::default()).unwrap();
    assert_eq!((idle.synced, idle.read, idle.computed), (0, 0, false));

    // One style changed: that node alone is synced, and the result of its siblings follows.
    let before = abs(&tree, &["root", "right"]);
    let mut wide = start_aligned(LayoutStyle::column()).sized(Len::Px(200.0), Len::Auto);
    wide.shrink = 0.0;
    set(&mut tree, &["root", "left"], wide);
    let stats = tree.layout_pass(&mut FakeText::default()).unwrap();
    assert_eq!(stats.synced, 1);
    assert!(stats.computed);
    let after = abs(&tree, &["root", "right"]);
    assert_rect(before, [88.0, 0.0, 88.0, 32.0]);
    assert_rect(after, [200.0, 0.0, 88.0, 32.0]);
    assert!(!tree
        .dirty(at(&tree, &["root", "left"]))
        .unwrap()
        .contains(Dirty::LAYOUT));
}

#[test]
fn a_leaf_measure_callback_decides_the_size_of_a_leaf() {
    let mut tree = laid_out(&panels());
    // 5 and 11 characters at 8 px, one line of 16 px each.
    assert_rect(abs(&tree, &["root", "left", "one"]), [0.0, 0.0, 40.0, 16.0]);
    assert_rect(
        rel(&tree, &["root", "left", "two"]),
        [0.0, 16.0, 88.0, 16.0],
    );

    // A text change reaches the measure hook and moves what follows it.
    let one = at(&tree, &["root", "left", "one"]);
    let mut changed = panels();
    changed.children[0].children[0].text = "hello hello hello".into();
    tree.reconcile(&changed).unwrap();
    assert!(tree.dirty(one).unwrap().contains(Dirty::LAYOUT));
    tree.layout_pass(&mut FakeText::default()).unwrap();
    assert_rect(
        abs(&tree, &["root", "left", "one"]),
        [0.0, 0.0, 17.0 * 8.0, 16.0],
    );

    // A definite narrow width wraps: 5-letter words at 40 px make two lines.
    let mut narrow = tree_in(&boxed("root").child(text("t", "hello world")), 40.0, 100.0);
    narrow.layout_pass(&mut FakeText::default()).unwrap();
    assert_rect(abs(&narrow, &["root", "t"]), [0.0, 0.0, 40.0, 32.0]);

    // Without a measurer the leaf is empty.
    let mut empty = tree_in(&boxed("root").child(text("t", "hello")), 100.0, 100.0);
    set(&mut empty, &["root"], LayoutStyle::row());
    empty.layout_pass(&mut NoMeasure).unwrap();
    assert_rect(abs(&empty, &["root", "t"]), [0.0, 0.0, 0.0, 100.0]);
}

#[test]
fn the_engine_cache_spares_what_did_not_change() {
    let mut tree = laid_out(&panels());
    let right_one = at(&tree, &["root", "right", "one"]);
    let right_two = at(&tree, &["root", "right", "two"]);
    let mut changed = panels();
    changed.children[0].children[1].text = "hello brave new world".into();
    tree.reconcile(&changed).unwrap();
    let mut measurer = FakeText::default();
    tree.layout_pass(&mut measurer).unwrap();
    assert!(!measurer.calls.is_empty());
    assert!(
        !measurer.calls.contains(&right_one) && !measurer.calls.contains(&right_two),
        "the untouched panel was measured again"
    );
}

#[test]
fn a_new_scale_or_size_is_read_back_without_a_new_style() {
    let mut tree = laid_out(&panels());
    tree.set_layout_surface(LayoutSurface {
        width: 400.0,
        height: 300.0,
        scale: 2.0,
        direction: crate::layout::Direction::Ltr,
        ..LayoutSurface::default()
    })
    .unwrap();
    let stats = tree.layout_pass(&mut FakeText::default()).unwrap();
    assert!(
        !stats.computed,
        "the scale does not change the logical layout"
    );
    let node = at(&tree, &["root", "left", "one"]);
    assert_eq!(tree.physical_rect(node).map(|r| (r.w, r.h)), Some((80, 32)));
}

#[test]
fn the_layout_is_bit_identical_on_repeated_runs() {
    let decl = Decl::named("root", crate::NodeKind::Panel)
        .child(boxed("grid").children((0..9).map(|i| text(&format!("cell{i}"), "some words here"))))
        .child(boxed("strip").children((0..5).map(|i| boxed(&format!("s{i}")))));
    let snapshot = |tree: &UiTree| -> Vec<([u32; 4], [u32; 4], crate::layout::PhysRect)> {
        live_slots(tree)
            .into_iter()
            .map(|n| {
                (
                    tree.layout_rect(n).unwrap().bits(),
                    tree.layout_abs_rect(n).unwrap().bits(),
                    tree.physical_rect(n).unwrap(),
                )
            })
            .collect()
    };
    let build = || {
        let mut tree = tree_in(&decl, 333.0, 217.0);
        let mut grid = LayoutStyle::grid(
            vec![Track::Fr(1.0), Track::Fr(1.0), Track::Fr(1.0)],
            vec![Track::Auto; 3],
        );
        grid.padding = Edges::all(Len::Space(Space::Sm));
        set(&mut tree, &["root"], LayoutStyle::column());
        set(&mut tree, &["root", "grid"], grid);
        let mut strip = LayoutStyle::row();
        if let Container::Stack(s) = &mut strip.container {
            s.wrap = true;
            s.gap = Len::Px(3.7);
        }
        set(&mut tree, &["root", "strip"], strip);
        for i in 0..5 {
            set(
                &mut tree,
                &["root", "strip", &format!("s{i}")],
                LayoutStyle::column().sized(Len::Px(41.3 + i as f32), Len::Px(9.1)),
            );
        }
        tree.layout_pass(&mut FakeText::default()).unwrap();
        tree
    };
    let (a, b) = (build(), build());
    assert_eq!(snapshot(&a), snapshot(&b), "two runs of the same tree");
    let mut again = build();
    let first = snapshot(&again);
    again.layout_pass(&mut FakeText::default()).unwrap();
    assert_eq!(first, snapshot(&again), "a second pass changes nothing");
}

#[test]
fn an_invalid_constraint_is_a_coded_error() {
    let mut tree = tree_in(&boxed("root").child(boxed("a")), 100.0, 100.0);
    let node = at(&tree, &["root", "a"]);
    let mut bad = LayoutStyle::column();
    bad.min_width = Len::Px(100.0);
    bad.max_width = Len::Px(50.0);
    let negative = LayoutStyle::column().sized(Len::Px(-1.0), Len::Auto);
    let mut auto_pad = LayoutStyle::column();
    auto_pad.padding = Edges::all(Len::Auto);
    let mut no_span = LayoutStyle::column();
    no_span.row.span = 0;
    for style in [bad, negative, auto_pad, no_span] {
        let before = tree.layout_style(node).cloned();
        match tree.set_layout_style(node, style) {
            Err(LayoutInputError::Invalid(e)) => assert_eq!(e.code(), INVALID_CONSTRAINT.code),
            other => panic!("expected ATL-UI-0004, got {other:?}"),
        }
        assert_eq!(
            tree.layout_style(node).cloned(),
            before,
            "the node is unchanged"
        );
    }
    let mut stale = tree_in(&boxed("root").child(boxed("a")), 10.0, 10.0);
    let gone = at(&stale, &["root", "a"]);
    stale.reconcile(&boxed("root")).unwrap();
    assert!(matches!(
        stale.set_layout_style(gone, LayoutStyle::row()),
        Err(LayoutInputError::Stale(_))
    ));
    for scale in [0.0, -1.0, f32::NAN] {
        let surface = LayoutSurface {
            scale,
            ..LayoutSurface::default()
        };
        assert_eq!(
            tree.set_layout_surface(surface).unwrap_err().code(),
            INVALID_CONSTRAINT.code
        );
    }
}
