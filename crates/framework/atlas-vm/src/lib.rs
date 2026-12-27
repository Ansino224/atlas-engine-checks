//! The script virtual machine of Atlas (slice S2 of
//! [script-vm-and-runtime](../../../docs/design/foundations/script-vm-and-runtime.md); ADR 0033,
//! ADR 0047 decision 2): a register machine over typed 64-bit slots that runs the IR of
//! `atlas-lang` after lowering it to bytecode and verifying it.
//!
//! - **Verified.** Every program, lowered here or read from bytes, passes the verifier before it
//!   can run ([`Program::from_module`], [`Program::from_bytes`]); damaged bytes are a coded
//!   refusal (`ATL-SCR-0070` to `0079`), never a panic.
//! - **Bounded.** Each call has a step budget, a memory budget, a depth limit and two limits of
//!   text ([`Limits`]); running out is a coded refusal (`ATL-SCR-0001`, `0003`, `0007`, `0008`)
//!   at the same point on every run, and leaves the module variables as they were.
//! - **Deterministic.** Integer and IEEE 754 semantics are defined by the VM, not the platform;
//!   no clock, entropy, I/O or maths function of the platform is reachable from script.
//!
//! ```
//! use atlas_lang::ir::{Block, Function, Inst, Local, LocalInfo, Module, Terminator};
//! use atlas_lang::{BinOp, Type, Value};
//! use atlas_vm::{Limits, Machine, Program};
//!
//! let double = Function {
//!     name: "double".to_owned(),
//!     params: 1,
//!     ret: Some(Type::I64),
//!     locals: vec![LocalInfo::named(Type::I64, "x"), LocalInfo::temp(Type::I64)],
//!     blocks: vec![Block {
//!         insts: vec![Inst::Binary { op: BinOp::Add, ty: Type::I64, dst: Local(1), a: Local(0), b: Local(0) }],
//!         marks: vec![],
//!         term: Terminator::Return(Some(Local(1))),
//!     }],
//! };
//! let program = Program::from_module(&Module { globals: vec![], imports: vec![], functions: vec![double], init: None })?;
//! let mut machine = Machine::new(&program, Limits::default())?;
//! let outcome = machine.call("double", &[Value::I64(21)], Limits::default())?;
//! assert_eq!(outcome.value, Some(Value::I64(42)));
//! assert_eq!(outcome.steps, 2); // one block of two instructions
//! # Ok::<(), atlas_core::AtlasError>(())
//! ```

mod arith;
mod carry;
mod encode;
pub mod errors;
mod heap;
mod lines;
mod lower;
mod machine;
mod program;
mod text;
mod verify;

pub use arith::one_nan;
pub use carry::{GlobalCarry, Globals, Slot, TextSlot};
pub use lines::refusal_line;
pub use machine::{refusal_steps, Host, Limits, Machine, Outcome, FRAME_BYTES, SLOT_BYTES};
pub use program::{Entry, ImportSlot, Program};

#[cfg(test)]
mod arith_tests;
#[cfg(test)]
mod carry_tests;
#[cfg(test)]
mod checked_tests;
#[cfg(test)]
mod encode_tests;
#[cfg(test)]
mod heap_tests;
#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod lines_tests;
#[cfg(test)]
mod machine_tests;
#[cfg(test)]
mod reuse_tests;
#[cfg(test)]
mod text_tests;
#[cfg(test)]
mod verify_tests;
