//! View state kept by key, the grace period, and the rules of the dirty bits.

use atlas_ui_style::component::StateFlags;

use crate::test_support::{at, screen};
use crate::{Dirty, UiTree};

#[test]
fn the_state_store_drops_state_after_the_grace_period_unless_persistent() {
    let mut tree = UiTree::new();
    tree.set_grace_frames(2);
    let mut decl = screen(&["a", "b", "c"]);
    decl.children[0].children[1].persistent = true;
    tree.reconcile(&decl).unwrap();
    let b = at(&tree, &["root", "group", "b"]);
    let c = at(&tree, &["root", "group", "c"]);
    let (b_key, c_key) = (tree.key(b).unwrap(), tree.key(c).unwrap());
    tree.view_state(b).unwrap().caret = 1;
    tree.view_state(c).unwrap().caret = 2;
    assert_eq!(tree.view_state_len(), 2);

    let without = screen(&["a"]);
    tree.reconcile(&without).unwrap();
    for _ in 0..2 {
        assert!(tree.view_state_by_key(c_key).is_some());
        tree.reconcile(&without).unwrap();
    }
    tree.reconcile(&without).unwrap();
    assert!(
        tree.view_state_by_key(c_key).is_none(),
        "dropped after the grace"
    );
    for _ in 0..50 {
        tree.reconcile(&without).unwrap();
    }
    assert_eq!(
        tree.view_state_by_key(b_key).unwrap().caret,
        1,
        "persistent"
    );
    assert_eq!(tree.view_state_len(), 1);
}

#[test]
fn a_persistent_flag_declared_later_protects_state_that_already_exists() {
    let mut tree = UiTree::new();
    tree.set_grace_frames(0);
    tree.reconcile(&screen(&["a", "b"])).unwrap();
    let b = at(&tree, &["root", "group", "b"]);
    let b_key = tree.key(b).unwrap();
    tree.view_state(b).unwrap().caret = 5;
    let mut decl = screen(&["a", "b"]);
    decl.children[0].children[1].persistent = true;
    tree.reconcile(&decl).unwrap();
    tree.reconcile(&screen(&["a"])).unwrap();
    for _ in 0..5 {
        tree.reconcile(&screen(&["a"])).unwrap();
    }
    assert_eq!(tree.view_state_by_key(b_key).unwrap().caret, 5);
}

#[test]
fn dirty_bits_stay_until_cleared_and_the_summary_stops_at_the_first_marked_ancestor() {
    let mut tree = UiTree::new();
    tree.reconcile(&screen(&["a", "b"])).unwrap();
    tree.clear_dirty_all();
    let root = at(&tree, &["root"]);
    let group = at(&tree, &["root", "group"]);
    let a = at(&tree, &["root", "group", "a"]);
    let b = at(&tree, &["root", "group", "b"]);

    tree.set_flags(a, StateFlags::HOVER).unwrap();
    assert_eq!(tree.dirty(root), Some(Dirty::CHILDREN));
    assert_eq!(tree.dirty(group), Some(Dirty::CHILDREN));
    // Nothing else is marked: not the sibling, not the node's own summary.
    assert_eq!(tree.dirty(b), Some(Dirty::NONE));
    assert_eq!(tree.dirty(a), Some(Dirty::STYLE.with(Dirty::PAINT)));

    // Clearing a node clears its own bits and keeps the summary of its ancestors.
    tree.clear_dirty(a, Dirty::STYLE.with(Dirty::PAINT).with(Dirty::CHILDREN))
        .unwrap();
    assert_eq!(tree.dirty(a), Some(Dirty::NONE));
    assert_eq!(tree.dirty(group), Some(Dirty::CHILDREN));
    // A second change below a marked ancestor still reaches every ancestor.
    tree.set_flags(b, StateFlags::PRESSED).unwrap();
    assert_eq!(tree.dirty(root), Some(Dirty::CHILDREN));

    tree.clear_dirty_all();
    for node in [root, group, a, b] {
        assert_eq!(tree.dirty(node), Some(Dirty::NONE));
    }
    // Setting the value a node already has marks nothing.
    tree.set_flags(a, StateFlags::HOVER).unwrap();
    assert_eq!(tree.dirty(root), Some(Dirty::NONE));
}
