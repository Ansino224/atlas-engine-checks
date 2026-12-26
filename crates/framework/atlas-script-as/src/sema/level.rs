//! What is beyond level L1: a declaration that uses a feature of a later level is reported once,
//! at the first such feature, and skipped, so the rest of the file is still checked.

use super::{text, Cx};
use crate::syntax::{Element, Node, NodeKind as N};
use crate::token::{Token, TokenKind as T};

/// A feature beyond L1 and where it is.
pub(super) struct Beyond {
    pub(super) feature: &'static str,
    pub(super) start: usize,
    pub(super) end: usize,
}

fn at_node(feature: &'static str, node: &Node) -> Beyond {
    Beyond {
        feature,
        start: node.start,
        end: node.end,
    }
}

fn at_token(feature: &'static str, token: &Token) -> Beyond {
    Beyond {
        feature,
        start: token.start,
        end: token.end,
    }
}

/// The first feature beyond L1 in a file-level declaration, in source order. Member access is
/// left to the analyser, which accepts the methods of a value and the fields of a declared
/// component; in the system entry (`entry`) the parameter types and references are left to it too
/// (a parameter may be a component by reference). Metadata blocks are checked by the export pass,
/// not here.
pub(super) fn beyond_l1(cx: &Cx<'_>, decl: &Node, entry: bool) -> Option<Beyond> {
    let params: Vec<&Node> = match decl.child(N::ParamList) {
        Some(list) if entry => list.nodes().filter_map(|p| p.child(N::Type)).collect(),
        _ => Vec::new(),
    };
    let descendants = decl.descendants();
    let metadata: Vec<(usize, usize)> = descendants
        .iter()
        .filter(|n| n.kind == N::Metadata)
        .map(|n| (n.start, n.end))
        .collect();
    descendants.into_iter().find_map(|node| {
        if params.iter().any(|t| std::ptr::eq(*t, node))
            || metadata
                .iter()
                .any(|&(start, end)| node.start >= start && node.end <= end)
        {
            return None;
        }
        node_feature(cx, node, decl, entry)
    })
}

fn node_feature(cx: &Cx<'_>, node: &Node, decl: &Node, entry: bool) -> Option<Beyond> {
    let feature = match node.kind {
        N::Namespace => Some("A namespace"),
        N::Enum | N::EnumValue => Some("An enum"),
        N::Typedef => Some("A typedef"),
        N::Funcdef => Some("A funcdef"),
        N::Class | N::Mixin | N::BaseList => Some("A class"),
        N::Interface | N::InterfaceMethod => Some("An interface"),
        N::VirtProp | N::Accessor => Some("A virtual property"),
        N::Import => Some("An import"),
        N::Try => Some("try and catch"),
        N::Index => Some("Indexing"),
        N::Cast => Some("A cast"),
        N::Lambda | N::LambdaParam => Some("A lambda"),
        N::InitList => Some("An initialiser list"),
        N::Scope => Some("A scoped name"),
        N::TemplateArgs => Some("A template type"),
        N::Type => return type_feature(cx, node),
        N::Literal => return literal_feature(node),
        N::Func => return func_feature(node, decl),
        N::Param => return param_feature(node, entry),
        N::Var => node
            .tokens()
            .find(|t| matches!(t.kind, T::Private | T::Protected))
            .map(|_| "An access modifier"),
        N::Arg => node.token(T::Colon).map(|_| "A named argument"),
        N::Prefix => node.token(T::At).map(|_| "A handle"),
        N::Binary => node
            .tokens()
            .find(|t| matches!(t.kind, T::Is | T::NotIs))
            .map(|_| "A handle comparison"),
        N::Call => match node.nodes().next().map(|n| n.kind) {
            Some(N::Name | N::Type | N::Member) => None,
            _ => Some("Calling a value (a funcdef)"),
        },
        _ => None,
    }?;
    Some(at_node(feature, node))
}

fn type_feature(cx: &Cx<'_>, node: &Node) -> Option<Beyond> {
    for token in node.tokens() {
        let feature = match token.kind {
            T::Ident if cx.text(token) == text::TYPE => continue,
            T::Ident if cx.whole_type(cx.text(token)).is_some() => continue,
            T::Ident => "A class or enum type",
            T::Auto => "auto",
            T::Question => "The ? type",
            T::At => "A handle",
            T::LBracket => "An array",
            T::Int8 | T::Int16 | T::Uint8 | T::Uint16 => "An 8- or 16-bit integer",
            _ => continue,
        };
        return Some(at_token(feature, token));
    }
    None
}

fn literal_feature(node: &Node) -> Option<Beyond> {
    let token = node.tokens().next()?;
    let feature = match token.kind {
        T::Null => "null",
        T::Void => "A void expression",
        _ => return None,
    };
    Some(at_token(feature, token))
}

fn param_feature(node: &Node, entry: bool) -> Option<Beyond> {
    for token in node.tokens() {
        let feature = match token.kind {
            T::Amp if entry => continue,
            T::Amp => "A reference parameter",
            T::Ellipsis => "A variadic parameter",
            T::Eq => "A default argument",
            _ => continue,
        };
        return Some(at_token(feature, token));
    }
    None
}

/// A function's own words: modifiers, attributes, `const`, a reference result, a destructor,
/// a missing body. Only a file-level function is in L1.
fn func_feature(node: &Node, decl: &Node) -> Option<Beyond> {
    if !std::ptr::eq(node, decl) {
        return Some(at_node("A nested function", node));
    }
    let mut names = 0;
    for element in &node.children {
        let Element::Token(token) = element else {
            continue;
        };
        let feature = match token.kind {
            T::Ident => {
                names += 1;
                if names == 1 {
                    continue;
                }
                "A function modifier or attribute"
            }
            T::Private | T::Protected => "An access modifier",
            T::Const => "A const method",
            T::Amp => "A reference result",
            T::Tilde => "A destructor",
            T::Semi => "A function without a body",
            _ => continue,
        };
        return Some(at_token(feature, token));
    }
    if node.child(N::Type).is_none() {
        return Some(at_node("A constructor", node));
    }
    None
}
