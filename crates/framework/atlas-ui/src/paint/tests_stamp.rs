//! Stamps: the same drawing as a node of the same declaration, painted alone when it moves; and
//! the order of the children set with no declaration.

use atlas_ui_style::component::StyleValues;
use atlas_ui_style::{Component, Rgba};

use crate::layout::{Edges, LayoutStyle, Len, PhysRect, Position, Rect};
use crate::paint::list::{DrawCmd, DrawList};
use crate::paint::pass::TextPlacement;
use crate::paint::testfont::run_id;
use crate::paint::tests_pass::{build, child, paint, settle};
use crate::paint::tests_soft::r;
use crate::paint::{PaintFrame, PaintHooks, PaintState, Stamp};
use crate::{Decl, InputRouter, NodeKind, StyleOverrides, UiNode, UiTree};

/// Gives the canvas these stamps, at this scale.
struct Drawn(Vec<Stamp>, f32);

impl PaintHooks for Drawn {
    fn glyph_run(&mut self, _n: UiNode, text: &str, _s: &StyleValues) -> Option<TextPlacement> {
        Some(TextPlacement {
            run: run_id(text),
            offset: [2.0, 1.0],
        })
    }

    fn custom(&mut self, node: UiNode, _rect: PhysRect, out: &mut DrawList) {
        for stamp in self.0.clone() {
            stamp.draw(node, self.1, self, out);
        }
    }
}

