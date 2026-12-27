//! Helpers of the tests: the file with every form, the lossless check and the shape of a tree.

use std::fmt::Write;

use atlas_core::Diagnostic;
use atlas_script_ats::{Element, Node, Parse, SyntaxTree, Token, TokenKind};

/// One file with every form of the grammar.
pub const WHOLE: &str = include_str!("../corpus/whole.ats");

/// One file with every form that runs.
pub const BUILT: &str = include_str!("../corpus/built.ats");

/// The tokens joined give the text back, and the children of every node touch and cover it.
pub fn assert_lossless(tree: &SyntaxTree) {
    let joined: String = tree.tokens().iter().map(|t| tree.text_of(t)).collect();
    assert_eq!(joined, tree.text, "the tree is not lossless");
    assert_eq!((tree.root.start, tree.root.end), (0, tree.text.len()));
    check_ranges(&tree.root);
}

fn check_ranges(node: &Node) {
    let mut at = node.start;
    for child in &node.children {
        assert_eq!(child.start(), at, "a gap inside {:?}", node.kind);
        at = child.end();
        if let Element::Node(inner) = child {
            check_ranges(inner);
        }
    }
    assert_eq!(at, node.end, "{:?} is not covered", node.kind);
}

/// The nodes and the tokens that mean something, without spaces, comments and the last comma of
/// a group: what two texts must share to be the same program.
pub fn shape(tree: &SyntaxTree) -> String {
    let mut out = String::new();
    write_shape(tree, &tree.root, &mut out);
    out
}

fn write_shape(tree: &SyntaxTree, node: &Node, out: &mut String) {
    let _ = write!(out, "({:?}", node.kind);
    let means = |t: &Token| {
        !t.kind.is_trivia() && !matches!(t.kind, TokenKind::Header | TokenKind::Newline)
    };
    for (i, child) in node.children.iter().enumerate() {
        match child {
            Element::Node(inner) => write_shape(tree, inner, out),
            Element::Token(token) if means(token) => {
                let last = !node.children[i + 1..].iter().any(|next| match next {
                    Element::Node(_) => true,
                    Element::Token(t) => means(t) && !closes(t.kind),
                });
                let closed = node.children[i + 1..]
                    .iter()
                    .any(|next| matches!(next, Element::Token(t) if closes(t.kind)));
                if token.kind == TokenKind::Comma && last && closed {
                    continue;
                }
                let text = tree.text_of(token);
                let _ = write!(out, " {:?}:{text}", token.kind);
            }
            Element::Token(_) => {}
        }
    }
    out.push(')');
}

fn closes(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace
    )
}

/// The codes of a parse, in order: `ATL-ATS-0014` as `14`.
pub fn codes(parsed: &Parse) -> Vec<u16> {
    parsed.diagnostics.iter().map(|d| d.code.number()).collect()
}

/// The line, from 1, where a message points.
pub fn line(text: &str, diagnostic: &Diagnostic) -> usize {
    let start = diagnostic.span.as_ref().map_or(0, |span| span.start);
    text[..start].matches('\n').count() + 1
}

/// The text after every fix of the messages.
pub fn fixed(text: &str, diagnostics: &[Diagnostic]) -> String {
    let edits: Vec<_> = diagnostics
        .iter()
        .flat_map(|d| d.fixes.iter().flat_map(|f| &f.edits))
        .collect();
    atlas_core::apply_edits(text, &edits).unwrap()
}

/// A small xorshift generator (Marsaglia), so the inputs are the same on every run.
pub struct XorShift(pub u64);

impl XorShift {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}
