//! The declare-and-reconcile step: keep, remove, replace, move and refuse.

use atlas_ui_style::component::StateFlags;

use crate::errors::DUPLICATE_KEY;
use crate::test_support::{at, check_invariants, label, screen, snapshot};
use crate::{Decl, Dirty, NodeKind, UiTree};

#[test]
fn the_same_declared_tree_twice_changes_nothing_and_marks_nothing_dirty() {
    let mut tree = UiTree::new();
    let decl = screen(&["a", "b", "c"]);
    let first = tree.reconcile(&decl).unwrap();
    assert_eq!(first.created, 5);
    let before = snapshot(&tree);
    let handles: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|n| at(&tree, &["root", "group", n]))
        .collect();
    tree.clear_dirty_all();

    let again = tree.reconcile(&decl).unwrap();
    assert_eq!(
        (again.created, again.removed, again.moved, again.updated),
        (0, 0, 0, 0)
    );
    assert_eq!(snapshot(&tree), before);
    for (name, handle) in ["a", "b", "c"].iter().zip(handles) {
        assert_eq!(at(&tree, &["root", "group", name]), handle);
    }
    let mut stack = vec![tree.root().unwrap()];
    while let Some(node) = stack.pop() {
        assert_eq!(tree.dirty(node), Some(Dirty::NONE));
        stack.extend(tree.children(node));
    }
}

/// Panels moved at random between two groups, grown after each move: the tree kept through the
/// moves is laid out as one made from nothing.
#[test]
fn moved_anchored_nodes_are_laid_out_as_in_a_fresh_tree() {
    use crate::layout::{LayoutSurface, Len, NoMeasure};
    let mut rng = crate::test_support::Rng(7);
    let surface = LayoutSurface {
        width: 400.0,
        height: 300.0,
        ..LayoutSurface::default()
    };
    let mut tree = UiTree::new();
    tree.set_layout_surface(surface).unwrap();
    for step in 0..200 {
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for n in ["a", "b", "c", "d"] {
            match rng.below(5) {
                0 | 1 => left.push(n),
                2 | 3 => right.push(n),
                _ => {}
            }
        }
        let decl = anchored_screen(&left, Some(&right));
        let mut fresh = UiTree::new();
        fresh.set_layout_surface(surface).unwrap();
        let height = 10.0 + rng.below(40) as f32;
        let mut rects = Vec::new();
        for t in [&mut tree, &mut fresh] {
            t.reconcile(&decl).unwrap();
            // First the move alone, then a change inside the moved panels.
            t.layout_pass(&mut NoMeasure).unwrap();
            let paths: Vec<Vec<&str>> = left
                .iter()
                .map(|n| vec!["root", "left", n])
                .chain(right.iter().map(|n| vec!["root", "right", "deep", n]))
                .collect();
            for p in &paths {
                let mut inside = p.clone();
                inside.push("inside");
                let node = at(t, &inside);
                let mut style = t.layout_style(node).cloned().unwrap();
                style.measured = false;
                style.height = Len::Px(height);
                t.set_layout_style(node, style).unwrap();
            }
            t.layout_pass(&mut NoMeasure).unwrap();
            let all: Vec<_> = paths.iter().map(|p| t.layout_abs_rect(at(t, p))).collect();
            rects.push(all);
        }
        assert_eq!(rects[0], rects[1], "step {step}");
        check_invariants(&tree);
    }
}

/// `root` with `left` and `right`, each a group of the anchored panels named in it, every panel
/// with a label inside.
fn anchored_screen(left: &[&str], right: Option<&[&str]>) -> Decl {
    let panel = |n: &&str| {
        Decl::named(n, NodeKind::Panel)
            .anchored()
            .child(label("inside"))
    };
    let mut root = Decl::named("root", NodeKind::Panel)
        .child(Decl::named("left", NodeKind::Container).children(left.iter().map(panel)));
    if let Some(right) = right {
        let deep = Decl::named("deep", NodeKind::Container).children(right.iter().map(panel));
        root = root.child(Decl::named("right", NodeKind::Container).child(deep));
    }
    root
}

