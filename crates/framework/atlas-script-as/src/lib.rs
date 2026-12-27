//! The front end of the AngelScript-compatible script language of Atlas, level L0 (slice S1 of
//! [atlas-script-as](../../../docs/design/foundations/atlas-script-as.md), ADR 0033): the lexer,
//! the parser to a lossless concrete syntax tree, the formatter, the coded syntax diagnostics and
//! the language-server features that need no types (document symbols, folding ranges).
//!
//! One library serves the compiler, `atlas check`, the formatter, the Studio and the language
//! server (ADR 0023 decision 3). The grammar it accepts is
//! [atlas-script-as-grammar](../../../docs/design/foundations/atlas-script-as-grammar.md).
//!
//! What it shares with the other script languages (the bindings, the engine calls, the frame and
//! the sinks of a run) is in `atlas-script`; [`ScriptSystem`] is a script that runs.
//!
//! ```
//! let parsed = atlas_script_as::parse("main.as", "void main() { int x = 1 }");
//! assert_eq!(parsed.diagnostics[0].code.to_string(), "ATL-LANG-0005"); // expected `;`
//! let pretty = atlas_script_as::format("main.as", "int  f( ){return 1;}").unwrap();
//! assert_eq!(pretty, "int f() {\n    return 1;\n}\n");
//! ```

pub mod errors;
mod format;
mod host;
mod ide;
mod lexer;
mod parser;
mod sema;
mod syntax;
mod token;

pub use atlas_script::View;
/// What a reload did with each module variable ([`ScriptSystem::keep_state_of`]).
pub use atlas_vm::{GlobalCarry, Globals};
pub use format::{format, format_tree};
pub use host::{AngelScript, ScriptSystem, LANGUAGE};
pub use ide::{
    document_symbols, folding_ranges, FoldKind, FoldingRange, LineIndex, Position, Symbol,
    SymbolKind,
};
pub use lexer::{lex, Lexed};
pub use parser::{parse, Parse, MAX_DEPTH};
pub use sema::{analyse, compile, compile_with, Compiled};
pub use syntax::{Element, Node, NodeKind, SyntaxTree};
pub use token::{Token, TokenKind};
