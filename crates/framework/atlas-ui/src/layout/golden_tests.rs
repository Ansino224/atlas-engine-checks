//! Golden layouts: small trees whose rectangles are worked out by hand from the CSS rules
//! (border-box sizes, `align-content: flex-start` for wrapped stacks).

use atlas_ui_style::tokens::{Density, Space};

use crate::layout::test_support::{abs, assert_rect, boxed, rel, set, tree_in};
use crate::layout::{
    Align, Container, Direction, Edges, Justify, LayoutStyle, LayoutSurface, Len, NoMeasure,
    PhysRect, Place, Position, Track,
};
use crate::Decl;

fn three(parent: &str) -> Decl {
    boxed(parent)
        .child(boxed("a"))
        .child(boxed("b"))
        .child(boxed("c"))
}

fn row_with(f: impl FnOnce(&mut LayoutStyle)) -> LayoutStyle {
    let mut style = LayoutStyle::row();
    f(&mut style);
    style
}

fn stack_of(style: &mut LayoutStyle) -> &mut crate::layout::Stack {
    match &mut style.container {
        Container::Stack(s) => s,
        Container::Grid(_) => panic!("a stack"),
    }
}

#[test]
fn a_row_distributes_the_free_space_by_grow_factors_exactly() {
    // 300 wide, basis 0: the whole width is free, shared 1 : 2 : 1.
    let mut tree = tree_in(&three("root"), 300.0, 100.0);
    set(&mut tree, &["root"], LayoutStyle::row());
    for (name, grow) in [("a", 1.0), ("b", 2.0), ("c", 1.0)] {
        let mut s = LayoutStyle::column().grow(grow);
        s.basis = Len::Px(0.0);
        set(&mut tree, &["root", name], s);
    }
    tree.layout_pass(&mut NoMeasure).unwrap();
    assert_rect(abs(&tree, &["root", "a"]), [0.0, 0.0, 75.0, 100.0]);
    assert_rect(abs(&tree, &["root", "b"]), [75.0, 0.0, 150.0, 100.0]);
    assert_rect(abs(&tree, &["root", "c"]), [225.0, 0.0, 75.0, 100.0]);

    // Basis 50 each: 200 is free, shared 1 : 3 on top of the basis.
    let mut tree = tree_in(
        &boxed("root").child(boxed("a")).child(boxed("b")),
        300.0,
        100.0,
    );
    set(&mut tree, &["root"], LayoutStyle::row());
    for (name, grow) in [("a", 1.0), ("b", 3.0)] {
        let mut s = LayoutStyle::column().grow(grow);
        s.basis = Len::Px(50.0);
        set(&mut tree, &["root", name], s);
    }
    tree.layout_pass(&mut NoMeasure).unwrap();
    assert_rect(abs(&tree, &["root", "a"]), [0.0, 0.0, 100.0, 100.0]);
    assert_rect(abs(&tree, &["root", "b"]), [100.0, 0.0, 200.0, 100.0]);
}

#[test]
fn a_column_with_gap_and_wrap_breaks_where_the_css_rules_say() {
    // Height 100, items 40 tall with a gap of 10: two fit (40 + 10 + 40 = 90), the third would
    // need 140, so it starts a new line of 50 wide after the gap.
    let decl = boxed("root")
        .child(boxed("c1"))
        .child(boxed("c2"))
        .child(boxed("c3"))
        .child(boxed("c4"));
    let mut tree = tree_in(&decl, 200.0, 100.0);
    let mut root = LayoutStyle::column();
    {
        let s = stack_of(&mut root);
        s.wrap = true;
        s.gap = Len::Px(10.0);
        s.align = Align::Start;
    }
    set(&mut tree, &["root"], root);
    for name in ["c1", "c2", "c3", "c4"] {
        set(
            &mut tree,
            &["root", name],
            LayoutStyle::column().sized(Len::Px(50.0), Len::Px(40.0)),
        );
    }
    tree.layout_pass(&mut NoMeasure).unwrap();
    assert_rect(abs(&tree, &["root", "c1"]), [0.0, 0.0, 50.0, 40.0]);
    assert_rect(abs(&tree, &["root", "c2"]), [0.0, 50.0, 50.0, 40.0]);
    assert_rect(abs(&tree, &["root", "c3"]), [60.0, 0.0, 50.0, 40.0]);
    assert_rect(abs(&tree, &["root", "c4"]), [60.0, 50.0, 50.0, 40.0]);
}

