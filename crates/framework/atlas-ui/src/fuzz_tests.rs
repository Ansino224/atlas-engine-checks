//! Fuzz-lite: damaged declarations (duplicate keys, deep chains, wide lists, random edits between
//! frames) never panic, a refused declaration changes nothing, an accepted one is mirrored.

use atlas_ui_style::component::StateFlags;

use crate::errors::DUPLICATE_KEY;
use crate::test_support::{check_invariants, decl_snapshot, snapshot, Rng};
use crate::{Decl, LocalKey, NodeKind, UiTree};

const KINDS: [NodeKind; 4] = [
    NodeKind::Label,
    NodeKind::Button,
    NodeKind::List,
    NodeKind::Container,
];

fn random_decl(rng: &mut Rng, depth: u32) -> Decl {
    // A narrow key space makes duplicates likely, which is the damage under test.
    let mut decl = Decl::new(
        LocalKey::from_id(rng.below(5)),
        KINDS[rng.below(4) as usize],
    )
    .text(format!("t{}", rng.below(3)));
    decl.persistent = rng.below(8) == 0;
    if depth > 0 {
        for _ in 0..rng.below(6) {
            decl.children.push(random_decl(rng, depth - 1));
        }
    }
    decl
}

fn has_duplicates(decl: &Decl) -> bool {
    let mut keys: Vec<_> = decl.children.iter().map(|c| c.local).collect();
    keys.sort_by_key(|k| k.raw());
    keys.windows(2).any(|w| w[0] == w[1]) || decl.children.iter().any(has_duplicates)
}

#[test]
fn damaged_declarations_never_panic_and_refusals_change_nothing() {
    let mut accepted = 0_u32;
    let mut refused = 0_u32;
    for seed in 0..1500_u64 {
        let mut rng = Rng(seed);
        let mut tree = UiTree::new();
        tree.set_grace_frames(rng.below(4) as u32);
        for _ in 0..6 {
            let decl = random_decl(&mut rng, 4);
            let before = snapshot(&tree);
            let frame = tree.frame();
            match tree.reconcile(&decl) {
                Ok(_) => {
                    accepted += 1;
                    assert!(!has_duplicates(&decl));
                    assert_eq!(snapshot(&tree), decl_snapshot(&decl));
                }
                Err(err) => {
                    refused += 1;
                    assert_eq!(err.code(), DUPLICATE_KEY.code);
                    assert!(has_duplicates(&decl));
                    assert_eq!(snapshot(&tree), before);
                    assert_eq!(tree.frame(), frame);
                }
            }
            check_invariants(&tree);
            // Random edits between frames.
            if let Some(root) = tree.root() {
                let mut nodes = vec![root];
                nodes.extend(tree.children(root));
                let node = nodes[rng.below(nodes.len() as u64) as usize];
                tree.set_flags(node, StateFlags::HOVER).unwrap();
                tree.set_visible(node, rng.below(2) == 0).unwrap();
            }
            tree.style_pass();
            if rng.below(2) == 0 {
                tree.clear_dirty_all();
            }
        }
    }
    assert!(
        accepted > 500 && refused > 100,
        "{accepted} accepted, {refused} refused"
    );
}

#[test]
fn a_very_deep_and_a_very_wide_declaration_are_handled() {
    let mut deep = Decl::new(LocalKey::from_id(0), NodeKind::Container);
    for _ in 0..1500 {
        deep = Decl::new(LocalKey::from_id(0), NodeKind::Container).child(deep);
    }
    let mut tree = UiTree::new();
    tree.reconcile(&deep).unwrap();
    assert_eq!(tree.len(), 1501);
    tree.style_pass();
    tree.reconcile(&Decl::new(LocalKey::from_id(1), NodeKind::Panel))
        .unwrap();
    assert_eq!(tree.len(), 1);
    check_invariants(&tree);

    let wide = Decl::new(LocalKey::from_id(0), NodeKind::List)
        .children((0..5000).map(|i| Decl::new(LocalKey::from_id(i), NodeKind::Label)));
    tree.reconcile(&wide).unwrap();
    assert_eq!(tree.len(), 5001);
    check_invariants(&tree);
}
