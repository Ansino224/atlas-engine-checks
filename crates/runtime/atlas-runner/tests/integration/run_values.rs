//! The rate and the seed of a project are the same in every kind of run (RN-1): headless,
//! controlled, in a window, `atlas test` and an exported game; and what was recorded before a
//! project could choose them still replays.

#![expect(
    clippy::unwrap_used,
    reason = "a test may unwrap and fail with a message"
)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use atlas_cli::export::export_project_with;
use atlas_runtime::{
    run_controlled, run_main, run_project, ProjectRun, ProjectSource, RunValues, ViewSource,
};
use atlas_test::{Harness, Options, Scenario, Status};

use crate::export::{Temp, GAME};

/// Ten seconds at 30 ticks a second.
const TICKS: u64 = 300;
/// Moves the marker a metre a second by the step scripts read.
const MOVER: &str = "void tick(LocalTransform& transform, const CollisionLayers& layers) {\n\
                     transform.translation.x += dt();\n}\n";
const SLOW: &str = "//! atlas settings 1\n{ boot: { rate_hz: 30, seed: 7, threads: 2 } }\n";
const DEFAULT: &str = "//! atlas settings 1\n{}\n";

/// The fixture project with `settings` and the marker moved by a script.
fn project(temp: &Temp, settings: &str) -> PathBuf {
    let dir = temp.project();
    let scene = dir.join("scenes/main.atl");
    let text = std::fs::read_to_string(&scene).unwrap();
    let marker = "transform: { position: [4.0, 0.0, 0.0] }";
    assert!(text.contains(marker));
    let moved =
        format!("{marker}, CollisionLayers: {{ layers: \"\", mask: \"\", contact_events: false }}");
    std::fs::write(&scene, text.replace(marker, &moved)).unwrap();
    std::fs::write(dir.join("scripts/mover.as"), MOVER).unwrap();
    std::fs::write(dir.join("settings.atl"), settings).unwrap();
    dir
}

fn place(run: &mut ProjectRun, id: &str) -> [f64; 3] {
    let places = run.places().unwrap();
    places.into_iter().find(|(name, _)| name == id).unwrap().1
}

/// The result of a headless run of `dir` as the command line makes it.
fn headless(dir: &Path, ticks: u64, extra: &[&str]) -> String {
    let frames = ticks.to_string();
    let mut args = vec![dir.display().to_string(), "--frames".to_owned(), frames];
    args.extend(extra.iter().map(|s| (*s).to_owned()));
    let mut lines = Vec::new();
    let code = run_main(&args, |_| {}, &mut || None, &mut |_| {}, &mut |line| {
        lines.push(line);
    });
    assert_eq!(code, 0, "{lines:?}");
    let line = lines.pop().unwrap();
    line.rsplit(' ').next().unwrap().to_owned()
}

/// The result of the exported game in `folder`.
fn exported(temp: &Temp, folder: &str) -> String {
    let user = temp.path("user");
    std::fs::create_dir_all(&user).unwrap();
    let output = Command::new(temp.path(&format!("{folder}/{GAME}.exe")))
        .args(["--headless", "--frames", "300", "--result"])
        .current_dir(&user)
        .env("APPDATA", &user)
        .env("XDG_DATA_HOME", &user)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code(), Some(0), "{stdout}");
    let start = "atlas runner: 300 ticks, result ";
    let line = stdout.lines().find_map(|l| l.strip_prefix(start));
    line.unwrap().to_owned()
}