#[test]
fn a_grid_with_fr_tracks_and_spans_gives_the_expected_rectangles() {
    // Columns 100, 1fr, 2fr and rows 50, 1fr with gaps of 10 in 400 x 200:
    // free width 400 - 100 - 20 = 280 -> 93.33 and 186.67; free height 200 - 50 - 10 = 140.
    let decl = boxed("root")
        .child(boxed("header"))
        .child(boxed("a"))
        .child(boxed("b"))
        .child(boxed("c"))
        .child(boxed("wide"));
    let mut tree = tree_in(&decl, 400.0, 200.0);
    let mut grid = LayoutStyle::grid(
        vec![Track::Px(100.0), Track::Fr(1.0), Track::Fr(2.0)],
        vec![Track::Px(50.0), Track::Fr(1.0)],
    );
    if let Container::Grid(g) = &mut grid.container {
        g.gap = Len::Px(10.0);
    }
    set(&mut tree, &["root"], grid);
    let place = |col: Place, row: Place| LayoutStyle {
        column: col,
        row,
        ..LayoutStyle::column()
    };
    set(
        &mut tree,
        &["root", "header"],
        place(Place::at(1, 3), Place::at(1, 1)),
    );
    set(
        &mut tree,
        &["root", "a"],
        place(Place::at(1, 1), Place::at(2, 1)),
    );
    set(
        &mut tree,
        &["root", "b"],
        place(Place::at(2, 1), Place::at(2, 1)),
    );
    set(
        &mut tree,
        &["root", "c"],
        place(Place::at(3, 1), Place::at(2, 1)),
    );
    // Two tracks starting at line 2 of the first row: columns 2 and 3 together.
    set(
        &mut tree,
        &["root", "wide"],
        place(Place::at(2, 2), Place::at(1, 1)),
    );
    tree.layout_pass(&mut NoMeasure).unwrap();
    assert_rect(abs(&tree, &["root", "header"]), [0.0, 0.0, 400.0, 50.0]);
    assert_rect(abs(&tree, &["root", "a"]), [0.0, 60.0, 100.0, 140.0]);
    assert_rect(abs(&tree, &["root", "b"]), [110.0, 60.0, 93.33, 140.0]);
    assert_rect(abs(&tree, &["root", "c"]), [213.33, 60.0, 186.67, 140.0]);
    assert_rect(abs(&tree, &["root", "wide"]), [110.0, 0.0, 290.0, 50.0]);
}

#[test]
fn margins_and_padding_in_spacing_tokens_resolve_through_the_theme_density() {
    // Padding Md and gap Sm; the density shifts each token along the scale:
    // compact 12 / 8, comfortable 16 / 12, touch 24 / 16.
    let decl = boxed("root").child(boxed("a")).child(boxed("b"));
    let mut tree = tree_in(&decl, 400.0, 100.0);
    let mut root = LayoutStyle::row();
    root.padding = Edges::all(Len::Space(Space::Md));
    stack_of(&mut root).gap = Len::Space(Space::Sm);
    stack_of(&mut root).align = Align::Start;
    set(&mut tree, &["root"], root);
    let mut child = LayoutStyle::column().sized(Len::Px(50.0), Len::Px(20.0));
    child.margin = Edges {
        start: Len::Space(Space::Xs),
        end: Len::ZERO,
        top: Len::ZERO,
        bottom: Len::ZERO,
    };
    set(&mut tree, &["root", "a"], child.clone());
    set(&mut tree, &["root", "b"], child);
    // The margin is Xs (4 px) shifted by the density: 4, 8, 12.
    for (density, pad, gap, margin) in [
        (Density::Compact, 12.0, 8.0, 4.0),
        (Density::Comfortable, 16.0, 12.0, 8.0),
        (Density::Touch, 24.0, 16.0, 12.0),
    ] {
        tree.set_density(density);
        tree.layout_pass(&mut NoMeasure).unwrap();
        let a_x = pad + margin;
        let b_x = a_x + 50.0 + gap + margin;
        assert_rect(abs(&tree, &["root", "a"]), [a_x, pad, 50.0, 20.0]);
        assert_rect(abs(&tree, &["root", "b"]), [b_x, pad, 50.0, 20.0]);
    }
}

