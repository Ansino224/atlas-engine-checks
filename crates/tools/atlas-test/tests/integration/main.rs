//! The integration tests of `atlas-test` in one test binary (one link instead of one per file;
//! build-speed, 2026-11-29). Each module is a former `tests/<name>.rs` file, unchanged but
//! for the relative paths of what it includes.

mod anim;
#[path = "../common/mod.rs"]
mod common;
mod default_camera;
mod feature_lab;
mod jump_feel;
mod old_formats;
mod pictures;
mod rp1_0;
mod scenarios;
mod templates;
mod third_person;
mod third_person_ui;
