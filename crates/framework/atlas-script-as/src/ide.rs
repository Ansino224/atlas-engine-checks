//! Language-server features that need no types: the outline (document symbols), folding ranges
//! and positions in the form the Language Server Protocol uses (0-based line, UTF-16 column).
//! The server itself (`atlas-lsp`) wraps these; syntax errors come from [`crate::parse`].

use std::ops::Range;

use crate::syntax::{Element, Node, NodeKind, SyntaxTree};
use crate::token::{Token, TokenKind};

/// Contextual words that come before a declared name (grammar section 3).
// fixed: grammar section 3
const MODIFIERS: [&str; 4] = ["shared", "external", "abstract", "final"];

/// What a symbol of the outline is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "each variant is the declaration it names")]
pub enum SymbolKind {
    Namespace,
    Class,
    Interface,
    Mixin,
    Enum,
    EnumValue,
    Function,
    Method,
    Constructor,
    Destructor,
    Field,
    Property,
    Variable,
    Funcdef,
    Typedef,
    Import,
}

/// One entry of the outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// The declared name.
    pub name: String,
    /// What it is.
    pub kind: SymbolKind,
    /// Bytes of the whole declaration.
    pub range: Range<usize>,
    /// Bytes of the name.
    pub selection: Range<usize>,
    /// Members (of a namespace, class, interface or enum).
    pub children: Vec<Symbol>,
}

/// What a folding range folds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoldKind {
    /// A braced region (block, body, list).
    Region,
    /// A comment across lines.
    Comment,
}

/// Lines `start_line..=end_line` (0-based) fold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoldingRange {
    /// First line (stays visible).
    pub start_line: u32,
    /// Last line.
    pub end_line: u32,
    /// What it folds.
    pub kind: FoldKind,
}

/// A position as the Language Server Protocol counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Position {
    /// 0-based line.
    pub line: u32,
    /// 0-based column in UTF-16 code units.
    pub character: u32,
}

/// Maps byte offsets of a text to lines and columns.
#[derive(Clone, Debug)]
pub struct LineIndex {
    starts: Vec<usize>,
    text: String,
}

impl LineIndex {
    /// Indexes the line starts of `text`.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let starts = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        Self {
            starts,
            text: text.to_owned(),
        }
    }

    /// The line of a byte offset, from 0.
    pub(crate) fn line(&self, offset: usize) -> usize {
        self.starts
            .partition_point(|&s| s <= offset)
            .saturating_sub(1)
    }

    /// The position of a byte offset (an offset past the end maps to the end).
    #[must_use]
    pub fn position(&self, offset: usize) -> Position {
        let mut offset = offset.min(self.text.len());
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        let line = self.line(offset);
        let start = self.starts.get(line).copied().unwrap_or(0);
        let character = self.text[start..offset].encode_utf16().count();
        Position {
            line: line as u32,
            character: character as u32,
        }
    }
}

/// The outline of a file: its declarations, members inside their class, interface, namespace
/// or enum. A declaration whose name is missing (a broken file) is left out.
#[must_use]
pub fn document_symbols(tree: &SyntaxTree) -> Vec<Symbol> {
    symbols_in(tree, &tree.root, false)
}

/// Bytes from the first to the last significant token of a node (its trivia left out).
fn significant_range(node: &Node) -> Range<usize> {
    let tokens = node.all_tokens();
    let mut significant = tokens.iter().filter(|t| !t.kind.is_trivia());
    let first = significant.next();
    let last = significant.next_back().or(first);
    match (first, last) {
        (Some(f), Some(l)) => f.start..l.end,
        _ => node.start..node.start,
    }
}

fn symbol(node: &Node, name_node: &Node, kind: SymbolKind, tree: &SyntaxTree) -> Option<Symbol> {
    let name = name_node
        .tokens()
        .find(|t| t.kind == TokenKind::Ident && !MODIFIERS.contains(&tree.text_of(t)))?;
    Some(Symbol {
        name: tree.text_of(name).to_owned(),
        kind,
        range: significant_range(node),
        selection: name.start..name.end,
        children: Vec::new(),
    })
}

