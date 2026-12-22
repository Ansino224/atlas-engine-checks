//! Sample programs, group test: domain TEST (the scenarios and golden replays of `atlas-test`).
//! The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_image::Image;
use atlas_test::{check_picture, write_project, Capture, Class, Harness, Options, Scenario};

/// A project with one entity one metre along x, in a fixed folder of the temporary folder.
fn test_project(tag: &str, x: f64) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("atlas-sample-test-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    let scene = format!(
        "//! atlas scene 1\n{{ entities: [ {{ id: \"ent_block1\", transform: {{ position: [{x:?}, 0.0, 0.0] }} }} ] }}\n"
    );
    let _ = write_project(&dir, &scene, &[]);
    dir
}

/// The error of running `steps` on the project in `dir`.
fn test_run(dir: &Path, steps: &str, bless: bool) -> AtlasError {
    let text = format!("//! atlas scenario 1\n{{ steps: [ {steps} ] }}\n");
    let scenario = match Scenario::from_atl("sample.scenario.atl", &text) {
        Ok(scenario) => scenario,
        Err(error) => return error,
    };
    let options = Options {
        bless,
        ..Options::default()
    };
    Harness::data()
        .check(dir, &scenario, &options)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn test_0001() -> AtlasError {
    // A wait step of no ticks.
    let text = "//! atlas scenario 1\n{ steps: [ { wait: { ticks: 0 } } ] }\n";
    Scenario::from_atl("walk.scenario.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn test_0002() -> AtlasError {
    // The block is one metre along x; the check (after the first tick places it) expects two.
    let dir = test_project("0002", 1.0);
    let steps = "{ wait: { ticks: 1 } }, { id: \"far\", check: { entity: \"ent_block1\", field: \"position.x\", equals: 2.0, within: 0.01 } }";
    let error = test_run(&dir, steps, false);
    let _ = std::fs::remove_dir_all(&dir);
    error
}

pub(super) fn test_0003() -> AtlasError {
    // A query of an entity the scene does not have.
    let dir = test_project("0003", 1.0);
    let steps =
        "{ id: \"door\", query: { entity: \"ent_door1\", field: \"position\", name: \"door\" } }";
    let error = test_run(&dir, steps, false);
    let _ = std::fs::remove_dir_all(&dir);
    error
}

pub(super) fn test_0004() -> AtlasError {
    // The golden was recorded with the block at x = 1; the scene now has it at x = 2.
    let steps = "{ golden: { file: \"tests/replays/box.atl\", ticks: 20, every: 10 } }";
    let dir = test_project("0004", 1.0);
    let _ = test_run(&dir, steps, true);
    let scene = "//! atlas scene 1\n{ entities: [ { id: \"ent_block1\", transform: { position: [2.0, 0.0, 0.0] } } ] }\n";
    let _ = std::fs::write(dir.join("scenes/main.atl"), scene);
    let error = test_run(&dir, steps, false);
    let _ = std::fs::remove_dir_all(&dir);
    error
}

pub(super) fn test_0005() -> AtlasError {
    // A golden step whose file was never recorded.
    let dir = test_project("0005", 1.0);
    let steps = "{ golden: { file: \"tests/replays/box.atl\", ticks: 20, every: 10 } }";
    let error = test_run(&dir, steps, false);
    let _ = std::fs::remove_dir_all(&dir);
    error
}

pub(super) fn test_0006() -> AtlasError {
    // A scenario that asks for more ticks a second than a run has.
    let dir = test_project("0006", 1.0);
    let text = "//! atlas scenario 1\n{ rate_hz: 1000, steps: [] }\n";
    let error = match Scenario::from_atl("fast.scenario.atl", text) {
        Ok(scenario) => Harness::data()
            .check(&dir, &scenario, &Options::default())
            .err()
            .unwrap_or_else(unexpected),
        Err(error) => error,
    };
    let _ = std::fs::remove_dir_all(&dir);
    error
}

pub(super) fn test_0008() -> AtlasError {
    // The golden was recorded every 10 ticks; the step now asks for every 5.
    let dir = test_project("0008", 1.0);
    let _ = test_run(
        &dir,
        "{ golden: { file: \"tests/replays/box.atl\", ticks: 20, every: 10 } }",
        true,
    );
    let steps = "{ golden: { file: \"tests/replays/box.atl\", ticks: 20, every: 5 } }";
    let error = test_run(&dir, steps, false);
    let _ = std::fs::remove_dir_all(&dir);
    error
}

/// The refusal of a grey picture of 8 by 8 compared with the reference of the project in `dir`.
fn test_picture(dir: &Path, grey: u8) -> AtlasError {
    let capture = Capture {
        name: "jump".to_owned(),
        tick: 330,
        size: [8, 8],
        class: Class::Stable3d,
    };
    let pixels = [grey, grey, grey, 255].repeat(64);
    Image::new(8, 8, pixels)
        .and_then(|image| {
            let images = dir.join(".atlas/test-images");
            check_picture(dir, &capture, "software-dx12", &image, &images)
        })
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn test_0009() -> AtlasError {
    // The reference is a middle grey; the run draws a darker one.
    let dir = test_project("0009", 1.0);
    let reference = Image::new(8, 8, [128, 128, 128, 255].repeat(64)).and_then(|i| i.to_png());
    if let Ok(png) = reference {
        let _ = std::fs::create_dir_all(dir.join("tests/images"));
        let _ = std::fs::write(dir.join("tests/images/jump.software-dx12.png"), png);
    }
    let error = test_picture(&dir, 100);
    let _ = std::fs::remove_dir_all(&dir);
    error
}

pub(super) fn test_0010() -> AtlasError {
    // A picture that was never recorded.
    let dir = test_project("0010", 1.0);
    let error = test_picture(&dir, 100);
    let _ = std::fs::remove_dir_all(&dir);
    error
}

pub(super) fn test_0011() -> AtlasError {
    // A picture on a machine with no software adapter.
    let capture = Capture {
        name: "jump".to_owned(),
        tick: 330,
        size: [320, 180],
        class: Class::Stable3d,
    };
    capture.not_drawn(&atlas_core::err!(
        atlas_rhi::errors::NO_ADAPTER,
        reason = "no software adapter"
    ))
}

pub(super) fn test_0012() -> AtlasError {
    // A bless that does not say why.
    let dir = test_project("0012", 1.0);
    let error = test_run(&dir, "{ capture: { name: \"jump\", tick: 0 } }", true);
    let _ = std::fs::remove_dir_all(&dir);
    error
}
