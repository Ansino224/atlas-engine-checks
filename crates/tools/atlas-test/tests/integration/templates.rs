//! The example test of each `atlas new` template passes: the data template through the data
//! runner, the native template with the template's own setup (compiled here from the same text
//! the template writes, as the native project's `cargo test` compiles it).

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own setup must give"
)]

use crate::common;

use atlas_test::{Harness, Options, Status};
use common::Scratch;

mod template {
    //! The setup of the native template, word for word.
    use atlas_runtime::project::reflect;
    use atlas_runtime::project::{LocalTransform, Project, System, TickInput};

    include!("../common/native_template_setup.rs");

    pub(super) fn run(project: &mut Project) {
        setup(project);
    }
}

#[test]
fn the_copy_is_the_templates_own_setup() {
    let shared = include_str!("../common/native_template_setup.rs").replace("\r\n", "\n");
    let template = atlas_project::NATIVE_MAIN_RS.replace("\r\n", "\n");
    assert!(
        template.contains(&shared),
        "tests/common/native_template_setup.rs must be the setup of the template, word for word"
    );
}

#[test]
fn data_template_example_passes() {
    let scratch = Scratch::new("data-template");
    atlas_project::create_project(scratch.path()).unwrap();
    let report = Harness::data().run_folder(scratch.path(), &Options::default());
    assert_eq!(report.cases.len(), 1, "{:?}", report.cases);
    assert_eq!(report.cases[0].file, "tests/example.scenario.atl");
    assert_eq!(
        report.cases[0].status,
        Status::Passed,
        "{:?}",
        report.cases[0].message
    );
}

#[test]
fn native_template_example_passes() {
    let scratch = Scratch::new("native-template");
    let engine = scratch.path().join("engine");
    let dir = scratch.path().join("game");
    atlas_project::create_native_project(&dir, &engine).unwrap();
    let main = std::fs::read_to_string(dir.join("src/main.rs")).unwrap();
    assert!(
        main.contains("atlas_test::Harness::new(super::setup)"),
        "the template's own test runs the scenarios with its setup"
    );
    let cargo = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(cargo.contains("atlas-test = { path = "), "{cargo}");
    let report = Harness::new(template::run).run_folder(&dir, &Options::default());
    assert_eq!(report.cases.len(), 1, "{:?}", report.cases);
    assert_eq!(
        report.cases[0].status,
        Status::Passed,
        "{:?}",
        report.cases[0].message
    );
}
