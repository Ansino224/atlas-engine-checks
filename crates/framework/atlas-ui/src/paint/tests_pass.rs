//! The paint pass: snapping, emission order, layers, scroll and overlay, damage and caching.

use atlas_ui_style::component::StyleValues;
use atlas_ui_style::Rgba;

use crate::layout::{Edges, LayoutStyle, Len, NoMeasure, PhysRect, Position, Rect};
use crate::paint::geom::{snap_border, snap_len, snap_rect};
use crate::paint::list::{DrawCmd, DrawList, Fill};
use crate::paint::pass::TextPlacement;
use crate::paint::testfont::run_id;
use crate::paint::tests_soft::r;
use crate::paint::{add_damage, NoHooks, PaintFrame, PaintHooks, PaintState, MAX_DAMAGE_RECTS};
use crate::{Decl, LayoutSurface, LocalKey, NodeKind, StyleOverrides, UiNode, UiTree};

const RED: Rgba = Rgba::rgb(200, 30, 30);

pub fn colored(name: &str, kind: NodeKind, c: Rgba) -> Decl {
    Decl::named(name, kind).overrides(StyleOverrides {
        bg: Some(c),
        ..StyleOverrides::NONE
    })
}

pub fn sized(tree: &mut UiTree, node: UiNode, w: f32, h: f32) {
    let mut style = LayoutStyle::column().sized(Len::Px(w), Len::Px(h));
    style.shrink = 0.0;
    tree.set_layout_style(node, style).expect("a valid style");
}

pub fn child(tree: &UiTree, parent: UiNode, name: &str) -> UiNode {
    tree.children(parent)
        .find(|c| tree.local_key(*c) == Some(LocalKey::named(name)))
        .expect("the child exists")
}

pub fn build(decl: &Decl, w: f32, h: f32, scale: f32) -> UiTree {
    let mut tree = UiTree::new();
    tree.reconcile(decl).expect("declares");
    tree.set_layout_surface(LayoutSurface {
        width: w,
        height: h,
        scale,
        ..LayoutSurface::default()
    })
    .expect("surface");
    tree
}

pub fn settle(tree: &mut UiTree) {
    tree.style_pass();
    tree.layout_pass(&mut NoMeasure).expect("layout");
}

pub fn paint(tree: &mut UiTree, state: &mut PaintState) -> PaintFrame {
    let mut frame = PaintFrame::default();
    tree.paint_pass(state, &mut NoHooks, &mut frame);
    frame
}

/// Two boxes side by side in a 100x60 surface.
fn pair(scale: f32) -> UiTree {
    let decl = colored("root", NodeKind::Panel, Rgba::rgb(250, 250, 250))
        .child(colored("a", NodeKind::Container, RED))
        .child(colored("b", NodeKind::Container, Rgba::rgb(30, 30, 200)));
    let mut tree = build(&decl, 100.0, 60.0, scale);
    tree.set_layout_style(tree.root().expect("root"), LayoutStyle::row())
        .expect("style");
    let root = tree.root().expect("root");
    for n in ["a", "b"] {
        let c = child(&tree, root, n);
        sized(&mut tree, c, 30.3, 20.7);
    }
    settle(&mut tree);
    tree
}

fn rects(list: &DrawList) -> Vec<PhysRect> {
    list.cmds
        .iter()
        .filter_map(|c| match c {
            DrawCmd::Rect { rect, .. } => Some(*rect),
            _ => None,
        })
        .collect()
}

#[test]
fn snapping_rounds_edges_and_neighbours_share_them() {
    let a = Rect {
        x: 0.0,
        y: 0.0,
        w: 10.3,
        h: 5.0,
    };
    let b = Rect {
        x: 10.3,
        y: 0.0,
        w: 10.3,
        h: 5.0,
    };
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let (pa, pb) = (snap_rect(a, scale), snap_rect(b, scale));
        assert_eq!(pa.x + pa.w, pb.x, "shared edge at scale {scale}");
    }
    assert_eq!(
        snap_rect(
            Rect {
                x: 0.4,
                y: 0.6,
                w: 1.0,
                h: 1.0
            },
            1.0
        ),
        r(0, 1, 1, 1)
    );
    assert_eq!(snap_len(0.5, 1.0), 1, "half rounds away from zero");
    assert_eq!(snap_len(-0.5, 1.0), -1);
}

