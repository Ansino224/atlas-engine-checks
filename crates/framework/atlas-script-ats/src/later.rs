//! What the parser reads and the engine cannot run yet, with the package that brings it
//! ([packages](../../../../docs/design/foundations/atlasscript-packages.md)). A package that builds
//! a row takes it out of the table.

use atlas_core::{Diagnostic, Span};

use crate::errors::NOT_BUILT;
use crate::syntax::{Element, Node, NodeKind as N, SyntaxTree};
use crate::token::TokenKind as T;

/// Which nodes of a kind a row means.
enum Which {
    All,
    /// Those with this word directly inside.
    Word(&'static str),
    /// Those with a token of this kind directly inside.
    Token(T),
}

use Which::{All, Token, Word};

const LATER: [(N, Which, &str, &str); 36] = [
    (N::Struct, All, "a struct", "ATS-4"),
    (
        N::Template,
        Token(T::Format),
        "a way to write a value",
        "ATS-4",
    ),
    (N::Literal, Token(T::Duration), "a time", "ATS-4"),
    (N::Literal, Token(T::Angle), "an angle", "ATS-4"),
    (N::Enum, All, "an enum", "ATS-6"),
    (N::Match, All, "`match`", "ATS-6"),
    (N::IsTest, All, "`is`", "ATS-6"),
    (N::Type, Token(T::None), "a type with `or none`", "ATS-6"),
    (N::Instead, All, "`else` for a missing value", "ATS-6"),
    (N::List, All, "a list", "ATS-7"),
    (N::Map, All, "a map", "ATS-7"),
    (N::Event, All, "an event", "ATS-8"),
    (N::Emit, All, "`emit`", "ATS-8"),
    (N::Handler, Token(T::Stop), "`on stop`", "ATS-8"),
    (N::Handler, Token(T::Capital), "`on` an event", "ATS-8"),
    (N::Wait, All, "`wait`", "ATS-9"),
    (N::Start, All, "`start` before a call", "ATS-9"),
    (N::Handler, Word("restart"), "`restart on`", "ATS-9"),
    (N::Import, All, "an import", "ATS-10"),
    (N::Generics, All, "a type left open", "ATS-12"),
    (N::Interface, All, "an interface", "ATS-12"),
    (N::ErrorType, All, "an error type", "ATS-13"),
    (N::Fail, All, "`fail`", "ATS-13"),
    (N::Try, All, "`try`", "ATS-13"),
    (N::Test, All, "a test", "ATS-13"),
    (N::Lambda, All, "a function as a value", "ATS-16"),
    (N::TypeName, Word("Set"), "a `Set`", "ATS-16"),
    (N::TypeName, Word("Array"), "an `Array`", "ATS-16"),
    (N::Handler, Word("queue"), "`queue on`", "ATS-16"),
    (N::Tool, All, "a tool", "ATS-17a"),
    (N::TypeName, Word("precise"), "`precise`", "ATS-21b"),
    (N::Wait, Word("job"), "`wait job`", "ATS-23"),
    (N::Bench, All, "a bench", "ATS-24"),
    (N::Require, All, "`require`", "ATS-24"),
    (N::Handler, Word("every"), "`every`", "SRT-7"),
    (N::System, Word("every"), "`every` of a system", "SRT-7"),
]; // fixed: the packages page, sections 3 to 7

/// One message for each part of the language that `tree` uses and the engine cannot run yet, at
/// the first place it is used, in the order of the text.
#[must_use]
pub fn unbuilt(tree: &SyntaxTree) -> Vec<Diagnostic> {
    let mut first: [Option<(usize, usize)>; LATER.len()] = [None; LATER.len()];
    look(&tree.root, &tree.text, &mut first);
    let mut found: Vec<_> = first
        .into_iter()
        .zip(&LATER)
        .filter_map(|(at, row)| Some((at?, row)))
        .collect();
    found.sort_by_key(|(at, _)| *at);
    found
        .into_iter()
        .map(|((start, end), (_, _, what, package))| {
            let args = args(what, package);
            Diagnostic::new(&NOT_BUILT, &args).with_span(Span::new(&tree.file, start, end))
        })
        .collect()
}

fn look(node: &Node, text: &str, first: &mut [Option<(usize, usize)>]) {
    for (place, (kind, which, ..)) in first.iter_mut().zip(&LATER) {
        if place.is_none() && *kind == node.kind {
            let word = match which {
                All => node.tokens().find(|t| t.kind != T::Doc),
                Word(word) => node
                    .tokens()
                    .find(|t| text.get(t.start..t.end) == Some(word)),
                Token(kind) => node.token(*kind),
            };
            *place = word.map(|t| (t.start, t.end)).or(match which {
                All => Some((node.start, node.end)),
                _ => None,
            });
        }
    }
    for child in &node.children {
        if let Element::Node(inner) = child {
            look(inner, text, first);
        }
    }
}

/// The arguments of [`NOT_BUILT`].
pub(crate) fn args(what: &str, package: &str) -> [(&'static str, String); 2] {
    [("what", capitalised(what)), ("package", package.to_owned())]
}

fn capitalised(what: &str) -> String {
    let mut letters = what.chars();
    let first = letters.next().map(|c| c.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}
