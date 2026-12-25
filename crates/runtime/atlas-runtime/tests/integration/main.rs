//! The integration tests of `atlas-runtime` in one test binary (one link instead of one per file;
//! build-speed, 2026-11-29). Each module is a former `tests/<name>.rs` file, unchanged but
//! for the relative paths of what it includes.

mod draw_a_view;
mod generic_loop;
#[cfg(feature = "physics")]
mod heavy_scene;
#[cfg(feature = "saves")]
mod undeclared;
mod windowless_build;