#[test]
fn borders_are_at_least_one_physical_pixel() {
    assert_eq!(snap_border(0.0, 2.0), 0);
    assert_eq!(snap_border(0.2, 1.0), 1);
    assert_eq!(snap_border(1.0, 1.5), 2);
    assert_eq!(snap_border(1.0, 2.0), 2);
}

#[test]
fn a_painted_rectangle_equals_the_layout_physical_rectangle() {
    for scale in [1.0, 1.5, 2.0] {
        let mut tree = pair(scale);
        let root = tree.root().expect("root");
        let frame = paint(&mut tree, &mut PaintState::new());
        let found = rects(&frame.list);
        for n in ["a", "b"] {
            let want = tree.physical_rect(child(&tree, root, n)).expect("live");
            assert!(
                found.contains(&want),
                "{n} at {scale}: {want:?} not in {found:?}"
            );
        }
    }
}

#[test]
fn the_list_is_balanced_and_paints_parents_before_children() {
    let mut tree = pair(1.0);
    let frame = paint(&mut tree, &mut PaintState::new());
    assert!(frame.list.is_balanced());
    let root = tree
        .physical_rect(tree.root().expect("root"))
        .expect("live");
    assert_eq!(rects(&frame.list).first(), Some(&root));
}

#[test]
fn the_first_pass_damages_the_whole_surface_and_a_quiet_one_nothing() {
    let mut tree = pair(1.0);
    let mut state = PaintState::new();
    let first = paint(&mut tree, &mut state);
    assert_eq!(first.damage, vec![r(0, 0, 100, 60)]);
    let second = paint(&mut tree, &mut state);
    assert_eq!(
        second.list, first.list,
        "painting twice gives the same list"
    );
    assert!(second.damage.is_empty());
    assert_eq!(second.stats.emitted, 0);
}

#[test]
fn a_changed_node_damages_its_old_and_new_bounds_only() {
    let mut tree = pair(1.0);
    let mut state = PaintState::new();
    paint(&mut tree, &mut state);
    let root = tree.root().expect("root");
    let b = child(&tree, root, "b");
    let old = tree.physical_rect(b).expect("live");
    sized(&mut tree, b, 40.0, 30.0);
    settle(&mut tree);
    let new = tree.physical_rect(b).expect("live");
    let frame = paint(&mut tree, &mut state);
    assert!(!frame.damage.is_empty());
    let covers = |p: PhysRect| {
        (p.y..p.y + p.h).all(|y| {
            (p.x..p.x + p.w).all(|x| {
                frame
                    .damage
                    .iter()
                    .any(|d| x >= d.x && x < d.x + d.w && y >= d.y && y < d.y + d.h)
            })
        })
    };
    assert!(covers(old) && covers(new));
    let a = tree.physical_rect(child(&tree, root, "a")).expect("live");
    assert!(
        !frame
            .damage
            .iter()
            .any(|d| a.x < d.x + d.w && d.x < a.x + a.w && a.y < d.y + d.h && d.y < a.y + a.h),
        "the untouched sibling is not repainted"
    );
    assert!(frame.stats.emitted <= 3);
}

#[test]
fn a_hidden_node_leaves_the_list_and_its_area_is_damaged() {
    let mut tree = pair(1.0);
    let mut state = PaintState::new();
    let before = paint(&mut tree, &mut state);
    let root = tree.root().expect("root");
    let a = child(&tree, root, "a");
    let area = tree.physical_rect(a).expect("live");
    tree.set_visible(a, false).expect("live");
    settle(&mut tree);
    let after = paint(&mut tree, &mut state);
    assert_eq!(rects(&after.list).len() + 1, rects(&before.list).len());
    assert!(after.damage.iter().any(|d| d.x <= area.x
        && d.y <= area.y
        && d.x + d.w >= area.x + area.w
        && d.y + d.h >= area.y + area.h));
}

