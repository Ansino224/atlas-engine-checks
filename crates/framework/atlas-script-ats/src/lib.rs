//! `AtlasScript`, the engine's own language (files `.ats`): the lexer, which turns the spaces of a
//! line into blocks, the parser to a lossless tree, the one format, the checker, the lowering to
//! the IR every script language shares, and the coded messages. It reads the whole language of the
//! [grammar page](../../../../docs/design/foundations/atlasscript-grammar.md), sections 1 to 6.
//! [`check`](fn@check) and [`ScriptSystem`] take the parts that are built (numbers, texts,
//! conditions, loops, functions, systems, components and shared values), and [`unbuilt`] says which package
//! brings each of the others.
//!
//! ```
//! let text = "#! atlas script 1\n\nconst HALF = .5\n";
//! let parsed = atlas_script_ats::parse("half.ats", text);
//! assert_eq!(parsed.diagnostics[0].code.to_string(), "ATL-ATS-0009");
//! assert_eq!(parsed.diagnostics[0].fixes[0].title, "Write `0.5`");
//!
//! let pretty = atlas_script_ats::format_snippet("a line", "let a=f( 1,2 )").unwrap();
//! assert_eq!(pretty, "let a = f(1, 2)\n");
//! ```
//!
//! [`check`](fn@check) finds what is wrong with a file, and [`ScriptSystem`] runs one:
//!
//! ```
//! let bindings = atlas_script::Bindings::default();
//! let half = |to: &str| format!("#! atlas script 1\n\nfunc half(x: float) -> {to}:\n    return x / 2\n");
//! let wrong = atlas_script_ats::check("half.ats", &half("int"), &bindings);
//! let says = "`x / 2` is a `float`, and here goes an `int`";
//! assert!(wrong.diagnostics[0].message.starts_with(says));
//! assert!(atlas_script_ats::ScriptSystem::load("half.ats", &half("float"), &bindings).is_ok());
//! ```

mod check;
pub mod errors;
mod format;
mod host;
mod later;
mod letters;
mod lexer;
mod lower;
mod parser;
mod rules;
mod syntax;
mod token;
mod tree;

use atlas_core::{Applicability, AtlasError, Diagnostic, Fix, Result, Severity, Span};

pub use format::{format, format_snippet};
pub use host::{check, component_names, AtlasScript, Checked, ScriptSystem, LANGUAGE};
pub use later::unbuilt;
pub use syntax::{Element, Node, NodeKind, SyntaxTree};
pub use token::{Token, TokenKind};

/// The newest edition of the language, the number in the first line of a file.
pub const EDITION: u32 = 1; // fixed: a new edition is a decision (grammar page, section 14)

/// The deepest nesting of blocks, expressions and types that is read. Deeper text is one message
/// (`ATL-ATS-0017`) and is passed over, so no text can exhaust the stack.
pub const MAX_DEPTH: usize = 128; // fixed: grammar page, section 2

/// A parsed text: the tree, which is always built, and the messages in the order of the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Parse {
    /// The tree.
    pub tree: SyntaxTree,
    /// Errors, and the warning of a file without its first line.
    pub diagnostics: Vec<Diagnostic>,
}

impl Parse {
    /// Whether something must be corrected before the text means anything.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.diagnostics.iter().any(is_error)
    }

    /// The tree, or the first error.
    ///
    /// # Errors
    /// The first error of the text (`ATL-ATS-*`).
    pub fn into_result(self) -> Result<SyntaxTree> {
        match self.diagnostics.into_iter().find(is_error) {
            Some(first) => Err(AtlasError::coded(first)),
            None => Ok(self.tree),
        }
    }
}

fn is_error(diagnostic: &Diagnostic) -> bool {
    diagnostic.severity >= Severity::Error
}

/// Parses a `.ats` file. `file` is its name in the messages.
#[must_use]
pub fn parse(file: &str, text: &str) -> Parse {
    let mut parsed = parse_text(file, text, false);
    let first = parsed.tree.root.tokens().next().map(|t| t.kind);
    let elsewhere = parsed
        .diagnostics
        .iter()
        .any(|d| d.code == errors::BAD_HEADER.code || d.code == errors::OTHER_LANGUAGE.code);
    if first != Some(TokenKind::Header) && !elsewhere {
        let at = if text.starts_with('\u{feff}') { 3 } else { 0 };
        let line = std::format!("{}\n\n", lexer::HEADER);
        let span = Span::new(file, at, at);
        let fix = Fix::new("Write the first line", Applicability::Safe).edit(span.clone(), &line);
        let d = Diagnostic::new(&errors::MISSING_HEADER, &[])
            .with_span(span)
            .with_fix(fix);
        parsed.diagnostics.insert(0, d);
    }
    parsed
}

/// Parses a piece of a file, as the documentation shows them: the first line may be missing and
/// statements may stand outside a function.
#[must_use]
pub fn parse_snippet(file: &str, text: &str) -> Parse {
    parse_text(file, text, true)
}

fn parse_text(file: &str, text: &str, snippet: bool) -> Parse {
    let parser::Parsed { root, mut said } = parser::parse(file, text, snippet);
    rules::check(&root, text, false, &mut said);
    let mut diagnostics = said.diagnostics;
    diagnostics.sort_by_key(|d| d.span.as_ref().map_or(0, |s| s.start));
    if !diagnostics.is_empty() {
        if let Some(at) = other_language(text) {
            let d = Diagnostic::new(&errors::OTHER_LANGUAGE, &[]);
            diagnostics = vec![d.with_span(Span::new(file, at, at + 1))];
        }
    }
    Parse {
        tree: SyntaxTree {
            file: file.to_owned(),
            text: text.to_owned(),
            root,
        },
        diagnostics,
    }
}

/// The first `;` that ends a line, when most lines of the text end with `;`, `{` or `}`: a file
/// of `AngelScript`, for which one message is better than one for each line.
fn other_language(text: &str) -> Option<usize> {
    let (mut code, mut ended, mut semicolons, mut first) = (0, 0, 0, None);
    let mut at = 0;
    for whole in text.split_inclusive('\n') {
        let line = whole.trim_end();
        if !line.is_empty() && !line.trim_start().starts_with("//") {
            code += 1;
            ended += usize::from(line.ends_with([';', '{', '}']));
            if line.ends_with(';') {
                semicolons += 1;
                first = first.or(Some(at + line.len() - 1));
            }
        }
        at += whole.len();
    }
    first.filter(|_| semicolons > 1 && ended * 3 > code * 2)
}
