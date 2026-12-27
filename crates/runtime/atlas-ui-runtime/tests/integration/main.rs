//! The integration tests of `atlas-ui-runtime` in one test binary (one link instead of one per file;
//! build-speed, 2026-11-29). Each module is a former `tests/<name>.rs` file, unchanged but
//! for the relative paths of what it includes.

mod focus;
mod font;
mod game_ui;
#[path = "../support/golden.rs"]
mod golden;
mod incremental;
mod lists;
mod old_formats;
mod shown_whole;
mod values;
mod view_images;