#[test]
fn opacity_below_full_wraps_the_node_and_its_children_in_a_group() {
    let decl = Decl::named("root", NodeKind::Panel).child(
        Decl::named("g", NodeKind::Container)
            .overrides(StyleOverrides {
                bg: Some(RED),
                opacity_pct: Some(50),
                ..StyleOverrides::NONE
            })
            .child(colored("k", NodeKind::Container, RED)),
    );
    let mut tree = build(&decl, 50.0, 50.0, 1.0);
    let root = tree.root().expect("root");
    let g = child(&tree, root, "g");
    let k = child(&tree, g, "k");
    sized(&mut tree, g, 30.0, 30.0);
    sized(&mut tree, k, 10.0, 10.0);
    settle(&mut tree);
    let frame = paint(&mut tree, &mut PaintState::new());
    let cmds = &frame.list.cmds;
    let open = cmds
        .iter()
        .position(|c| matches!(c, DrawCmd::PushOpacity { alpha: 128 }))
        .expect("a group");
    let close = cmds
        .iter()
        .position(|c| matches!(c, DrawCmd::PopOpacity))
        .expect("closed");
    let fills = cmds[open..close]
        .iter()
        .filter(|c| matches!(c, DrawCmd::Rect { .. }))
        .count();
    assert_eq!(fills, 2, "the node and its child are inside");
}

#[test]
fn scroll_children_are_clipped_and_moved_by_the_offset() {
    let decl = Decl::named("root", NodeKind::Panel).child(
        colored("s", NodeKind::Scroll, Rgba::rgb(240, 240, 240)).child(colored(
            "tall",
            NodeKind::Container,
            RED,
        )),
    );
    let mut tree = build(&decl, 100.0, 100.0, 1.0);
    let root = tree.root().expect("root");
    let s = child(&tree, root, "s");
    let tall = child(&tree, s, "tall");
    sized(&mut tree, s, 50.0, 40.0);
    sized(&mut tree, tall, 50.0, 200.0);
    settle(&mut tree);
    tree.scroll_to(s, [0.0, 30.0]);
    settle(&mut tree);
    let frame = paint(&mut tree, &mut PaintState::new());
    let view = tree.physical_rect(s).expect("live");
    let clip = frame
        .list
        .cmds
        .iter()
        .position(|c| matches!(c, DrawCmd::PushClip { rect, .. } if *rect == view))
        .expect("the viewport clips");
    let fill = frame.list.cmds[clip..]
        .iter()
        .find_map(|c| match c {
            DrawCmd::Rect {
                rect,
                fill: Fill::Solid(c),
                ..
            } if *c == RED => Some(*rect),
            _ => None,
        })
        .expect("the child is painted inside the clip");
    let at = tree.physical_rect(tall).expect("live");
    assert_eq!(fill.y, at.y - 30);
    assert!(frame.list.is_balanced());
}

#[test]
fn overlays_paint_last_and_outside_the_clip_of_their_ancestors() {
    let decl = Decl::named("root", NodeKind::Panel)
        .child(
            colored("s", NodeKind::Scroll, Rgba::rgb(240, 240, 240)).child(colored(
                "pop",
                NodeKind::Popup,
                Rgba::rgb(1, 2, 3),
            )),
        )
        .child(colored("later", NodeKind::Container, RED));
    let mut tree = build(&decl, 100.0, 100.0, 1.0);
    let root = tree.root().expect("root");
    let scroll = child(&tree, root, "s");
    let pop = child(&tree, scroll, "pop");
    let later = child(&tree, root, "later");
    sized(&mut tree, scroll, 40.0, 40.0);
    sized(&mut tree, pop, 10.0, 10.0);
    sized(&mut tree, later, 10.0, 10.0);
    settle(&mut tree);
    let frame = paint(&mut tree, &mut PaintState::new());
    let popup = Fill::Solid(Rgba::rgb(1, 2, 3));
    let mut depth = 0;
    let mut at = None;
    let mut later = None;
    for (i, c) in frame.list.cmds.iter().enumerate() {
        match c {
            DrawCmd::PushClip { .. } => depth += 1,
            DrawCmd::PopClip => depth -= 1,
            DrawCmd::Rect { fill, .. } if *fill == popup => at = Some((i, depth)),
            DrawCmd::Rect {
                fill: Fill::Solid(c),
                ..
            } if *c == RED => later = Some(i),
            _ => {}
        }
    }
    let (i, depth) = at.expect("the popup is painted");
    assert_eq!(depth, 0, "not clipped by the scroll ancestor");
    assert!(
        i > later.expect("sibling painted"),
        "after the later sibling"
    );
}

