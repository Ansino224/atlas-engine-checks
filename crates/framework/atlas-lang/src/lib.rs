//! The typed IR shared by every Atlas-owned language (slice S2 of
//! [atlas-script-as](../../../docs/design/foundations/atlas-script-as.md) section 3; ADR 0023
//! decision 2): value types, constants, the typed operations, and modules of functions made of
//! basic blocks over typed locals. Front ends (the AngelScript-compatible language today, the
//! expression language and graphs later) produce an [`ir::Module`]; `atlas-vm` lowers it to
//! bytecode, verifies it and runs it.
//!
//! The IR has no behaviour of its own: what an operation computes is defined once, by the VM.
//! What an operation accepts is defined here ([`BinOp::accepts`], [`CmpOp::accepts`],
//! [`UnOp::accepts`], [`ir::CheckedOp::accepts`], [`TextOp::params`]), so the analyser and the bytecode verifier agree.
//!
//! ```
//! use atlas_lang::ir::{Block, Function, Inst, Local, LocalInfo, Module, Terminator};
//! use atlas_lang::{BinOp, Type, Value};
//!
//! let add_one = Function {
//!     name: "add_one".to_owned(),
//!     params: 1,
//!     ret: Some(Type::I32),
//!     locals: vec![
//!         LocalInfo::named(Type::I32, "x"),
//!         LocalInfo::temp(Type::I32),
//!         LocalInfo::temp(Type::I32),
//!     ],
//!     blocks: vec![Block {
//!         insts: vec![
//!             Inst::Const { dst: Local(1), value: Value::I32(1) },
//!             Inst::Binary { op: BinOp::Add, ty: Type::I32, dst: Local(2), a: Local(0), b: Local(1) },
//!         ],
//!         marks: vec![],
//!         term: Terminator::Return(Some(Local(2))),
//!     }],
//! };
//! let module = Module { globals: vec![], imports: vec![], functions: vec![add_one], init: None };
//! assert!(module.to_text().contains("%2 = add.i32 %0, %1"));
//! ```

pub mod ir;
mod string;
mod text;
mod types;

pub use string::{Text, TextOp};
pub use types::{BinOp, CmpOp, Type, UnOp, Value};

#[cfg(test)]
mod string_tests;
#[cfg(test)]
mod types_tests;