#[test]
fn an_anchored_node_keeps_its_identity_and_state_wherever_it_goes() {
    use crate::layout::{LayoutSurface, NoMeasure};
    let mut tree = UiTree::new();
    tree.set_layout_surface(LayoutSurface {
        width: 400.0,
        height: 300.0,
        ..LayoutSurface::default()
    })
    .unwrap();
    tree.reconcile(&anchored_screen(&["a", "b"], Some(&["c"])))
        .unwrap();
    tree.layout_pass(&mut NoMeasure).unwrap();
    let a = at(&tree, &["root", "left", "a"]);
    let inside = at(&tree, &["root", "left", "a", "inside"]);
    tree.view_state(a).unwrap().caret = 7;
    // Into the other group, whose parent is new in the next one; then back while its group goes.
    let steps: [(&[&str], Option<&[&str]>); 5] = [
        (&["b"], Some(&["c", "a"])),
        (&["a", "b", "c"], None),
        (&[], Some(&["a", "c", "b"])),
        (&["c", "a"], Some(&["b"])),
        (&["b", "c", "a"], None),
    ];
    for (step, (left, right)) in steps.into_iter().enumerate() {
        let stats = tree.reconcile(&anchored_screen(left, right)).unwrap();
        let path: &[&str] = if left.contains(&"a") {
            &["root", "left", "a"]
        } else {
            &["root", "right", "deep", "a"]
        };
        assert_eq!(at(&tree, path), a, "{left:?} {right:?}");
        let mut under = path.to_vec();
        under.push("inside");
        assert_eq!(at(&tree, &under), inside, "what it holds too");
        assert_eq!(tree.view_state(a).unwrap().caret, 7);
        assert!(stats.created <= 2 && stats.removed <= 2, "{stats:?}");
        check_invariants(&tree);
        tree.layout_pass(&mut NoMeasure).unwrap();
        // The same as a tree made from nothing.
        let mut fresh = UiTree::new();
        fresh.set_layout_surface(tree.layout_surface()).unwrap();
        fresh.reconcile(&anchored_screen(left, right)).unwrap();
        fresh.layout_pass(&mut NoMeasure).unwrap();
        let there = at(&fresh, path);
        // And it follows what it holds from its new place.
        let grow = |t: &mut UiTree, node| {
            let mut style = t.layout_style(node).cloned().unwrap();
            style.measured = false;
            style.height = crate::layout::Len::Px(20.0 + 7.0 * step as f32);
            t.set_layout_style(node, style).unwrap();
            t.layout_pass(&mut NoMeasure).unwrap();
        };
        grow(&mut tree, inside);
        let there_inside = at(&fresh, &under);
        grow(&mut fresh, there_inside);
        assert_eq!(
            tree.layout_abs_rect(a).map(|r| (r.y, r.h)),
            fresh.layout_abs_rect(there).map(|r| (r.y, r.h)),
            "{left:?} {right:?}"
        );
    }
    // One anchored key twice is refused and changes nothing.
    let before = snapshot(&tree);
    let err = tree
        .reconcile(&anchored_screen(&["a"], Some(&["a"])))
        .unwrap_err();
    assert_eq!(err.code(), DUPLICATE_KEY.code);
    assert_eq!(snapshot(&tree), before);
    // Declared no more, it goes.
    tree.reconcile(&anchored_screen(&["b"], None)).unwrap();
    assert!(tree.kind(a).is_none());
    check_invariants(&tree);
}

#[test]
fn a_changed_label_marks_only_that_node_style_paint_and_layout_and_the_summary_of_its_ancestors() {
    let mut tree = UiTree::new();
    tree.reconcile(&screen(&["a", "b", "c"])).unwrap();
    tree.clear_dirty_all();

    let mut decl = screen(&["a", "b", "c"]);
    decl.children[0].children[1].text = "B".to_owned();
    let stats = tree.reconcile(&decl).unwrap();
    assert_eq!(stats.updated, 1);

    assert_eq!(
        tree.dirty(at(&tree, &["root", "group", "b"])),
        // A label is a measured leaf: its size depends on its text, so `LAYOUT` too (UI-R2).
        Some(Dirty::STYLE.with(Dirty::PAINT).with(Dirty::LAYOUT))
    );
    assert_eq!(
        tree.dirty(at(&tree, &["root", "group"])),
        Some(Dirty::CHILDREN)
    );
    assert_eq!(tree.dirty(at(&tree, &["root"])), Some(Dirty::CHILDREN));
    for name in ["a", "c"] {
        assert_eq!(
            tree.dirty(at(&tree, &["root", "group", name])),
            Some(Dirty::NONE)
        );
    }
}