#[test]
fn out_of_flow_children_paint_after_their_flow_siblings() {
    let decl = Decl::named("root", NodeKind::Panel)
        .child(colored("abs", NodeKind::Container, Rgba::rgb(1, 2, 3)))
        .child(colored("flow", NodeKind::Container, RED));
    let mut tree = build(&decl, 100.0, 100.0, 1.0);
    let root = tree.root().expect("root");
    let abs = child(&tree, root, "abs");
    let mut st = LayoutStyle::column().sized(Len::Px(10.0), Len::Px(10.0));
    st.position = Position::Absolute(Edges::AUTO);
    tree.set_layout_style(abs, st).expect("style");
    settle(&mut tree);
    let frame = paint(&mut tree, &mut PaintState::new());
    let index = |want: Rgba| {
        frame
            .list
            .cmds
            .iter()
            .position(|c| matches!(c, DrawCmd::Rect { fill: Fill::Solid(c), .. } if *c == want))
    };
    assert!(index(Rgba::rgb(1, 2, 3)) > index(RED));
}

struct Text;
impl PaintHooks for Text {
    fn glyph_run(&mut self, _n: UiNode, text: &str, _s: &StyleValues) -> Option<TextPlacement> {
        Some(TextPlacement {
            run: run_id(text),
            offset: [2.0, 1.0],
        })
    }
}

#[test]
fn a_text_node_emits_a_glyph_run_clipped_to_its_box() {
    let decl =
        Decl::named("root", NodeKind::Panel).child(Decl::named("t", NodeKind::Label).text("Hi"));
    let mut tree = build(&decl, 100.0, 100.0, 2.0);
    let root = tree.root().expect("root");
    let t = child(&tree, root, "t");
    sized(&mut tree, t, 30.0, 10.0);
    settle(&mut tree);
    let mut frame = PaintFrame::default();
    tree.paint_pass(&mut PaintState::new(), &mut Text, &mut frame);
    let boxed = tree.physical_rect(t).expect("live");
    let run = frame.list.cmds.iter().find_map(|c| match c {
        DrawCmd::GlyphRun {
            origin, run, clip, ..
        } => Some((*origin, *run, *clip)),
        _ => None,
    });
    assert_eq!(run, Some(([boxed.x + 4, boxed.y + 2], run_id("Hi"), boxed)));
}

#[test]
fn damage_merges_overlaps_and_cheap_unions_and_stays_bounded() {
    let mut d = Vec::new();
    add_damage(&mut d, r(0, 0, 10, 10));
    add_damage(&mut d, r(5, 5, 10, 10));
    assert_eq!(d, vec![r(0, 0, 15, 15)], "overlap merges");
    add_damage(&mut d, r(300, 300, 10, 10));
    assert_eq!(d.len(), 2, "far apart stays apart");
    add_damage(&mut d, r(15, 0, 1, 15));
    assert_eq!(d.len(), 2, "touching merges");
    let mut d = Vec::new();
    add_damage(&mut d, r(0, 0, 100, 10));
    add_damage(&mut d, r(0, 12, 100, 10));
    assert_eq!(d, vec![r(0, 0, 100, 22)], "a small gap is cheaper to paint");
    add_damage(&mut d, r(0, 0, 0, 5));
    assert_eq!(d.len(), 1, "empty rectangles are dropped");
    let mut d = Vec::new();
    add_damage(&mut d, r(0, 0, 100, 10));
    add_damage(&mut d, r(100, 0, 10, 100));
    assert_eq!(
        d.len(),
        1,
        "rectangles that share an edge merge however big the union"
    );
    let mut d = Vec::new();
    add_damage(&mut d, r(0, 0, 10, 10));
    add_damage(&mut d, r(40, 0, 10, 10));
    assert_eq!(
        d.len(),
        1,
        "300 wasted pixels are under the fixed allowance"
    );
    let mut d = Vec::new();
    add_damage(&mut d, r(0, 0, 10, 10));
    add_damage(&mut d, r(100, 0, 10, 10));
    assert_eq!(d.len(), 2, "900 wasted pixels for 200 painted are too many");
    let mut d = Vec::new();
    add_damage(&mut d, r(0, 0, 100, 100));
    add_damage(&mut d, r(120, 0, 100, 100));
    assert_eq!(d.len(), 1, "a quarter of the painted area is accepted");
    let mut d = Vec::new();
    for i in 0..200 {
        add_damage(&mut d, r((i % 20) * 300, (i / 20) * 300, 4, 4));
    }
    assert!(d.len() <= MAX_DAMAGE_RECTS);
}

