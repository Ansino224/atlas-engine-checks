//! The `capture` step of a scenario: a picture of the run compared with its reference, the
//! notices when there is nothing to compare with, and the bless. The pictures are drawn on the
//! test binary's shared software device; without one the GPU tests say so and stop.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own setup must give"
)]

use atlas_core::{err, AtlasError};
use atlas_rhi::Gpu;
use atlas_runtime::capture::adapter_key;
use atlas_test::{write_project, Harness, Options, Report, Scenario, Status};

use crate::common::Scratch;

/// Two ticks, then a small picture of a box in front of a camera.
const PICTURE: &str = r#"//! atlas scenario 1
{
  name: "look",
  steps: [
    { id: "settle", wait: { ticks: 2 } },
    { id: "box", capture: { name: "red_box", tick: 2, size: [64, 36] } },
    { id: "after", log: { text: "after the picture" } },
  ],
}
"#;

/// A box of the red `r`, seen by a camera.
fn box_scene(r: f64) -> String {
    format!(
        "//! atlas scene 1\n{{ entities: [\n\
         {{ id: \"ent_crate\", transform: {{ position: [0.0, 0.0, 0.0] }}, Look: {{ r: {r:?}, g: 0.1, b: 0.1, sx: 1.5, sy: 1.5, sz: 1.5 }} }},\n\
         {{ id: \"ent_camera\", transform: {{ position: [0.0, 0.5, 3.0] }}, Camera: {{ priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 }} }},\n\
         ] }}\n"
    )
}

/// A project with the scenario and the box.
fn project(tag: &str) -> Scratch {
    let scratch = Scratch::new(tag);
    write_project(
        scratch.path(),
        &box_scene(0.9),
        &[("tests/look.scenario.atl", PICTURE)],
    )
    .unwrap();
    scratch
}

/// A harness on the shared software device.
pub fn harness() -> Harness {
    Harness::data().graphics(|_| Gpu::shared_headless_software())
}

/// The key of the software device's references, or `None` with a message without one.
pub fn key() -> Option<String> {
    match Gpu::shared_headless_software() {
        Ok(gpu) => Some(adapter_key(&gpu)),
        Err(e) => {
            eprintln!("skipping the GPU half: {e}"); // api-style: allow(print) a skipped test says so
            None
        }
    }
}

fn bless() -> Options {
    Options {
        bless: true,
        reason: Some("first picture".to_owned()),
        ..Options::default()
    }
}

/// The one case of a run of the folder, and its report.
fn run(scratch: &Scratch, harness: &Harness, options: &Options) -> Report {
    let report = harness.run_folder(scratch.path(), options);
    assert_eq!(report.cases.len(), 1, "{:?}", report.cases);
    report
}

fn bytes(scratch: &Scratch, file: &str) -> Vec<u8> {
    std::fs::read(scratch.path().join(file)).unwrap()
}

#[test]
fn a_mismatch_fails_and_writes_the_difference() {
    let Some(key) = key() else { return };
    let scratch = project("mismatch");
    let harness = harness();
    let blessed = run(&scratch, &harness, &bless());
    assert_eq!(
        blessed.cases[0].status,
        Status::Passed,
        "{:?}",
        blessed.cases
    );
    let reference = format!("tests/images/red_box.{key}.png");
    let before = bytes(&scratch, &reference);
    // The reference says what it is and why it was taken.
    for part in ["first picture", "look", "software-", "tick 2"] {
        let part = part.as_bytes();
        assert!(before.windows(part.len()).any(|w| w == part), "{part:?}");
    }
    let same = run(&scratch, &harness, &Options::default());
    assert_eq!(same.cases[0].status, Status::Passed, "{:?}", same.cases);
    // Another colour of the box: the case fails and names the files.
    scratch.write("scenes/main.atl", &box_scene(0.2));
    let images = scratch.path().join("report");
    let options = Options {
        images: Some(images.clone()),
        ..Options::default()
    };
    let report = run(&scratch, &harness, &options);
    let case = &report.cases[0];
    assert_eq!(case.status, Status::Failed);
    let message = case.message.clone().unwrap();
    for part in [
        "ATL-TEST-0009",
        "`red_box`",
        "tick 2",
        "stable_3d",
        &reference,
        "actual.png",
    ] {
        assert!(message.contains(part), "{part} in {message}");
    }
    assert!(
        !case.log.iter().any(|l| l == "after the picture"),
        "the case stops"
    );
    assert_eq!(report.exit_code(), 1);
    let image = |name: &str| {
        let file = images.join(format!("red_box.{key}.{name}.png"));
        atlas_image::Image::from_png(&std::fs::read(file).unwrap()).unwrap()
    };
    let recorded = atlas_image::Image::from_png(&before).unwrap();
    let (actual, difference) = (image("actual"), image("diff"));
    assert_eq!((actual.width(), actual.height()), (64, 36));
    assert!(
        difference == atlas_image::diff_image(&recorded, &actual).unwrap(),
        "the difference"
    );
    assert!(
        bytes(&scratch, &reference) == before,
        "the reference is never written over"
    );
    // Without a folder for the images they go under the project's `.atlas`.
    assert_eq!(run(&scratch, &harness, &Options::default()).exit_code(), 1);
    assert!(scratch
        .path()
        .join(format!(".atlas/test-images/red_box.{key}.diff.png"))
        .is_file());
    // A bless takes the new picture.
    assert_eq!(run(&scratch, &harness, &bless()).exit_code(), 0);
    assert!(bytes(&scratch, &reference) != before, "recorded again");
    assert_eq!(run(&scratch, &harness, &Options::default()).exit_code(), 0);
    // Another size is a mismatch too, never a picture of another size compared in part.
    scratch.write(
        "tests/look.scenario.atl",
        &PICTURE.replace("[64, 36]", "[32, 18]"),
    );
    let report = run(&scratch, &harness, &Options::default());
    assert_eq!(report.cases[0].status, Status::Failed);
    let message = report.cases[0].message.clone().unwrap();
    assert!(message.contains("32x18"), "{message}");
}