#[test]
fn a_reorder_is_a_move_and_keeps_state() {
    let mut tree = UiTree::new();
    tree.reconcile(&screen(&["a", "b", "c"])).unwrap();
    let handles: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|n| at(&tree, &["root", "group", n]))
        .collect();
    for (i, handle) in handles.iter().enumerate() {
        tree.view_state(*handle).unwrap().caret = i as u32 + 10;
    }
    tree.clear_dirty_all();

    let stats = tree.reconcile(&screen(&["c", "a", "b"])).unwrap();
    assert_eq!((stats.created, stats.removed, stats.moved), (0, 0, 1));
    let group = at(&tree, &["root", "group"]);
    let order: Vec<_> = tree.children(group).collect();
    assert_eq!(order, vec![handles[2], handles[0], handles[1]]);
    for (i, handle) in handles.iter().enumerate() {
        assert_eq!(tree.view_state(*handle).unwrap().caret, i as u32 + 10);
    }
    let dirty = tree.dirty(group).unwrap();
    assert!(dirty.contains(Dirty::STRUCTURE) && dirty.contains(Dirty::LAYOUT));
    assert_eq!(tree.dirty(handles[0]), Some(Dirty::NONE));
    check_invariants(&tree);
}

#[test]
fn a_missing_key_removes_the_node_and_keeps_its_view_state_for_the_grace_frames() {
    let mut tree = UiTree::new();
    tree.set_grace_frames(3);
    tree.reconcile(&screen(&["a", "b", "c"])).unwrap();
    let b = at(&tree, &["root", "group", "b"]);
    let b_key = tree.key(b).unwrap();
    tree.view_state(b).unwrap().caret = 77;

    let without = screen(&["a", "c"]);
    let stats = tree.reconcile(&without).unwrap();
    assert_eq!(stats.removed, 1);
    assert!(!tree.contains(b));
    assert_eq!(tree.find(b_key), None);
    assert_eq!(tree.len(), 4);
    for _ in 0..3 {
        assert_eq!(tree.view_state_by_key(b_key).unwrap().caret, 77);
        tree.reconcile(&without).unwrap();
    }
    assert_eq!(tree.view_state_by_key(b_key).unwrap().caret, 77);
    tree.reconcile(&without).unwrap();
    assert!(tree.view_state_by_key(b_key).is_none());
    check_invariants(&tree);
}

#[test]
fn a_node_back_inside_the_grace_period_gets_its_state_again() {
    let mut tree = UiTree::new();
    tree.reconcile(&screen(&["a", "b"])).unwrap();
    let b = at(&tree, &["root", "group", "b"]);
    tree.view_state(b).unwrap().expanded = true;
    tree.reconcile(&screen(&["a"])).unwrap();
    tree.reconcile(&screen(&["a", "b"])).unwrap();
    let back = at(&tree, &["root", "group", "b"]);
    assert_ne!(back, b, "a new node, the old handle stays stale");
    assert!(tree.view_state(back).unwrap().expanded);
}

#[test]
fn a_changed_kind_replaces_the_node() {
    let mut tree = UiTree::new();
    tree.reconcile(&screen(&["a", "b"])).unwrap();
    let old = at(&tree, &["root", "group", "b"]);
    let old_key = tree.key(old).unwrap();
    tree.view_state(old).unwrap().caret = 9;

    let mut decl = screen(&["a", "b"]);
    decl.children[0].children[1].kind = NodeKind::Button;
    let stats = tree.reconcile(&decl).unwrap();
    assert_eq!((stats.created, stats.removed), (1, 1));
    let new = at(&tree, &["root", "group", "b"]);
    assert!(!tree.contains(old));
    assert_eq!(tree.kind(new), Some(NodeKind::Button));
    assert_ne!(tree.key(new), Some(old_key));
    assert_eq!(
        tree.view_state(new).unwrap().caret,
        0,
        "state is not shared"
    );
    check_invariants(&tree);
}

