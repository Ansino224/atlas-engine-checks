//! The front end of the AngelScript-compatible script language of Atlas, level L0 (slice S1 of
//! [atlas-script-as](../../../docs/design/foundations/atlas-script-as.md), ADR 0033): the lexer,
//! the parser to a lossless concrete syntax tree, the formatter, the coded syntax diagnostics and
//! the language-server features that need no types (document symbols, folding ranges).
//!
//! One library serves the compiler, `atlas check`, the formatter, the Studio and the language
//! server (ADR 0023 decision 3). The grammar it accepts is
//! [atlas-script-as-grammar](../../../docs/design/foundations/atlas-script-as-grammar.md).
//!
//! ```
//! let parsed = atlas_script_as::parse("main.as", "void main() { int x = 1 }");
//! assert_eq!(parsed.diagnostics[0].code.to_string(), "ATL-LANG-0005"); // expected `;`
//! let pretty = atlas_script_as::format("main.as", "int  f( ){return 1;}").unwrap();
//! assert_eq!(pretty, "int f() {\n    return 1;\n}\n");
//! ```

mod bindings;
pub mod errors;
mod format;
mod ide;
mod lexer;
mod parser;
mod sema;
mod syntax;
mod system;
mod token;

pub use bindings::{
    host_function, register_math, Bindings, BoundComponent, BoundField, HostFn, Param, Unbound,
    ENTRY, HOST_FUNCTIONS, MAX_FIELD_DEPTH,
};

/// What a reload did with each module variable ([`ScriptSystem::keep_state_of`]).
pub use atlas_vm::GlobalCarry;
pub use format::{format, format_tree};
pub use ide::{
    document_symbols, folding_ranges, FoldKind, FoldingRange, LineIndex, Position, Symbol,
    SymbolKind,
};
pub use lexer::{lex, Lexed};
pub use parser::{parse, Parse, MAX_DEPTH};
pub use sema::{analyse, compile, compile_with, Compiled, View};
pub use syntax::{Element, Node, NodeKind, SyntaxTree};
pub use system::{
    ActionState, AnimCall, AnimParams, Frame, SaveCall, Saves, ScriptFailure, ScriptSystem,
    SoundCall, Sounds, UiScreens, UI_EVENT_PREFIX,
};
pub use token::{Token, TokenKind};