#[test]
fn a_missing_reference_is_a_notice() {
    let Some(key) = key() else { return };
    let scratch = project("missing");
    let report = run(&scratch, &harness(), &Options::default());
    let case = &report.cases[0];
    assert_eq!(case.status, Status::Skipped, "{:?}", case.message);
    let message = case.message.clone().unwrap();
    assert!(message.contains("ATL-TEST-0010"), "{message}");
    assert!(
        message.contains(&format!("tests/images/red_box.{key}.png")),
        "{message}"
    );
    assert!(
        case.log.iter().any(|l| l == "after the picture"),
        "the case goes on"
    );
    assert!(
        case.log.iter().any(|l| l.contains("ATL-TEST-0010")),
        "{:?}",
        case.log
    );
    assert_eq!(report.exit_code(), 0);
    let lines = report.lines();
    assert!(lines[0].starts_with("SKIP look: "), "{lines:?}");
    assert_eq!(lines[1], "atlas test: 1 case, 1 skipped");
    assert!(
        report.to_json().contains("\"status\": \"skipped\""),
        "{}",
        report.to_json()
    );
    assert!(
        report.to_json().contains("\"skipped\": 1"),
        "{}",
        report.to_json()
    );
    let junit = report.to_junit();
    assert!(junit.contains("errors=\"0\" skipped=\"1\""), "{junit}");
    assert_eq!(junit.matches("<skipped ").count(), 1, "{junit}");
    // The picture is left to look at, and nothing is recorded by itself.
    assert!(scratch
        .path()
        .join(format!(".atlas/test-images/red_box.{key}.actual.png"))
        .is_file());
    assert!(!scratch.path().join("tests/images").exists());
    // A later check that fails is a failure, whatever the notice said.
    let failing = PICTURE.replace(
        "{ id: \"after\"",
        "{ check: { entity: \"ent_crate\", field: \"position.x\", equals: 9.0 } }, { id: \"after\"",
    );
    scratch.write("tests/look.scenario.atl", &failing);
    let report = run(&scratch, &harness(), &Options::default());
    assert_eq!(report.cases[0].status, Status::Failed);
    assert!(report.cases[0]
        .message
        .clone()
        .unwrap()
        .contains("ATL-TEST-0002"));
}

#[test]
fn no_adapter_is_a_notice_not_a_pass() {
    let scratch = project("no-adapter");
    let none = Harness::data()
        .graphics(|_| Err(err!(atlas_rhi::errors::NO_ADAPTER, reason = "none here")));
    let report = run(&scratch, &none, &Options::default());
    let case = &report.cases[0];
    assert_eq!(case.status, Status::Skipped, "{:?}", case.message);
    let message = case.message.clone().unwrap();
    for part in ["ATL-TEST-0011", "`red_box`", "none here"] {
        assert!(message.contains(part), "{part} in {message}");
    }
    assert!(
        case.log.iter().any(|l| l == "after the picture"),
        "the case goes on"
    );
    assert_eq!(report.exit_code(), 0);
    // Of two notices the first is the message and both are in the log.
    let two = PICTURE.replace(
        "{ id: \"after\"",
        "{ capture: { name: \"again\", tick: 2 } }, { id: \"after\"",
    );
    scratch.write("tests/look.scenario.atl", &two);
    let report = run(&scratch, &none, &Options::default());
    let case = &report.cases[0];
    assert!(case.message.clone().unwrap().contains("`red_box`"));
    assert!(
        case.log.iter().any(|l| l.contains("`again`")),
        "{:?}",
        case.log
    );
    // A bless with no adapter records nothing and says so.
    let report = run(&scratch, &none, &bless());
    assert_eq!(report.cases[0].status, Status::Skipped);
    assert!(!scratch.path().join("tests/images").exists());
    // A device that cannot be made is an error of the case, not a machine without one.
    let broken = Harness::data().graphics(|_| Err(AtlasError::Internal("lost".to_owned())));
    let report = run(&scratch, &broken, &Options::default());
    assert_eq!(report.cases[0].status, Status::Error);
}

#[test]
fn a_bless_without_a_reason_is_refused() {
    let scratch = project("reason");
    let none = Harness::data()
        .graphics(|_| Err(err!(atlas_rhi::errors::NO_ADAPTER, reason = "none here")));
    for reason in [None, Some(" ".to_owned())] {
        let options = Options { reason, ..bless() };
        let report = run(&scratch, &none, &options);
        assert_eq!(report.cases[0].status, Status::Error);
        let message = report.cases[0].message.clone().unwrap();
        assert!(message.contains("ATL-TEST-0012"), "{message}");
    }
    // The reference names its picture inside the project's images only.
    let bad = |name: &str| {
        let text = PICTURE.replace("red_box", name);
        Scenario::from_atl("x", &text).unwrap_err().to_string()
    };
    for name in [
        "",
        "../red",
        "a/b",
        "Red",
        "a.b",
        "con caf",
        &"x".repeat(65),
    ] {
        assert!(bad(name).contains("`name`"), "{}", bad(name));
    }
}
