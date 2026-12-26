//! The integration tests of `atlas-script-as` in one test binary: one link instead of one
//! per file (ci-speed-3, audit G7). Each module is a former `tests/<name>/main.rs` binary,
//! unchanged but for the relative paths of what it includes.

mod conformance;
mod front_end;
mod l1;
mod system;