#[test]
fn every_kind_of_run_has_the_same_values() {
    let temp = Temp::new("run_values");
    let dir = project(&temp, SLOW);

    // Step by step, with what a person can check: ten seconds are ten metres of the script.
    let mut run = run_project(&dir, |_| {}).unwrap();
    let asked = RunValues {
        rate_hz: 30,
        seed: 7,
        threads: 2,
    };
    assert_eq!(run.values(), asked);
    for _ in 0..TICKS {
        run.step().unwrap();
    }
    let expected = run.report().unwrap().hash.to_string();
    let marker = place(&mut run, "ent_marker")[0];
    let crate_y = place(&mut run, "ent_crate")[1];
    assert!((marker - 14.0).abs() < 1e-9, "{marker}");

    assert_eq!(headless(&dir, TICKS, &[]), expected, "a headless run");

    let loaded = run_project(&dir, |_| {}).unwrap();
    let report = run_controlled(loaded, Some(TICKS), &mut || None, &mut |_| {}, &mut |_| {});
    assert_eq!(report.unwrap().hash.to_string(), expected, "controlled");

    // A window at 60 frames a second, for ten seconds of the wall.
    let mut source = ProjectSource::new(run_project(&dir, |_| {}).unwrap()).unwrap();
    let mut frames = 0;
    while source.run().ticks() < TICKS {
        let frame = Duration::from_nanos(16_666_667);
        #[expect(
            clippy::default_trait_access,
            reason = "no input; atlas-platform, which names it, is not a dependency of the runner"
        )]
        let still = Default::default();
        source.next_view(frame, &still).unwrap();
        frames += 1;
    }
    assert!((599..=602).contains(&frames), "{frames} frames");
    let shown = source.run_mut().report().unwrap().hash.to_string();
    assert_eq!(shown, expected, "a window");

    // `atlas test`: the same places to the bit, with no rate in the scenario.
    let text = format!(
        "//! atlas scenario 1\n{{ steps: [\n\
         {{ wait: {{ ticks: {TICKS} }} }},\n\
         {{ check: {{ entity: \"ent_marker\", field: \"position.x\", equals: {marker:?}, within: 0.0 }} }},\n\
         {{ check: {{ entity: \"ent_crate\", field: \"position.y\", equals: {crate_y:?}, within: 0.0 }} }} ] }}\n"
    );
    let scenario = Scenario::from_atl("values", &text).unwrap();
    let case = Harness::data().run(&dir, "values", &scenario, &Options::default());
    assert_eq!(case.status, Status::Passed, "{:?}", case.message);

    // An export, which keeps its values when the project's settings change afterwards.
    export_project_with(&dir, &temp.preset("dist"), &temp.engine()).unwrap();
    assert_eq!(exported(&temp, "dist"), expected, "an export");
    std::fs::write(dir.join("settings.atl"), DEFAULT).unwrap();
    assert_eq!(exported(&temp, "dist"), expected, "the settings changed");
    let now = headless(&dir, TICKS, &[]);
    assert_ne!(now, expected);
    export_project_with(&dir, &temp.preset("again"), &temp.engine()).unwrap();
    assert_eq!(exported(&temp, "again"), now, "exported again");
}

/// A recording of the fixture made by the engine before RN-1 (`atlas run --frames 45 --record`,
/// the build of 2026-12-12), with the version of today's world hash: it holds no hash, and one of
/// version 5 is refused (EO-2). A recording has always had its seed and its rate.
const OLD_RECORDING: &str = "//! atlas recording 1
{
  version: 5,
  hash_version: 6,
  seed: 1,
  rate_hz: 60,
  config_hash: 0,
  world_hash0: 0,
  schedule_hash: 0,
  inputs: [],
  checkpoints: [],
}
";
/// The result that build gave for it, and for 120 ticks of the fixture.
const OLD_RESULT: &str = "3ac234b97b3554f4ec8200183b28be13060f820a0f3556cd34107ccd1d09efd9";
const OLD_120: &str = "16082c20606e71301c878f630635114b168c4c512941cb500239087c497e648c";

#[test]
fn what_was_run_before_the_settings_had_a_rate_is_the_same() {
    let temp = Temp::new("old_recording");
    let dir = temp.project();
    let file = temp.path("old.rec");
    std::fs::write(&file, OLD_RECORDING).unwrap();
    let replay = ["--replay", file.to_str().unwrap()];
    assert_eq!(headless(&dir, 120, &[]), OLD_120, "the defaults");
    assert_eq!(headless(&dir, 45, &replay), OLD_RESULT);
    // The project is at 30 ticks a second now: the old recording still runs at its 60.
    std::fs::write(dir.join("settings.atl"), SLOW).unwrap();
    assert_eq!(headless(&dir, 45, &replay), OLD_RESULT);
    assert_ne!(headless(&dir, 45, &[]), OLD_RESULT);
}
