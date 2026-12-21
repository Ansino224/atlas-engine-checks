//! The integration tests of `atlas-nav` in one test binary: one link instead of one
//! per file (ci-speed-3, audit G7). Each module is a former `tests/<name>.rs` file,
//! unchanged but for the relative paths of what it includes.

mod bake;
mod fake_source;
mod grid;
mod search;
mod smooth;
