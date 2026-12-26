//! The integration tests of `atlas-mcp` in one test binary (one link instead of one per file;
//! build-speed, 2026-11-29). Each module is a former `tests/<name>.rs` file, unchanged but
//! for the relative paths of what it includes.

mod old_formats;
mod workspace_docs;
