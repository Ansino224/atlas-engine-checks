//! Widget keys: deterministic, independent of the declaration order of unrelated siblings.

use crate::test_support::{at, screen};
use crate::{LocalKey, NodeKind, UiTree, WidgetKey};

#[test]
fn widget_keys_are_deterministic_and_independent_of_declaration_order_of_unrelated_siblings() {
    // Golden values from an independent implementation (FNV-1a over parent, local key and kind
    // tag, then the SplitMix64 finaliser): the same keys give the same hash on every run and
    // machine.
    assert_eq!(LocalKey::named("main").raw(), 0x1f59_62a2_ce98_03c8);
    let root = WidgetKey::root(LocalKey::named("main"), NodeKind::Panel);
    assert_eq!(root.raw(), 0xe830_b211_9ff2_2ec4);
    let row = root.child(LocalKey::named("row"), NodeKind::Label);
    assert_eq!(row.raw(), 0x294d_831f_af6c_2fb1);
    assert_eq!(
        root.child(LocalKey::from_id(7), NodeKind::Label).raw(),
        0xe8a1_63b0_8464_2318
    );
    // The kind is part of the identity.
    assert_eq!(
        root.child(LocalKey::from_id(7), NodeKind::Button).raw(),
        0xd836_c302_4c87_492a
    );

    let mut one = UiTree::new();
    one.reconcile(&screen(&["a", "b", "c"])).unwrap();
    let mut other = UiTree::new();
    other.reconcile(&screen(&["c", "a", "b"])).unwrap();
    for name in ["a", "b", "c"] {
        let path = ["root", "group", name];
        assert_eq!(
            one.key(at(&one, &path)),
            other.key(at(&other, &path)),
            "{name}"
        );
    }
}
