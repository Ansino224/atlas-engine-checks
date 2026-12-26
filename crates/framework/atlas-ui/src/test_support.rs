//! Helpers shared by the test files: small declarations, snapshots and the tree invariants.

use crate::{Decl, LocalKey, NodeKind, UiNode, UiTree};

/// A label whose key and text are both `name`.
pub fn label(name: &str) -> Decl {
    Decl::named(name, NodeKind::Label).text(name)
}

/// `root` (panel) holding `group` (container) holding one label per name.
pub fn screen(names: &[&str]) -> Decl {
    let group = Decl::named("group", NodeKind::Container).children(names.iter().map(|n| label(n)));
    Decl::named("root", NodeKind::Panel).child(group)
}

/// The node at the path of local key names, starting at the root.
pub fn at(tree: &UiTree, path: &[&str]) -> UiNode {
    let mut node = tree.root().expect("the tree has a root");
    assert_eq!(tree.local_key(node), Some(LocalKey::named(path[0])));
    for name in &path[1..] {
        node = tree
            .children(node)
            .find(|c| tree.local_key(*c) == Some(LocalKey::named(name)))
            .unwrap_or_else(|| panic!("no child {name}"));
    }
    node
}

fn walk(tree: &UiTree, node: UiNode, depth: usize, out: &mut Vec<String>) {
    let local = tree.local_key(node).expect("live").raw();
    out.push(format!(
        "{depth}:{local:x}:{:?}:{}",
        tree.kind(node).expect("live"),
        tree.text(node).expect("live")
    ));
    for child in tree.children(node) {
        walk(tree, child, depth + 1, out);
    }
}

/// The retained tree as preorder lines: depth, local key, kind and text.
pub fn snapshot(tree: &UiTree) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(root) = tree.root() {
        walk(tree, root, 0, &mut out);
    }
    out
}

fn decl_walk(decl: &Decl, depth: usize, out: &mut Vec<String>) {
    out.push(format!(
        "{depth}:{:x}:{:?}:{}",
        decl.local.raw(),
        decl.kind,
        decl.text
    ));
    for child in &decl.children {
        decl_walk(child, depth + 1, out);
    }
}

/// The declaration as the same lines as [`snapshot`].
pub fn decl_snapshot(decl: &Decl) -> Vec<String> {
    let mut out = Vec::new();
    decl_walk(decl, 0, &mut out);
    out
}

/// Every law of the arena: the node count matches the reachable nodes (no leak), every node is
/// found by its key, parent and sibling links agree and sibling keys are unique.
pub fn check_invariants(tree: &UiTree) {
    let mut reachable = 0;
    let mut stack: Vec<UiNode> = tree.root().into_iter().collect();
    while let Some(node) = stack.pop() {
        reachable += 1;
        assert!(tree.contains(node));
        let key = tree.key(node).expect("live");
        assert_eq!(tree.find(key), Some(node));
        let mut seen = Vec::new();
        for child in tree.children(node) {
            assert_eq!(tree.parent(child), Some(node));
            let local = tree.local_key(child).expect("live");
            assert!(!seen.contains(&local), "duplicate sibling key");
            seen.push(local);
            stack.push(child);
        }
    }
    assert_eq!(tree.len(), reachable, "live nodes that no walk reaches");
    assert_eq!(
        tree.indexed_keys(),
        reachable,
        "the key index leaks entries"
    );
}

/// A tiny deterministic generator (`SplitMix64`) for the fuzz-lite tests.
pub struct Rng(pub u64);

impl Rng {
    /// The next 64 random bits.
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number below `bound` (at least 1).
    pub fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound.max(1)
    }
}
