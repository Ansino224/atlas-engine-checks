//! The front end of `AtlasScript` from outside: the programs of the design pages, indentation,
//! recovery, the corpus of messages, the formatter and random input.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

mod calls;
mod check;
mod common;
mod component;
mod conformance;
mod corpus;
mod design;
mod format;
mod fuzz;
mod grammar;
mod indentation;
mod random;
mod recovery;
mod run;
mod world;
