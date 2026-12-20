//! The integration tests of `atlas-replay` in one test binary (one link instead of one per file;
//! build-speed, 2026-11-29). Each module is a former `tests/<name>.rs` file, unchanged but
//! for the relative paths of what it includes.

mod determinism;
mod old_formats;