fn symbols_in(tree: &SyntaxTree, node: &Node, in_type: bool) -> Vec<Symbol> {
    let mut out = Vec::new();
    for child in node.nodes() {
        match child.kind {
            NodeKind::Namespace => {
                let names: Vec<&Token> = child
                    .tokens()
                    .filter(|t| t.kind == TokenKind::Ident)
                    .collect();
                if let (Some(first), Some(last)) = (names.first(), names.last()) {
                    let name: Vec<&str> = names.iter().map(|t| tree.text_of(t)).collect();
                    out.push(Symbol {
                        name: name.join("::"),
                        kind: SymbolKind::Namespace,
                        range: significant_range(child),
                        selection: first.start..last.end,
                        children: symbols_in(tree, child, false),
                    });
                }
            }
            NodeKind::Class | NodeKind::Interface | NodeKind::Mixin => {
                let (body, kind) = match child.kind {
                    NodeKind::Class => (Some(child), SymbolKind::Class),
                    NodeKind::Interface => (Some(child), SymbolKind::Interface),
                    _ => (child.child(NodeKind::Class), SymbolKind::Mixin),
                };
                if let Some(mut s) = body.and_then(|b| symbol(child, b, kind, tree)) {
                    s.children = body.map_or_else(Vec::new, |b| symbols_in(tree, b, true));
                    out.push(s);
                }
            }
            NodeKind::Enum => {
                if let Some(mut s) = symbol(child, child, SymbolKind::Enum, tree) {
                    s.children = child
                        .nodes()
                        .filter(|n| n.kind == NodeKind::EnumValue)
                        .filter_map(|n| symbol(n, n, SymbolKind::EnumValue, tree))
                        .collect();
                    out.push(s);
                }
            }
            NodeKind::Func => {
                let kind = if child.token(TokenKind::Tilde).is_some() {
                    SymbolKind::Destructor
                } else if child.child(NodeKind::Type).is_none() {
                    SymbolKind::Constructor
                } else if in_type {
                    SymbolKind::Method
                } else {
                    SymbolKind::Function
                };
                if let Some(mut s) = symbol(child, child, kind, tree) {
                    if let Some(tilde) = child.token(TokenKind::Tilde) {
                        s.name.insert(0, '~');
                        s.selection.start = tilde.start;
                    }
                    out.push(s);
                }
            }
            NodeKind::Var => {
                let kind = if in_type {
                    SymbolKind::Field
                } else {
                    SymbolKind::Variable
                };
                out.extend(
                    child
                        .nodes()
                        .filter(|n| n.kind == NodeKind::Declarator)
                        .filter_map(|d| symbol(child, d, kind, tree)),
                );
            }
            NodeKind::InterfaceMethod => out.extend(symbol(child, child, SymbolKind::Method, tree)),
            NodeKind::VirtProp => out.extend(symbol(child, child, SymbolKind::Property, tree)),
            NodeKind::Funcdef => out.extend(symbol(child, child, SymbolKind::Funcdef, tree)),
            NodeKind::Typedef => out.extend(symbol(child, child, SymbolKind::Typedef, tree)),
            NodeKind::Import => out.extend(symbol(child, child, SymbolKind::Import, tree)),
            _ => {}
        }
    }
    out
}

/// The folding ranges of a file, ordered by first line: braced regions across lines and block
/// comments across lines. A broken file folds the braces that are present.
#[must_use]
pub fn folding_ranges(tree: &SyntaxTree) -> Vec<FoldingRange> {
    let index = LineIndex::new(&tree.text);
    let line = |offset: usize| index.position(offset).line;
    let mut out = Vec::new();
    for node in tree.root.descendants() {
        let braced = matches!(
            node.kind,
            NodeKind::Block
                | NodeKind::Class
                | NodeKind::Interface
                | NodeKind::Namespace
                | NodeKind::Enum
                | NodeKind::Switch
                | NodeKind::VirtProp
                | NodeKind::InitList
        );
        let open = node.token(TokenKind::LBrace);
        let close = node.tokens().filter(|t| t.kind == TokenKind::RBrace).last();
        if let (true, Some(open), Some(close)) = (braced, open, close) {
            let (start, end) = (line(open.start), line(close.start));
            if start < end {
                out.push(FoldingRange {
                    start_line: start,
                    end_line: end,
                    kind: FoldKind::Region,
                });
            }
        }
        for token in node.children.iter().filter_map(|c| match c {
            Element::Token(t) if t.kind == TokenKind::BlockComment => Some(t),
            _ => None,
        }) {
            let (start, end) = (line(token.start), line(token.end));
            if start < end {
                out.push(FoldingRange {
                    start_line: start,
                    end_line: end,
                    kind: FoldKind::Comment,
                });
            }
        }
    }
    out.sort_by_key(|r| r.start_line);
    out
}