fn at(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

fn place(tree: &mut UiTree, node: UiNode, q: Rect) {
    let mut st = LayoutStyle::column().sized(Len::Px(q.w), Len::Px(q.h));
    st.position = Position::Absolute(Edges {
        start: Len::Px(q.x),
        end: Len::Auto,
        top: Len::Px(q.y),
        bottom: Len::Auto,
    });
    st.padding = Edges::all(Len::Px(0.0));
    tree.set_layout_style(node, st).expect("style");
}

/// A faint plate with an icon and a text over it: every part a mark has.
fn plate() -> Decl {
    let faint = StyleOverrides {
        opacity_pct: Some(50),
        ..StyleOverrides::NONE
    };
    Decl::named("plate", NodeKind::Container)
        .component(Component::Badge)
        .overrides(faint)
}

fn parts() -> [Decl; 2] {
    let icon = StyleOverrides {
        fg: Some(Rgba::rgb(9, 8, 7)),
        ..StyleOverrides::NONE
    };
    [
        Decl::named("icon", NodeKind::Image)
            .text("camera")
            .overrides(icon),
        Decl::named("name", NodeKind::Label).text("Hi"),
    ]
}

const PLACES: [Rect; 3] = [
    Rect {
        x: 10.3,
        y: 12.6,
        w: 60.0,
        h: 24.0,
    },
    Rect {
        x: 14.3,
        y: 16.6,
        w: 16.0,
        h: 16.0,
    },
    Rect {
        x: 34.3,
        y: 16.6,
        w: 30.0,
        h: 12.0,
    },
]; // fixed: a plate and what is on it

#[test]
fn a_stamp_draws_what_the_node_draws() {
    for scale in [1.0, 1.5, 2.0] {
        let [icon, name] = parts();
        let root = || Decl::named("root", NodeKind::Panel);
        let nodes = root().child(plate().child(icon.clone()).child(name.clone()));
        let mut tree = build(&nodes, 100.0, 60.0, scale);
        let top = tree.root().unwrap();
        let node = child(&tree, top, "plate");
        place(&mut tree, node, PLACES[0]);
        for (n, q) in ["icon", "name"].iter().zip(&PLACES[1..]) {
            let inner = child(&tree, node, n);
            let from = PLACES[0];
            place(&mut tree, inner, at(q.x - from.x, q.y - from.y, q.w, q.h));
        }
        settle(&mut tree);
        let mut want = PaintFrame::default();
        let mut hooks = Drawn(Vec::new(), scale);
        tree.paint_pass(&mut PaintState::new(), &mut hooks, &mut want);

        let mut tree = build(
            &root().child(Decl::named("canvas", NodeKind::Canvas)),
            100.0,
            60.0,
            scale,
        );
        let canvas = child(&tree, tree.root().unwrap(), "canvas");
        place(&mut tree, canvas, at(0.0, 0.0, 100.0, 60.0));
        settle(&mut tree);
        let styles = tree.style_context();
        let stamp = Stamp::new(&plate(), PLACES[0], styles)
            .with(Stamp::new(&icon, PLACES[1], styles))
            .with(Stamp::new(&name, PLACES[2], styles));
        let mut got = PaintFrame::default();
        let mut hooks = Drawn(vec![stamp], scale);
        tree.paint_pass(&mut PaintState::new(), &mut hooks, &mut got);

        let from = |list: &DrawList| {
            let group = |c: &DrawCmd| matches!(c, DrawCmd::PushOpacity { .. });
            let first = list.cmds.iter().position(group).expect("the faint plate");
            list.cmds[first..].to_vec()
        };
        assert_eq!(from(&got.list), from(&want.list), "scale {scale}");
        assert_eq!(got.list.points, want.list.points);
        assert!(got.list.is_balanced());
    }
}

fn dot(x: f32) -> Decl {
    Decl::named(&format!("dot{x}"), NodeKind::Container).component(Component::Badge)
}

/// A canvas over the whole surface inside a see-through box of 80 by 60.
fn canvas() -> (UiTree, UiNode) {
    let decl = Decl::named("root", NodeKind::Panel).child(
        Decl::named("view", NodeKind::Container)
            .see_through()
            .child(Decl::named("canvas", NodeKind::Canvas)),
    );
    let mut tree = build(&decl, 100.0, 60.0, 1.0);
    let view = child(&tree, tree.root().unwrap(), "view");
    place(&mut tree, view, at(0.0, 0.0, 80.0, 60.0));
    let node = child(&tree, view, "canvas");
    place(&mut tree, node, at(0.0, 0.0, 100.0, 60.0));
    settle(&mut tree);
    (tree, node)
}

#[test]
fn a_moved_stamp_damages_where_it_was_and_is_alone() {
    let (mut tree, node) = canvas();
    let mut state = PaintState::new();
    let mut frame = PaintFrame::default();
    let dots = |tree: &UiTree, xs: &[f32]| -> Vec<Stamp> {
        let styles = tree.style_context();
        let one = |x: &f32| Stamp::new(&dot(0.0), at(*x, 0.0, 6.0, 6.0), styles);
        xs.iter().map(one).collect()
    };
    let mut hooks = Drawn(dots(&tree, &[0.0, 70.0]), 1.0);
    tree.paint_pass(&mut state, &mut hooks, &mut frame);
    tree.mark_paint(node).unwrap();
    tree.paint_pass(&mut state, &mut hooks, &mut frame);
    assert!(
        frame.damage.is_empty(),
        "the same marks: {:?}",
        frame.damage
    );
    // The first one stays, the second one leaves the view by its clip.
    hooks.0 = dots(&tree, &[0.0, 77.0]);
    tree.mark_paint(node).unwrap();
    tree.paint_pass(&mut state, &mut hooks, &mut frame);
    assert_eq!(frame.damage, [r(70, 0, 10, 6)]);
    assert_eq!(frame.repaint, frame.damage);
    // One goes: where it was.
    hooks.0 = dots(&tree, &[0.0]);
    tree.mark_paint(node).unwrap();
    tree.paint_pass(&mut state, &mut hooks, &mut frame);
    assert_eq!(frame.damage, [r(77, 0, 3, 6)]);
    // A group reaches past its own command: the canvas whole.
    let faint = StyleOverrides {
        opacity_pct: Some(50),
        ..StyleOverrides::NONE
    };
    let styles = tree.style_context();
    let inner = Stamp::new(&dot(1.0), at(40.0, 40.0, 6.0, 6.0), styles);
    let group = |o| {
        let decl = dot(0.0).overrides(o);
        Stamp::new(&decl, at(0.0, 0.0, 6.0, 6.0), styles).with(inner.clone())
    };
    let pair = [group(StyleOverrides::NONE), group(faint)];
    for stamp in pair {
        hooks.0 = vec![stamp];
        tree.mark_paint(node).unwrap();
        tree.paint_pass(&mut state, &mut hooks, &mut frame);
    }
    assert_eq!(frame.damage, [r(0, 0, 80, 60)]);
}

/// The points of every line of a list.
fn lines(list: &DrawList) -> Vec<Vec<[i32; 2]>> {
    let of = |c: &DrawCmd| match *c {
        DrawCmd::Polyline { first, len, .. } => {
            let first = first as usize;
            Some(list.points[first..first + len as usize].to_vec())
        }
        _ => None,
    };
    list.cmds.iter().filter_map(of).collect()
}

#[test]
fn every_stamp_of_a_list_keeps_its_own_lines() {
    let (tree, node) = canvas();
    let [icon, _] = parts();
    let stamp = |x: f32| Stamp::new(&icon, at(x, 0.0, 16.0, 16.0), tree.style_context());
    let draw = |stamps: &[Stamp]| {
        let mut list = DrawList::default();
        for s in stamps {
            s.draw(node, 1.0, &mut Drawn(Vec::new(), 1.0), &mut list);
        }
        lines(&list)
    };
    let (a, b) = (stamp(0.0), stamp(40.0));
    let alone = [&a, &b].map(|s| draw(std::slice::from_ref(s)));
    assert!(!alone[0].is_empty() && alone[0] != alone[1]);
    assert_eq!(draw(&[a.clone(), b.clone()]), alone.concat());
    // And one inside another.
    assert_eq!(draw(&[a.with(b)]), alone.concat());
}

#[test]
fn an_icon_that_comes_before_another_leaves_the_second_alone() {
    let (mut tree, node) = canvas();
    let icon = |tree: &UiTree, x: f32| {
        let [icon, _] = parts();
        Stamp::new(&icon, at(x, 0.0, 16.0, 16.0), tree.style_context())
    };
    let still = icon(&tree, 60.0);
    let mut hooks = Drawn(vec![icon(&tree, 0.0), still.clone()], 1.0);
    let (mut state, mut frame) = (PaintState::new(), PaintFrame::default());
    tree.paint_pass(&mut state, &mut hooks, &mut frame);
    hooks.0 = vec![icon(&tree, 8.0), still];
    tree.mark_paint(node).unwrap();
    tree.paint_pass(&mut state, &mut hooks, &mut frame);
    assert!(!frame.damage.is_empty());
    for d in &frame.damage {
        assert!(d.x + d.w <= 30, "{:?}", frame.damage);
    }
}

#[test]
fn raised_children_are_painted_and_hit_last_until_the_next_declaration() {
    // Of a kind that takes the pointer.
    let key = |n: f32| Decl {
        kind: NodeKind::Button,
        ..dot(n)
    };
    let decl = Decl::named("root", NodeKind::Panel)
        .child(key(1.0))
        .child(key(2.0))
        .child(key(3.0));
    let mut tree = build(&decl, 100.0, 60.0, 1.0);
    let root = tree.root().unwrap();
    let nodes = ["dot1", "dot2", "dot3"].map(|n| child(&tree, root, n));
    for (i, n) in nodes.into_iter().enumerate() {
        place(&mut tree, n, at(10.0 + 2.0 * i as f32, 10.0, 20.0, 20.0));
    }
    settle(&mut tree);
    let mut state = PaintState::new();
    paint(&mut tree, &mut state);
    let order = |tree: &UiTree| tree.children(root).collect::<Vec<_>>();
    let [a, b, c] = nodes;

    tree.raise_children(root, &[b, c]).unwrap();
    assert_eq!(order(&tree), [a, b, c]);
    assert!(paint(&mut tree, &mut state).damage.is_empty(), "as it was");

    tree.raise_children(root, &[c, a]).unwrap();
    assert_eq!(order(&tree), [b, c, a]);
    settle(&mut tree);
    assert!(!paint(&mut tree, &mut state).damage.is_empty());
    let hit = InputRouter::new().hit_test(&tree, [20.0, 20.0]);
    assert_eq!(hit.map(|h| h.node), Some(a));

    tree.raise_children(a, &[b]).unwrap();
    assert_eq!(order(&tree), [b, c, a], "not its child");

    tree.reconcile(&decl).unwrap();
    assert_eq!(order(&tree), [a, b, c]);
    assert!(tree.children(root).count() == 3 && tree.is_visible(a) == Some(true));
}
