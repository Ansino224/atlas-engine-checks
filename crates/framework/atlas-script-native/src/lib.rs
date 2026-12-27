//! The scripts of native modules (`docs/modules/atlas-script-native.md`): what runs a library
//! written in C, C++, Rust or any language that compiles to one, as the systems of a game. It is
//! the safe core of the C interface; the shell that opens a library and calls it is `atlas-capi`.
//!
//! - [`Sheet`] is what a module says of its scripts, and its text.
//! - [`Module`] is a loaded module and [`NativeLanguage`] a language whose scripts are in one;
//!   [`NativeSystem`] runs a script of it behind the trait every script language shares.
//! - A script gets its entities in batches of dense columns ([`Batch`], [`Column`]) and asks the
//!   engine through [`Host`], with the calls of every script language ([`find_call`]).
//! - [`c_header`] writes `atlas.h` and [`calls_page`] the reference of the calls, both from the
//!   one table of calls.

mod batch;
mod calls;
pub mod errors;
mod header;
mod pack;
mod page;
mod sheet;
mod side;
mod system;

pub use batch::{Batch, Ended, Entry, Failure, Host, Module, MAX_ROWS, NO_ENTITY};
pub use calls::{arguments, call_at, find_call, shape, Given};
pub use header::{c_header, c_name, Status};
pub use pack::{Aligned, Column, Columns, ALIGN};
pub use page::calls_page;
pub use sheet::{
    same_version, ComponentSheet, LeafSheet, LeafType, ScriptSheet, Sheet, SHEET, SHEET_VERSION,
};
pub use system::{NativeLanguage, NativeSystem};

/// The major version of the interface: a module built for another one is refused.
pub const ABI_MAJOR: u32 = 1; // fixed: raised by a change that breaks a built module

/// How many engine calls there are: it rises with each new row of the table, so a module that
/// knows more of them was made for a later engine.
pub const API_LEVEL: u32 = atlas_script::CALLS.len() as u32; // fixed: the rows of the table

/// The example of a module in C that the page of the calls shows; a test compiles and runs it.
pub const C_EXAMPLE: &str = include_str!("header/mover.c"); // fixed: a file of the crate
