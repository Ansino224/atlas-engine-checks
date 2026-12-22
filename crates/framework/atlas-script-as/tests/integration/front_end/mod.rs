//! Tests of the L0 front end: lexer, parser, formatter, diagnostics, fuzz-lite and the
//! language-server syntax features. One test binary, one module per part.
#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

mod common;
mod diagnostics;
mod format;
mod fuzz;
mod ide;
mod lexer;
mod parser;
