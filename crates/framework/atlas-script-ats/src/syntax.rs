//! The syntax tree: lossless (every byte of the text is in exactly one token), with byte ranges
//! on every node and token.

use crate::token::{Token, TokenKind};

/// What a node is. The names follow the productions of the grammar page; a chain of equal
/// operators (`a + b - c`, `x.y(z)[i]`) is one node, so a long line makes no deep tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[expect(missing_docs, reason = "each kind is the production it names")]
pub enum NodeKind {
    File,
    // Declarations (grammar section 3). The documentation lines, the attributes and `pub` are the
    // first children of the declaration they belong to.
    Import,
    ImportNames,
    Path,
    Attribute,
    Const,
    Shared,
    Func,
    Generics,
    Generic,
    Params,
    Param,
    Struct,
    Promises,
    Field,
    Enum,
    ErrorType,
    Case,
    Event,
    Component,
    Uses,
    Variable,
    Handler,
    Binding,
    System,
    Views,
    View,
    Interface,
    Signature,
    Test,
    Bench,
    Tool,
    /// The lines under a colon, or the one short statement after it.
    Block,
    // Types (section 4).
    Type,
    TypeName,
    TypeArgs,
    FuncType,
    // Statements (section 5).
    Let,
    Var,
    Assign,
    Return,
    Fail,
    Stop,
    Skip,
    Pass,
    Emit,
    Start,
    Check,
    Require,
    /// A call made for what it does.
    Expression,
    If,
    While,
    For,
    Match,
    Arm,
    Pattern,
    Wait,
    Try,
    /// `else` and what is done when a value is missing.
    Instead,
    // Expressions (section 6).
    Choice,
    Lambda,
    LambdaParams,
    Or,
    And,
    Not,
    Compare,
    IsTest,
    Sum,
    Product,
    Negate,
    /// A value and what is taken from it: members, calls and places in a list.
    Postfix,
    Member,
    Args,
    Argument,
    Index,
    Literal,
    /// A text with values inside.
    Template,
    Name,
    Paren,
    List,
    Map,
    Entry,
    /// What the parser passed over after an error.
    Error,
}

/// A node or a token of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Element {
    /// An inner node.
    Node(Node),
    /// A token, trivia included.
    Token(Token),
}

impl Element {
    /// First byte.
    #[must_use]
    pub fn start(&self) -> usize {
        match self {
            Self::Node(n) => n.start,
            Self::Token(t) => t.start,
        }
    }

    /// One past the last byte.
    #[must_use]
    pub fn end(&self) -> usize {
        match self {
            Self::Node(n) => n.end,
            Self::Token(t) => t.end,
        }
    }
}

/// A node: a kind, a byte range and its children in the order of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// What it is.
    pub kind: NodeKind,
    /// First byte.
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
    /// Its children; they touch and cover the range.
    pub children: Vec<Element>,
}

impl Node {
    /// The nodes directly inside.
    pub fn nodes(&self) -> impl DoubleEndedIterator<Item = &Node> {
        self.children.iter().filter_map(|child| match child {
            Element::Node(node) => Some(node),
            Element::Token(_) => None,
        })
    }

    /// The tokens directly inside, without spaces, comments and layout.
    pub fn tokens(&self) -> impl DoubleEndedIterator<Item = &Token> {
        self.children.iter().filter_map(|child| match child {
            Element::Token(token) if !token.kind.is_trivia() && !token.kind.is_layout() => {
                Some(token)
            }
            _ => None,
        })
    }

    /// The first node of a kind directly inside.
    #[must_use]
    pub fn child(&self, kind: NodeKind) -> Option<&Node> {
        self.nodes().find(|node| node.kind == kind)
    }

    /// The first token of a kind directly inside.
    #[must_use]
    pub fn token(&self, kind: TokenKind) -> Option<&Token> {
        self.tokens().find(|token| token.kind == kind)
    }
}

/// A parsed text: its name, the text and the tree over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxTree {
    /// The name of the file, as given.
    pub file: String,
    /// The whole text.
    pub text: String,
    /// The root, of kind [`NodeKind::File`].
    pub root: Node,
}

impl SyntaxTree {
    /// The text of a token.
    #[must_use]
    pub fn text_of(&self, token: &Token) -> &str {
        self.text.get(token.start..token.end).unwrap_or("")
    }

    /// Every token in the order of the text, trivia and layout included.
    #[must_use]
    pub fn tokens(&self) -> Vec<Token> {
        let mut out = Vec::new();
        collect(&self.root, &mut out);
        out
    }
}

fn collect(node: &Node, out: &mut Vec<Token>) {
    for child in &node.children {
        match child {
            Element::Node(inner) => collect(inner, out),
            Element::Token(token) => out.push(*token),
        }
    }
}