#[test]
fn a_new_scale_repaints_everything() {
    let mut tree = pair(1.0);
    let mut state = PaintState::new();
    paint(&mut tree, &mut state);
    tree.set_layout_surface(LayoutSurface {
        width: 100.0,
        height: 60.0,
        scale: 2.0,
        ..LayoutSurface::default()
    })
    .expect("surface");
    settle(&mut tree);
    let frame = paint(&mut tree, &mut state);
    assert_eq!(frame.damage, vec![r(0, 0, 200, 120)]);
}

fn absolute_at(tree: &mut UiTree, node: UiNode, x: f32, y: f32, w: f32, h: f32) {
    let mut st = LayoutStyle::column().sized(Len::Px(w), Len::Px(h));
    st.position = Position::Absolute(Edges {
        start: Len::Px(x),
        end: Len::Auto,
        top: Len::Px(y),
        bottom: Len::Auto,
    });
    tree.set_layout_style(node, st).expect("style");
}

#[test]
fn reordering_overlapping_siblings_damages_where_they_overlap() {
    let pair = |first: &str, second: &str| {
        let make = |n: &str| {
            colored(
                n,
                NodeKind::Container,
                if n == "a" { RED } else { Rgba::rgb(1, 2, 3) },
            )
        };
        Decl::named("root", NodeKind::Panel)
            .child(make(first))
            .child(make(second))
    };
    let mut tree = build(&pair("a", "b"), 100.0, 100.0, 1.0);
    let root = tree.root().expect("root");
    let a = child(&tree, root, "a");
    absolute_at(&mut tree, a, 10.0, 10.0, 30.0, 30.0);
    let b = child(&tree, root, "b");
    absolute_at(&mut tree, b, 20.0, 20.0, 30.0, 30.0);
    settle(&mut tree);
    let mut state = PaintState::new();
    paint(&mut tree, &mut state);
    tree.reconcile(&pair("b", "a")).expect("reorders");
    settle(&mut tree);
    let frame = paint(&mut tree, &mut state);
    let overlap = r(20, 20, 20, 20);
    assert!(
        frame
            .damage
            .iter()
            .any(|d| d.x <= overlap.x && d.y <= overlap.y && d.x + d.w >= 40 && d.y + d.h >= 40),
        "{:?}",
        frame.damage
    );
}

#[test]
fn a_smaller_clip_rebuilds_the_nodes_it_now_hides() {
    let decl = Decl::named("root", NodeKind::Panel).child(
        colored("s", NodeKind::Scroll, Rgba::rgb(240, 240, 240)).child(colored(
            "k",
            NodeKind::Container,
            RED,
        )),
    );
    let mut tree = build(&decl, 100.0, 100.0, 1.0);
    let root = tree.root().expect("root");
    let s = child(&tree, root, "s");
    let k = child(&tree, s, "k");
    sized(&mut tree, s, 50.0, 40.0);
    absolute_at(&mut tree, k, 0.0, 30.0, 10.0, 10.0);
    settle(&mut tree);
    let mut state = PaintState::new();
    let before = paint(&mut tree, &mut state);
    let has_red = |l: &DrawList| {
        l.cmds
            .iter()
            .any(|c| matches!(c, DrawCmd::Rect { fill: Fill::Solid(c), .. } if *c == RED))
    };
    assert!(has_red(&before.list));
    sized(&mut tree, s, 50.0, 20.0);
    settle(&mut tree);
    let after = paint(&mut tree, &mut state);
    assert!(!has_red(&after.list), "the child lies below the new clip");
    assert_eq!(after.list, paint(&mut tree, &mut PaintState::new()).list);
}

