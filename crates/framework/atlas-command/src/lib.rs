//! The UI-free command registry: commands with schemas, tiers and grants, `cmd.find`, `cmd.run`
//! and `cmd.batch`, an audit log and per-actor undo. Every call carries the [`Actor`] who makes it.
//!
//! ```
//! use atlas_command::{Actor, CommandSpec, Dispatcher, Done, HostKind, Registry, Request, Schema, Tier};
//! use atlas_reflect::Value;
//!
//! let mut registry = Registry::<i64>::new();
//! let spec = CommandSpec::new("counter.get", "Read the counter", Tier::Read, Schema::Object(vec![]), Schema::Int, Value::Struct(vec![]));
//! registry.register(spec, |n, _| Ok(Done::new(Value::Int(*n)))).unwrap();
//! let mut commands = Dispatcher::new(registry, HostKind::Headless);
//! let me = Actor::person("ana").unwrap();
//! let mut state = 7;
//! let out = commands.run(&mut state, &me, &Request::new("counter.get", Value::Struct(vec![]))).unwrap();
//! assert_eq!(out.value, Value::Int(7));
//! ```

mod actor;
mod batch;
mod dispatch;
pub mod errors;
mod find;
pub mod line;
mod line_lexer;
mod schema;
mod spec;

#[cfg(test)]
mod audit_tests;
#[cfg(test)]
mod dispatch_tests;
#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod line_tests;
#[cfg(test)]
mod presentation_tests;
#[cfg(test)]
mod schema_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod undo_probe_tests;

pub use actor::{Actor, ActorKind};
pub use batch::{BatchMode, BatchReport, Step};
pub use dispatch::{AuditLine, AuditOutcome, Dispatcher, HostKind, Request, RunResult};
pub use find::{Detail, Hit};
pub use schema::{Field, Schema, MAX_DEPTH};
pub use spec::{
    CommandSpec, Done, DryRunCheck, Grants, Handler, Host, Inverse, Presentation, Registry, Tier,
};