#[test]
fn a_duplicate_sibling_key_is_a_coded_error_and_changes_nothing() {
    let mut tree = UiTree::new();
    tree.reconcile(&screen(&["a", "b"])).unwrap();
    tree.clear_dirty_all();
    let before = snapshot(&tree);
    let frame = tree.frame();

    let mut decl = screen(&["a", "b"]);
    decl.children[0].children.push(label("a"));
    decl.children[0].children.push(label("z"));
    let err = tree.reconcile(&decl).unwrap_err();
    assert_eq!(err.code(), DUPLICATE_KEY.code);
    assert_eq!(snapshot(&tree), before);
    assert_eq!(tree.frame(), frame);
    assert_eq!(tree.dirty(tree.root().unwrap()), Some(Dirty::NONE));

    // A duplicate with another kind is still a duplicate: the key is the identity.
    let mut other = screen(&["a"]);
    other.children[0]
        .children
        .push(Decl::named("a", NodeKind::Button));
    assert_eq!(
        tree.reconcile(&other).unwrap_err().code(),
        DUPLICATE_KEY.code
    );
    // The same key under different parents is fine.
    let decl = Decl::named("root", NodeKind::Panel)
        .child(Decl::named("x", NodeKind::Container).child(label("a")))
        .child(Decl::named("y", NodeKind::Container).child(label("a")));
    tree.reconcile(&decl).unwrap();
    check_invariants(&tree);
}

#[test]
fn a_new_node_is_fully_dirty_and_a_new_root_replaces_the_old_tree() {
    let mut tree = UiTree::new();
    tree.reconcile(&screen(&["a"])).unwrap();
    tree.clear_dirty_all();
    tree.reconcile(&screen(&["a", "b"])).unwrap();
    let b = at(&tree, &["root", "group", "b"]);
    let all = Dirty::STRUCTURE
        .with(Dirty::LAYOUT)
        .with(Dirty::STYLE)
        .with(Dirty::PAINT);
    assert_eq!(tree.dirty(b), Some(all));

    let old_root = tree.root().unwrap();
    tree.reconcile(&Decl::named("other", NodeKind::Panel))
        .unwrap();
    assert!(!tree.contains(old_root));
    assert_eq!(tree.len(), 1);
    check_invariants(&tree);
}

#[test]
fn a_stale_node_handle_is_rejected_after_removal_and_slot_reuse() {
    let mut tree = UiTree::new();
    tree.reconcile(&screen(&["a", "b"])).unwrap();
    let b = at(&tree, &["root", "group", "b"]);
    tree.reconcile(&screen(&["a"])).unwrap();
    tree.reconcile(&screen(&["a", "n"])).unwrap();
    let n = at(&tree, &["root", "group", "n"]);
    assert_eq!(n.index(), b.index(), "the freed slot is reused");
    assert_ne!(n.generation(), b.generation());
    assert!(!tree.contains(b) && tree.contains(n));
    assert_eq!(tree.kind(b), None);
    assert_eq!(tree.text(b), None);
    assert_eq!(tree.dirty(b), None);
    assert!(tree.set_flags(b, StateFlags::HOVER).is_err());
    assert!(tree.set_visible(b, false).is_err());
    assert!(tree.view_state(b).is_none());
}

