//! The integration tests of `atlas-script-lua` in one test binary: one link instead of one
//! per file (ci-speed-3, audit G7). Each module is a former `tests/<name>/main.rs` binary,
//! unchanged but for the relative paths of what it includes and the
//! shared helpers, declared once here.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

mod calls;
mod common;
mod conformance;
mod sandbox;
mod system;
