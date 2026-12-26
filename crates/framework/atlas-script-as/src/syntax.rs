//! The concrete syntax tree: lossless (every byte of the source is in exactly one token, trivia
//! included), with byte ranges on every node and token (grammar section 7).

use crate::token::{Token, TokenKind};

/// What a node is. The names follow the productions of the grammar document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[expect(missing_docs, reason = "each variant is the production it names")]
pub enum NodeKind {
    Script,
    // Declarations.
    Namespace,
    Enum,
    EnumValue,
    Typedef,
    Funcdef,
    Class,
    Mixin,
    Interface,
    InterfaceMethod,
    BaseList,
    Func,
    VirtProp,
    Accessor,
    Var,
    Declarator,
    Import,
    ParamList,
    Param,
    /// A metadata block `[export, range(0, 20)]` before a declaration (its first child).
    Metadata,
    /// One attribute of a metadata block: a name and an optional argument list.
    Attribute,
    // Types.
    Type,
    Scope,
    TemplateArgs,
    // Statements.
    Block,
    If,
    For,
    While,
    DoWhile,
    Switch,
    Case,
    Return,
    Break,
    Continue,
    Try,
    ExprStat,
    // Expressions.
    Assign,
    Cond,
    Binary,
    Prefix,
    Postfix,
    Member,
    Index,
    Call,
    ArgList,
    Arg,
    Cast,
    Lambda,
    LambdaParam,
    Literal,
    Name,
    Paren,
    InitList,
    /// Tokens the parser skipped while recovering from an error.
    Error,
}

/// A child of a node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Element {
    /// An inner node.
    Node(Node),
    /// A token (trivia included).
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

/// An inner node of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// What it is.
    pub kind: NodeKind,
    /// First byte (the first byte of its first child; an empty node sits at its position).
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
    /// Children in source order.
    pub children: Vec<Element>,
}

impl Node {
    /// Its first byte past the spaces and comments it starts with.
    pub(crate) fn first_byte(&self) -> usize {
        let mut node = self;
        loop {
            let written = |c: &&Element| !matches!(c, Element::Token(t) if t.kind.is_trivia());
            match node.children.iter().find(written) {
                Some(Element::Node(first)) => node = first,
                Some(Element::Token(first)) => return first.start,
                None => return node.start,
            }
        }
    }

    /// The direct child nodes.
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter_map(|c| match c {
            Element::Node(n) => Some(n),
            Element::Token(_) => None,
        })
    }

    /// The direct child tokens that are not trivia.
    pub fn tokens(&self) -> impl Iterator<Item = &Token> {
        self.children.iter().filter_map(|c| match c {
            Element::Token(t) if !t.kind.is_trivia() => Some(t),
            _ => None,
        })
    }

    /// The first direct child node of `kind`.
    #[must_use]
    pub fn child(&self, kind: NodeKind) -> Option<&Node> {
        self.nodes().find(|n| n.kind == kind)
    }

    /// The first direct child token of `kind`.
    #[must_use]
    pub fn token(&self, kind: TokenKind) -> Option<&Token> {
        self.tokens().find(|t| t.kind == kind)
    }

    /// Every token below this node in source order, trivia included.
    #[must_use]
    pub fn all_tokens(&self) -> Vec<Token> {
        // An explicit stack keeps deep trees off the call stack.
        let mut out = Vec::new();
        let mut stack: Vec<&Element> = self.children.iter().rev().collect();
        while let Some(element) = stack.pop() {
            match element {
                Element::Token(t) => out.push(*t),
                Element::Node(n) => stack.extend(n.children.iter().rev()),
            }
        }
        out
    }

    /// Every node below this one (itself included), in source order.
    #[must_use]
    pub fn descendants(&self) -> Vec<&Node> {
        let mut out = Vec::new();
        let mut stack: Vec<&Node> = vec![self];
        while let Some(node) = stack.pop() {
            out.push(node);
            for child in node.children.iter().rev() {
                if let Element::Node(n) = child {
                    stack.push(n);
                }
            }
        }
        out
    }
}

/// A parsed file: its name, its text and the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxTree {
    /// File name (a path or a virtual name), used in spans.
    pub file: String,
    /// The source text.
    pub text: String,
    /// The `Script` node.
    pub root: Node,
}

impl SyntaxTree {
    /// The text of a token or byte range.
    #[must_use]
    pub fn text_of(&self, token: &Token) -> &str {
        self.text.get(token.start..token.end).unwrap_or("")
    }

    /// The text of a node.
    #[must_use]
    pub fn node_text(&self, node: &Node) -> &str {
        self.text.get(node.start..node.end).unwrap_or("")
    }

    /// The tokens in order, trivia included; their texts joined give back the source.
    #[must_use]
    pub fn tokens(&self) -> Vec<Token> {
        self.root.all_tokens()
    }
}