#[test]
fn a_part_reconciles_like_the_whole_tree_and_leaves_the_rest_alone() {
    let whole = |rows: &[&str], side: &str| {
        Decl::named("root", NodeKind::Panel)
            .child(Decl::named("list", NodeKind::List).children(rows.iter().map(|n| label(n))))
            .child(label(side))
    };
    let mut tree = UiTree::new();
    tree.reconcile(&whole(&["a", "b", "c"], "x")).unwrap();
    let (b, side) = (at(&tree, &["root", "list", "b"]), at(&tree, &["root", "x"]));
    let key = tree.key(at(&tree, &["root", "list"])).unwrap();
    tree.clear_dirty_all();
    let rows = ["b", "c", "d"];
    let part = Decl::named("list", NodeKind::List).children(rows.iter().map(|n| label(n)));
    let stats = tree.reconcile_part(key, &part).unwrap().unwrap();
    assert_eq!(
        (stats.created, stats.removed, stats.moved, stats.updated),
        (1, 1, 0, 0)
    );
    assert_eq!(
        at(&tree, &["root", "list", "b"]),
        b,
        "a kept row keeps its node"
    );
    assert_eq!(tree.dirty(side), Some(Dirty::NONE));
    check_invariants(&tree);
    // The whole declaration after it still sees what went, and then finds nothing to do.
    let next = tree.reconcile(&whole(&rows, "y")).unwrap();
    assert_eq!((next.created, next.removed), (1, 1));
    let again = tree.reconcile(&whole(&rows, "y")).unwrap();
    assert_eq!(
        (again.created, again.removed, again.moved, again.updated),
        (0, 0, 0, 0)
    );
    // A refused part changes nothing, and an unknown key is told apart.
    let before = snapshot(&tree);
    let twice = Decl::named("list", NodeKind::List).children([label("a"), label("a")]);
    assert_eq!(
        tree.reconcile_part(key, &twice).unwrap_err().code(),
        DUPLICATE_KEY.code
    );
    assert_eq!(snapshot(&tree), before);
    tree.reconcile(&Decl::named("other", NodeKind::Panel))
        .unwrap();
    assert_eq!(tree.reconcile_part(key, &part).unwrap(), None);
}

#[test]
fn a_part_takes_the_properties_of_its_own_node() {
    let whole = |text: &str| {
        Decl::named("root", NodeKind::Panel)
            .child(Decl::named("side", NodeKind::Label).text(text))
            .child(label("x"))
    };
    let (mut parted, mut entire) = (UiTree::new(), UiTree::new());
    parted.reconcile(&whole("a")).unwrap();
    entire.reconcile(&whole("a")).unwrap();
    let side = at(&parted, &["root", "side"]);
    let part = Decl::named("side", NodeKind::Label).text("b");
    let key = parted.key(side).unwrap();
    let stats = parted.reconcile_part(key, &part).unwrap().unwrap();
    assert_eq!(stats.updated, 1);
    entire.reconcile(&whole("b")).unwrap();
    assert_eq!(snapshot(&parted), snapshot(&entire));
    assert_eq!(parted.text(side), Some("b"));
}

#[test]
fn the_parts_of_a_frame_age_the_view_state_once() {
    let whole = |rows: &[&str]| {
        Decl::named("root", NodeKind::Panel)
            .child(Decl::named("list", NodeKind::List).children(rows.iter().map(|n| label(n))))
    };
    let mut tree = UiTree::new();
    tree.set_grace_frames(2);
    tree.reconcile(&whole(&["a", "b"])).unwrap();
    let (list, b) = (
        at(&tree, &["root", "list"]),
        at(&tree, &["root", "list", "b"]),
    );
    let (key, gone) = (tree.key(list).unwrap(), tree.key(b).unwrap());
    tree.view_state(b).unwrap().caret = 3;
    let part = Decl::named("list", NodeKind::List).child(label("a"));
    tree.advance_frame();
    for _ in 0..20 {
        tree.reconcile_part(key, &part).unwrap();
    }
    assert!(
        tree.view_state_by_key(gone).is_some(),
        "twenty parts are one frame"
    );
    for _ in 0..3 {
        tree.advance_frame();
    }
    assert!(
        tree.view_state_by_key(gone).is_none(),
        "frames of parts age it too"
    );
}

/// A slot that held a long text once would keep its room for good, and in a tree whose nodes
/// come and go every slot holds a long one some day.
#[test]
fn a_node_that_went_leaves_no_room_for_its_text() {
    let root = || Decl::named("root", NodeKind::Panel);
    let long = Decl::named("row", NodeKind::Label).text("long ".repeat(1000));
    let kept = |tree: &UiTree| tree.text.iter().map(String::capacity).sum::<usize>();
    let mut tree = UiTree::new();
    tree.reconcile(&root().child(long)).unwrap();
    assert!(kept(&tree) >= 5000);
    tree.reconcile(&root()).unwrap();
    assert_eq!(kept(&tree), 0);
}
