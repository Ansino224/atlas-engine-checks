//! The integration tests of `atlas-runner` in one test binary: one link instead of one
//! per file (ci-speed-3, audit G7). Each module is a former `tests/<name>.rs` file,
//! unchanged but for the relative paths of what it includes.

mod deps;
mod export;
mod identity;
mod paths;
mod products;
mod release;
mod run_values;
mod runner;
mod script_names;
mod watcher;
