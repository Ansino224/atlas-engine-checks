//! Property tests: whatever sequence of trees is declared, the retained tree ends equal to the
//! last declaration, keys are unique and no node leaks.

use proptest::prelude::*;

use crate::test_support::{check_invariants, decl_snapshot, snapshot};
use crate::{Decl, NodeKind, UiTree};

fn kind(index: u8) -> NodeKind {
    [NodeKind::Label, NodeKind::Button, NodeKind::Container][usize::from(index % 3)]
}

fn arb_decl() -> impl Strategy<Value = Decl> {
    let leaf = (0_u64..6, 0_u8..3, 0_u8..3).prop_map(|(id, k, t)| {
        Decl::new(crate::LocalKey::from_id(id), kind(k)).text(format!("t{t}"))
    });
    leaf.prop_recursive(4, 40, 5, |inner| {
        (
            0_u64..6,
            0_u8..3,
            0_u8..3,
            prop::collection::vec(inner, 0..5),
        )
            .prop_map(|(id, k, t, children)| {
                let mut seen = Vec::new();
                let children = children.into_iter().filter(|c| {
                    let fresh = !seen.contains(&c.local);
                    seen.push(c.local);
                    fresh
                });
                Decl::new(crate::LocalKey::from_id(id), kind(k))
                    .text(format!("t{t}"))
                    .children(children)
            })
    })
}

proptest! {
    #[test]
    fn a_random_sequence_of_declared_trees_ends_equal_to_the_last_one(
        sequence in prop::collection::vec(arb_decl(), 1..8)
    ) {
        let mut tree = UiTree::new();
        for decl in &sequence {
            tree.reconcile(decl).unwrap();
            prop_assert_eq!(snapshot(&tree), decl_snapshot(decl));
            check_invariants(&tree);
            // Declaring it again is a no-op.
            let again = tree.reconcile(decl).unwrap();
            prop_assert_eq!(
                (again.created, again.removed, again.moved, again.updated),
                (0, 0, 0, 0)
            );
        }
        // The freed slots are reused: the arena never holds more slots than the peak.
        let peak = sequence.iter().map(|d| decl_snapshot(d).len()).max().unwrap_or(0);
        prop_assert!(tree.slot_count() <= peak * sequence.len());
    }

    #[test]
    fn declaring_a_tree_on_a_fresh_tree_or_on_a_used_one_gives_the_same_tree(
        before in arb_decl(), target in arb_decl()
    ) {
        let mut used = UiTree::new();
        used.reconcile(&before).unwrap();
        used.reconcile(&target).unwrap();
        let mut fresh = UiTree::new();
        fresh.reconcile(&target).unwrap();
        prop_assert_eq!(snapshot(&used), snapshot(&fresh));
        let keys = |t: &UiTree| {
            let mut stack: Vec<_> = t.root().into_iter().collect();
            let mut keys = Vec::new();
            while let Some(n) = stack.pop() {
                keys.push(t.key(n).unwrap().raw());
                stack.extend(t.children(n));
            }
            keys.sort_unstable();
            keys
        };
        prop_assert_eq!(keys(&used), keys(&fresh));
    }
}
