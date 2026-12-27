//! Hit testing: clip, scroll, overlay order, pass-through, disabled and hidden nodes, the path.

use atlas_ui_style::component::StateFlags;

use crate::input::test_support::{boxed, flow, key, lay, node, put, scene};
use crate::input::{HitMode, NodeProps};
use crate::{Decl, InputRouter, NodeKind};

const NAMES: [&str; 11] = [
    "root", "a", "b", "c", "pop", "f", "row0", "row1", "row2", "scroll", "g",
]; // fixed: the node names of these scenes

fn hit(router: &InputRouter, tree: &crate::UiTree, x: f32, y: f32) -> Option<&'static str> {
    router.hit_test(tree, [x, y]).map(|h| {
        NAMES
            .iter()
            .find(|n| tree.local_key(h.node) == Some(crate::LocalKey::named(n)))
            .copied()
            .unwrap_or("?")
    })
}

#[test]
fn the_topmost_sibling_wins_and_the_edges_are_half_open() {
    let mut tree = scene(&boxed("root").child(boxed("a")).child(boxed("b")));
    put(&mut tree, "root/a", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/b", [50.0, 50.0, 100.0, 100.0]);
    lay(&mut tree);
    let router = InputRouter::new();
    assert_eq!(hit(&router, &tree, 10.0, 10.0), Some("a"));
    assert_eq!(hit(&router, &tree, 75.0, 75.0), Some("b"));
    assert_eq!(hit(&router, &tree, 150.0, 150.0), Some("root"));
    assert_eq!(hit(&router, &tree, 49.9, 49.9), Some("a"));
    assert_eq!(hit(&router, &tree, 100.0, 10.0), Some("root"));
    assert_eq!(hit(&router, &tree, 0.0, 0.0), Some("a"));
    assert_eq!(hit(&router, &tree, 800.0, 10.0), None);
}

#[test]
fn the_result_carries_the_path_from_the_root() {
    let decl = boxed("root").child(boxed("a").child(boxed("b")));
    let mut tree = scene(&decl);
    put(&mut tree, "root/a", [10.0, 10.0, 200.0, 200.0]);
    put(&mut tree, "root/a/b", [10.0, 10.0, 50.0, 50.0]);
    lay(&mut tree);
    let h = InputRouter::new()
        .hit_test(&tree, [30.0, 30.0])
        .expect("a hit");
    let path: Vec<_> = h.path.iter().map(|n| tree.key(*n).expect("live")).collect();
    assert_eq!(
        path,
        vec![
            key(&tree, "root"),
            key(&tree, "root/a"),
            key(&tree, "root/a/b")
        ]
    );
    assert_eq!(h.node, node(&tree, "root/a/b"));
}

#[test]
fn an_overlay_is_above_its_flow_siblings_whatever_the_declaration_order() {
    let decl = boxed("root").child(boxed("pop")).child(boxed("f"));
    let mut tree = scene(&decl);
    put(&mut tree, "root/pop", [20.0, 20.0, 100.0, 100.0]);
    flow(&mut tree, "root/f", 300.0, 300.0);
    lay(&mut tree);
    let router = InputRouter::new();
    assert_eq!(hit(&router, &tree, 50.0, 50.0), Some("pop"));
    assert_eq!(hit(&router, &tree, 200.0, 200.0), Some("f"));
}

#[test]
fn an_open_popup_is_above_everything_wherever_it_is_declared() {
    let popup = |name: &str| Decl::named(name, NodeKind::Popup).child(boxed("c"));
    let decl = boxed("root")
        .child(boxed("a").child(popup("pop")))
        .child(boxed("b").child(popup("g")));
    let mut tree = scene(&decl);
    put(&mut tree, "root/a", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/b", [0.0, 100.0, 100.0, 100.0]);
    // It leaves the box that declares it and lies over the next one.
    put(&mut tree, "root/a/pop", [10.0, 50.0, 50.0, 100.0]);
    put(&mut tree, "root/a/pop/c", [0.0, 0.0, 50.0, 80.0]);
    put(&mut tree, "root/b/g", [30.0, 0.0, 50.0, 50.0]);
    put(&mut tree, "root/b/g/c", [0.0, 0.0, 50.0, 50.0]);
    lay(&mut tree);
    let (pop, g) = (key(&tree, "root/a/pop"), key(&tree, "root/b/g"));
    let mut router = InputRouter::new();
    let mut out = Vec::new();
    assert_eq!(hit(&router, &tree, 20.0, 120.0), Some("b"), "not open");
    router.push_scope(&mut tree, pop, None, &mut out).unwrap();
    assert_eq!(hit(&router, &tree, 20.0, 120.0), Some("c"));
    assert_eq!(hit(&router, &tree, 20.0, 140.0), Some("pop"));
    assert_eq!(
        hit(&router, &tree, 70.0, 120.0),
        Some("c"),
        "past the popup"
    );
    let found = router.hit_test(&tree, [20.0, 120.0]).unwrap();
    let path: Vec<_> = found.path.iter().map(|n| tree.key(*n).unwrap()).collect();
    let names = ["root", "root/a", "root/a/pop", "root/a/pop/c"];
    assert_eq!(path, names.map(|n| key(&tree, n)), "the path from the root");
    // Both open: the last opened is above.
    router.push_scope(&mut tree, g, None, &mut out).unwrap();
    let found = router.hit_test(&tree, [40.0, 120.0]).unwrap();
    assert_eq!(tree.key(found.path[2]), Some(g));
    let found = router.hit_test(&tree, [20.0, 120.0]).unwrap();
    assert_eq!(tree.key(found.path[2]), Some(pop));
    // A hidden parent hides it.
    let a = node(&tree, "root/a");
    let _ = tree.set_visible(a, false);
    assert_eq!(hit(&router, &tree, 20.0, 120.0), Some("b"));
}

#[test]
fn pass_ignores_the_node_and_its_subtree() {
    let decl = boxed("root")
        .child(boxed("a"))
        .child(boxed("b").child(boxed("c")));
    let mut tree = scene(&decl);
    put(&mut tree, "root/a", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/b", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/b/c", [0.0, 0.0, 50.0, 50.0]);
    lay(&mut tree);
    let mut router = InputRouter::new();
    assert_eq!(hit(&router, &tree, 10.0, 10.0), Some("c"));
    router.set_props(key(&tree, "root/b"), NodeProps::new().hit(HitMode::Pass));
    assert_eq!(hit(&router, &tree, 10.0, 10.0), Some("a"));
}

#[test]
fn children_mode_hits_a_child_but_never_the_node_itself() {
    let decl = boxed("root")
        .child(boxed("a"))
        .child(boxed("g").child(boxed("c")));
    let mut tree = scene(&decl);
    put(&mut tree, "root/a", [0.0, 0.0, 200.0, 200.0]);
    put(&mut tree, "root/g", [0.0, 0.0, 200.0, 200.0]);
    put(&mut tree, "root/g/c", [0.0, 0.0, 50.0, 50.0]);
    lay(&mut tree);
    let mut router = InputRouter::new();
    router.set_props(
        key(&tree, "root/g"),
        NodeProps::new().hit(HitMode::Children),
    );
    assert_eq!(hit(&router, &tree, 10.0, 10.0), Some("c"));
    assert_eq!(hit(&router, &tree, 100.0, 100.0), Some("a"));
}

#[test]
fn disabled_and_hidden_nodes_are_never_hit() {
    let decl = boxed("root").child(boxed("a")).child(boxed("b"));
    let mut tree = scene(&decl);
    put(&mut tree, "root/a", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/b", [0.0, 0.0, 100.0, 100.0]);
    lay(&mut tree);
    let router = InputRouter::new();
    let b = node(&tree, "root/b");
    tree.set_flags(b, StateFlags::DISABLED).unwrap();
    assert_eq!(hit(&router, &tree, 10.0, 10.0), Some("a"));
    tree.set_flags(b, StateFlags::NONE).unwrap();
    assert_eq!(hit(&router, &tree, 10.0, 10.0), Some("b"));
    tree.set_visible(b, false).unwrap();
    assert_eq!(hit(&router, &tree, 10.0, 10.0), Some("a"));
}

fn scroll_scene() -> crate::UiTree {
    let rows = Decl::named("scroll", NodeKind::Scroll)
        .child(boxed("row0"))
        .child(boxed("row1"))
        .child(boxed("row2"));
    let mut tree = scene(&boxed("root").child(rows));
    put(&mut tree, "root/scroll", [0.0, 0.0, 100.0, 100.0]);
    for (i, r) in ["row0", "row1", "row2"].iter().enumerate() {
        put(
            &mut tree,
            &format!("root/scroll/{r}"),
            [0.0, 50.0 * i as f32, 100.0, 50.0],
        );
    }
    lay(&mut tree);
    tree
}

#[test]
fn a_scroll_viewport_clips_its_children() {
    let tree = scroll_scene();
    let router = InputRouter::new();
    assert_eq!(hit(&router, &tree, 10.0, 60.0), Some("row1"));
    // row2 spans y 100..150 in layout, outside the viewport: the hit is the root.
    assert_eq!(hit(&router, &tree, 10.0, 120.0), Some("root"));
}

/// A stack of the dock clips its panels in paint (a rounded card), so a part of a panel outside
/// the stack is not drawn and is not hit either.
#[test]
fn a_tab_group_clips_its_panels_like_its_paint() {
    let stack = Decl::named("scroll", NodeKind::TabGroup).child(boxed("row2"));
    let mut tree = scene(&boxed("root").child(stack));
    put(&mut tree, "root/scroll", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/scroll/row2", [0.0, 50.0, 100.0, 100.0]);
    lay(&mut tree);
    let mut router = InputRouter::new();
    // Visited outside its box (a popup under it overflows), it still clips its panels.
    router.set_props(key(&tree, "root/scroll"), NodeProps::new().overflow());
    assert_eq!(hit(&router, &tree, 10.0, 60.0), Some("row2"));
    assert_eq!(hit(&router, &tree, 10.0, 120.0), Some("root"));
}

#[test]
fn a_scrolled_viewport_hits_the_row_that_is_drawn_there() {
    let mut tree = scroll_scene();
    let scroll = node(&tree, "root/scroll");
    tree.scroll_to(scroll, [0.0, 50.0]).unwrap();
    let router = InputRouter::new();
    assert_eq!(hit(&router, &tree, 10.0, 10.0), Some("row1"));
    assert_eq!(hit(&router, &tree, 10.0, 60.0), Some("row2"));
}

#[test]
fn an_overflow_node_lets_a_popup_outside_it_be_hit() {
    let decl = boxed("root").child(boxed("a").child(boxed("pop")));
    let mut tree = scene(&decl);
    put(&mut tree, "root/a", [0.0, 0.0, 100.0, 50.0]);
    put(&mut tree, "root/a/pop", [0.0, 60.0, 100.0, 100.0]);
    lay(&mut tree);
    let mut router = InputRouter::new();
    assert_eq!(hit(&router, &tree, 10.0, 100.0), Some("root"));
    router.set_props(key(&tree, "root/a"), NodeProps::new().overflow());
    assert_eq!(hit(&router, &tree, 10.0, 100.0), Some("pop"));
    assert_eq!(hit(&router, &tree, 10.0, 20.0), Some("a"));
}

#[test]
fn equal_rectangles_tie_deterministically_to_the_later_sibling() {
    let decl = boxed("root").child(boxed("a")).child(boxed("b"));
    let mut tree = scene(&decl);
    put(&mut tree, "root/a", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/b", [0.0, 0.0, 100.0, 100.0]);
    lay(&mut tree);
    let router = InputRouter::new();
    for _ in 0..3 {
        assert_eq!(hit(&router, &tree, 10.0, 10.0), Some("b"));
    }
}

#[test]
fn a_clipping_node_visited_through_overflow_still_clips_its_children() {
    let decl = boxed("root").child(Decl::named("scroll", NodeKind::Scroll).child(boxed("row0")));
    let mut tree = scene(&decl);
    put(&mut tree, "root/scroll", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/scroll/row0", [0.0, 150.0, 100.0, 50.0]);
    lay(&mut tree);
    let mut router = InputRouter::new();
    router.set_props(key(&tree, "root/scroll"), NodeProps::new().overflow());
    assert_eq!(hit(&router, &tree, 10.0, 160.0), Some("root"));
    router.set_props(
        key(&tree, "root/scroll"),
        NodeProps::new().overflow().clip(false),
    );
    assert_eq!(hit(&router, &tree, 10.0, 160.0), Some("row0"));
}

#[test]
fn an_open_popup_is_hit_above_everything_as_it_is_drawn() {
    // A popup inside a scrolled, clipping stack; a later overlay sibling over the same place.
    let popup = Decl::named("pop", NodeKind::Popup).child(boxed("c"));
    let stack = Decl::named("scroll", NodeKind::Scroll).child(boxed("row0").child(popup));
    let decl = boxed("root").child(stack).child(boxed("b"));
    let mut tree = scene(&decl);
    put(&mut tree, "root/scroll", [0.0, 0.0, 100.0, 100.0]);
    put(&mut tree, "root/scroll/row0", [0.0, 0.0, 100.0, 300.0]);
    put(
        &mut tree,
        "root/scroll/row0/pop",
        [60.0, 80.0, 100.0, 100.0],
    );
    put(
        &mut tree,
        "root/scroll/row0/pop/c",
        [10.0, 10.0, 20.0, 20.0],
    );
    put(&mut tree, "root/b", [0.0, 0.0, 800.0, 600.0]);
    lay(&mut tree);
    let mut router = InputRouter::new();
    assert_eq!(hit(&router, &tree, 120.0, 150.0), Some("b"));
    let pop = key(&tree, "root/scroll/row0/pop");
    router
        .push_scope(&mut tree, pop, None, &mut Vec::new())
        .unwrap();
    assert_eq!(hit(&router, &tree, 120.0, 150.0), Some("pop"));
    assert_eq!(hit(&router, &tree, 75.0, 95.0), Some("c"));
    assert_eq!(hit(&router, &tree, 161.0, 150.0), Some("b"), "outside it");
    let path = router.hit_test(&tree, [75.0, 95.0]).expect("a hit").path;
    let path: Vec<_> = path.iter().filter_map(|n| tree.key(*n)).collect();
    let want = [
        "root",
        "root/scroll",
        "root/scroll/row0",
        "root/scroll/row0/pop",
        "root/scroll/row0/pop/c",
    ];
    assert_eq!(path, want.map(|p| key(&tree, p)));
    // It is drawn scrolled with what holds it.
    let scroll = node(&tree, "root/scroll");
    tree.scroll_to(scroll, [0.0, 50.0]).unwrap();
    assert_eq!(hit(&router, &tree, 75.0, 45.0), Some("c"));
    assert_eq!(hit(&router, &tree, 75.0, 175.0), Some("b"));
    tree.scroll_to(scroll, [0.0, 0.0]).unwrap();
    // Hidden, or inside a hidden node, it is not hit.
    let row = node(&tree, "root/scroll/row0");
    tree.set_visible(row, false).unwrap();
    assert_eq!(hit(&router, &tree, 120.0, 150.0), Some("b"));
    tree.set_visible(row, true).unwrap();
    let n = node(&tree, "root/scroll/row0/pop");
    tree.set_visible(n, false).unwrap();
    assert_eq!(hit(&router, &tree, 120.0, 150.0), Some("b"));
}