#[test]
fn a_child_added_or_removed_damages_only_its_own_bounds() {
    // A label that comes and goes over a large picture (a hover name in a viewport) repaints
    // the label, not the picture and its siblings.
    let decl = |extra: bool| {
        let mut d = colored("root", NodeKind::Panel, Rgba::rgb(250, 250, 250))
            .child(colored("a", NodeKind::Container, RED))
            .child(colored("b", NodeKind::Container, Rgba::rgb(30, 30, 200)));
        if extra {
            d = d.child(colored("c", NodeKind::Container, Rgba::rgb(1, 2, 3)));
        }
        d
    };
    let mut tree = pair(1.0);
    let mut state = PaintState::new();
    paint(&mut tree, &mut state);
    let root = tree.root().expect("root");
    let kept =
        |tree: &UiTree| ["a", "b"].map(|n| tree.physical_rect(child(tree, root, n)).expect("live"));
    let before = kept(&tree);
    let meets = |d: &PhysRect, p: &PhysRect| {
        p.x < d.x + d.w && d.x < p.x + p.w && p.y < d.y + d.h && d.y < p.y + p.h
    };
    tree.reconcile(&decl(true)).expect("adds");
    let c = child(&tree, root, "c");
    sized(&mut tree, c, 10.0, 10.0);
    settle(&mut tree);
    assert_eq!(kept(&tree), before, "the siblings stay where they were");
    let added = tree.physical_rect(c).expect("live");
    let frame = paint(&mut tree, &mut state);
    assert!(
        frame.damage.iter().any(|d| meets(d, &added)),
        "{:?}",
        frame.damage
    );
    for p in &before {
        assert!(
            !frame.damage.iter().any(|d| meets(d, p)),
            "{:?}",
            frame.damage
        );
    }
    tree.reconcile(&decl(false)).expect("removes");
    settle(&mut tree);
    let frame = paint(&mut tree, &mut state);
    assert!(
        frame.damage.iter().any(|d| meets(d, &added)),
        "{:?}",
        frame.damage
    );
    for p in &before {
        assert!(
            !frame.damage.iter().any(|d| meets(d, p)),
            "{:?}",
            frame.damage
        );
    }
    assert_eq!(frame.list, paint(&mut tree, &mut PaintState::new()).list);
}

/// A surface whose nodes come and go keeps the commands of the nodes it shows, not the most
/// each slot ever held.
#[test]
fn a_node_that_went_leaves_no_room_for_its_commands() {
    struct Curve;
    impl PaintHooks for Curve {
        fn custom(&mut self, _: UiNode, rect: PhysRect, out: &mut DrawList) {
            for i in 0..100 {
                let points = [[rect.x, rect.y + i], [rect.x + 5, rect.y]];
                out.polyline(&points, 1, RED);
            }
        }
    }
    let shown = |name: &str, kind: NodeKind| {
        colored("root", NodeKind::Panel, RED).child(colored(name, kind, RED))
    };
    let mut tree = build(&shown("curve", NodeKind::Canvas), 100.0, 60.0, 1.0);
    let mut state = PaintState::new();
    let mut frame = PaintFrame::default();
    let mut show = |name: &str, kind: NodeKind, emptied: bool| {
        if emptied {
            // The slot is free, and taken again before the next paint.
            let bare = colored("root", NodeKind::Panel, RED);
            tree.reconcile(&bare).expect("declares");
        }
        tree.reconcile(&shown(name, kind)).expect("declares");
        let node = child(&tree, tree.root().expect("root"), name);
        sized(&mut tree, node, 30.0, 20.0);
        settle(&mut tree);
        tree.paint_pass(&mut state, &mut Curve, &mut frame);
        state.room()
    };
    let plain = show("plain", NodeKind::Container, false);
    for emptied in [false, true] {
        let curve = show("curve", NodeKind::Canvas, emptied);
        assert!(curve > plain + 200, "{curve} against {plain}");
        assert_eq!(show("plain", NodeKind::Container, emptied), plain);
    }
}