#[test]
fn min_and_max_constraints_clamp_the_result() {
    let decl = boxed("root")
        .child(boxed("capped"))
        .child(boxed("floored"))
        .child(boxed("short"));
    let mut tree = tree_in(&decl, 300.0, 100.0);
    set(&mut tree, &["root"], row_with(|_| {}));
    // Grows to fill but stops at its maximum width.
    let mut capped = LayoutStyle::column().grow(1.0);
    capped.basis = Len::Px(0.0);
    capped.max_width = Len::Px(120.0);
    set(&mut tree, &["root", "capped"], capped);
    // Asks for 10 but is held up by its minimum.
    let mut floored = LayoutStyle::column().sized(Len::Px(10.0), Len::Auto);
    floored.min_width = Len::Px(40.0);
    floored.shrink = 0.0;
    set(&mut tree, &["root", "floored"], floored);
    // Stretches to the row height but stops at its maximum height.
    let mut short = LayoutStyle::column().sized(Len::Px(30.0), Len::Auto);
    short.max_height = Len::Px(30.0);
    set(&mut tree, &["root", "short"], short);
    tree.layout_pass(&mut NoMeasure).unwrap();
    assert_rect(abs(&tree, &["root", "capped"]), [0.0, 0.0, 120.0, 100.0]);
    assert_rect(abs(&tree, &["root", "floored"]), [120.0, 0.0, 40.0, 100.0]);
    assert_rect(abs(&tree, &["root", "short"]), [160.0, 0.0, 30.0, 30.0]);
}

#[test]
fn right_to_left_mirrors_a_row_and_the_padding_sides() {
    let decl = boxed("root").child(boxed("a")).child(boxed("b"));
    let build = |direction, justify| {
        let mut tree = tree_in(&decl, 300.0, 100.0);
        tree.set_layout_surface(LayoutSurface {
            width: 300.0,
            height: 100.0,
            scale: 1.0,
            direction,
            ..LayoutSurface::default()
        })
        .unwrap();
        let mut root = LayoutStyle::row();
        root.padding = Edges {
            start: Len::Px(20.0),
            end: Len::Px(10.0),
            top: Len::ZERO,
            bottom: Len::ZERO,
        };
        stack_of(&mut root).justify = justify;
        stack_of(&mut root).align = Align::Start;
        set(&mut tree, &["root"], root);
        for name in ["a", "b"] {
            set(
                &mut tree,
                &["root", name],
                LayoutStyle::column().sized(Len::Px(50.0), Len::Px(20.0)),
            );
        }
        tree.layout_pass(&mut NoMeasure).unwrap();
        tree
    };
    // Left to right, start-aligned: a then b after the 20 px start padding.
    let ltr = build(Direction::Ltr, Justify::Start);
    assert_rect(abs(&ltr, &["root", "a"]), [20.0, 0.0, 50.0, 20.0]);
    assert_rect(abs(&ltr, &["root", "b"]), [70.0, 0.0, 50.0, 20.0]);
    // Right to left: the row runs from the right, the 20 px start padding is on the right.
    let rtl = build(Direction::Rtl, Justify::Start);
    assert_rect(abs(&rtl, &["root", "a"]), [230.0, 0.0, 50.0, 20.0]);
    assert_rect(abs(&rtl, &["root", "b"]), [180.0, 0.0, 50.0, 20.0]);
    // Justified to the end: the 10 px end padding is on the left.
    let ltr_end = build(Direction::Ltr, Justify::End);
    assert_rect(abs(&ltr_end, &["root", "b"]), [240.0, 0.0, 50.0, 20.0]);
    let rtl_end = build(Direction::Rtl, Justify::End);
    assert_rect(abs(&rtl_end, &["root", "a"]), [60.0, 0.0, 50.0, 20.0]);
    assert_rect(abs(&rtl_end, &["root", "b"]), [10.0, 0.0, 50.0, 20.0]);
    // The relative rectangle is mirrored too, not only the absolute one.
    assert_rect(rel(&rtl, &["root", "a"]), [230.0, 0.0, 50.0, 20.0]);
}

#[test]
fn an_overlay_child_does_not_take_space_from_its_siblings() {
    let decl = boxed("root")
        .child(boxed("first"))
        .child(boxed("popup"))
        .child(boxed("second"));
    let mut tree = tree_in(&decl, 200.0, 200.0);
    set(&mut tree, &["root"], LayoutStyle::column());
    for name in ["first", "second"] {
        set(
            &mut tree,
            &["root", name],
            LayoutStyle::column().sized(Len::Auto, Len::Px(50.0)),
        );
    }
    let mut popup = LayoutStyle::column().sized(Len::Px(30.0), Len::Px(30.0));
    popup.position = Position::Absolute(Edges {
        start: Len::Px(7.0),
        end: Len::Auto,
        top: Len::Px(5.0),
        bottom: Len::Auto,
    });
    set(&mut tree, &["root", "popup"], popup);
    tree.layout_pass(&mut NoMeasure).unwrap();
    assert_rect(abs(&tree, &["root", "first"]), [0.0, 0.0, 200.0, 50.0]);
    assert_rect(abs(&tree, &["root", "second"]), [0.0, 50.0, 200.0, 50.0]);
    assert_rect(abs(&tree, &["root", "popup"]), [7.0, 5.0, 30.0, 30.0]);
}

