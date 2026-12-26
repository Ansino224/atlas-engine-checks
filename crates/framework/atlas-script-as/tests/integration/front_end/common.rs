//! Shared helpers of the integration tests: the grammar samples and the losslessness check.

use atlas_script_as::{Element, Node, SyntaxTree};

/// Every sample of the grammar document (section 8), by file name.
pub const SAMPLES: [(&str, &str); 6] = [
    (
        "declarations.as",
        include_str!("../../samples/declarations.as"),
    ),
    ("classes.as", include_str!("../../samples/classes.as")),
    ("statements.as", include_str!("../../samples/statements.as")),
    (
        "expressions.as",
        include_str!("../../samples/expressions.as"),
    ),
    ("types.as", include_str!("../../samples/types.as")),
    ("literals.as", include_str!("../../samples/literals.as")),
];

/// The tokens of the tree, joined, give back the source; every child lies inside its parent and
/// the children of a node are contiguous.
pub fn assert_lossless(tree: &SyntaxTree) {
    let joined: String = tree.tokens().iter().map(|t| tree.text_of(t)).collect();
    assert_eq!(
        joined, tree.text,
        "the tree of {} is not lossless",
        tree.file
    );
    assert_eq!(tree.root.start, 0);
    assert_eq!(tree.root.end, tree.text.len());
    check_ranges(&tree.root);
}

fn check_ranges(node: &Node) {
    let mut at = node.start;
    for child in &node.children {
        assert_eq!(child.start(), at, "a gap or overlap inside {:?}", node.kind);
        assert!(child.end() >= child.start());
        at = child.end();
        if let Element::Node(n) = child {
            check_ranges(n);
        }
    }
    assert_eq!(
        at, node.end,
        "the children of {:?} do not reach its end",
        node.kind
    );
}

/// The non-trivia tokens as (kind, text) pairs.
pub fn significant(tree: &SyntaxTree) -> Vec<(atlas_script_as::TokenKind, String)> {
    tree.tokens()
        .iter()
        .filter(|t| !t.kind.is_trivia())
        .map(|t| (t.kind, tree.text_of(t).to_owned()))
        .collect()
}