#[test]
fn an_absolute_end_inset_is_measured_from_the_parent() {
    // Like CSS, the insets of an out-of-flow box are measured from its containing block (the
    // parent), not from the surface: a box 10 px from the end of a panel that ends 100 px
    // before the end of the surface sits 110 px from the surface's end.
    let decl = boxed("root")
        .child(boxed("side"))
        .child(boxed("panel").child(boxed("flow")).child(boxed("mark")));
    let mut tree = tree_in(&decl, 400.0, 300.0);
    set(&mut tree, &["root"], LayoutStyle::row());
    set(
        &mut tree,
        &["root", "side"],
        LayoutStyle::column().sized(Len::Px(100.0), Len::Auto),
    );
    let mut panel = LayoutStyle::column().grow(1.0);
    panel.basis = Len::Px(0.0);
    panel.margin = Edges {
        start: Len::Auto,
        end: Len::Px(100.0),
        top: Len::Px(0.0),
        bottom: Len::Px(0.0),
    };
    set(&mut tree, &["root", "panel"], panel);
    set(
        &mut tree,
        &["root", "panel", "flow"],
        LayoutStyle::column().sized(Len::Auto, Len::Px(40.0)),
    );
    let mut mark = LayoutStyle::column().sized(Len::Px(50.0), Len::Px(20.0));
    mark.position = Position::Absolute(Edges {
        start: Len::Auto,
        end: Len::Px(10.0),
        top: Len::Px(10.0),
        bottom: Len::Auto,
    });
    set(&mut tree, &["root", "panel", "mark"], mark);
    tree.layout_pass(&mut NoMeasure).unwrap();
    assert_rect(abs(&tree, &["root", "panel"]), [100.0, 0.0, 200.0, 300.0]);
    assert_rect(
        abs(&tree, &["root", "panel", "mark"]),
        [240.0, 10.0, 50.0, 20.0],
    );
    assert_rect(
        rel(&tree, &["root", "panel", "mark"]),
        [140.0, 10.0, 50.0, 20.0],
    );
}

#[test]
fn layout_rectangles_are_snapped_to_the_physical_pixel_at_the_scale_factor() {
    // Three equal columns of 100 / 3 logical pixels. Edges are rounded, not sizes, so the
    // neighbours share an edge and the widths add up to the surface width in pixels.
    let mut tree = tree_in(&three("root"), 100.0, 90.0);
    set(&mut tree, &["root"], LayoutStyle::row());
    for name in ["a", "b", "c"] {
        let mut s = LayoutStyle::column().grow(1.0);
        s.basis = Len::Px(0.0);
        set(&mut tree, &["root", name], s);
    }
    let cases: [(f32, [[i32; 2]; 3], i32, i32); 4] = [
        // scale, [x, w] of a, b, c, total width, height
        (1.0, [[0, 33], [33, 34], [67, 33]], 100, 90),
        (1.25, [[0, 42], [42, 41], [83, 42]], 125, 113),
        (1.5, [[0, 50], [50, 50], [100, 50]], 150, 135),
        (2.0, [[0, 67], [67, 66], [133, 67]], 200, 180),
    ];
    for (scale, columns, total, height) in cases {
        tree.set_layout_surface(LayoutSurface {
            width: 100.0,
            height: 90.0,
            scale,
            direction: Direction::Ltr,
            ..LayoutSurface::default()
        })
        .unwrap();
        tree.layout_pass(&mut NoMeasure).unwrap();
        for (name, [x, w]) in ["a", "b", "c"].iter().zip(columns) {
            let node = crate::layout::test_support::at(&tree, &["root", name]);
            assert_eq!(
                tree.physical_rect(node),
                Some(PhysRect {
                    x,
                    y: 0,
                    w,
                    h: height
                }),
                "{name} at scale {scale}"
            );
        }
        let root = tree.root().unwrap();
        assert_eq!(
            tree.physical_rect(root),
            Some(PhysRect {
                x: 0,
                y: 0,
                w: total,
                h: height
            })
        );
    }
}
