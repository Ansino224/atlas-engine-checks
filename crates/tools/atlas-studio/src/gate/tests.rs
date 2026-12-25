//! The Gate A chain: the whole chain passes against the stored hashes and golden, and a failure
//! in any stage stops the chain there and names that stage.

use std::time::Duration;

use super::{run, stage_error, test_text, workspace, Ctx, GateReport, NATIVE_FRAMES, STAGES};
use crate::cli::GateOptions;

fn clock() -> impl FnMut() -> Duration {
    let mut t = Duration::ZERO;
    move || {
        t += Duration::from_millis(1);
        t
    }
}

fn chain(name: &str, fail_at: Option<&str>) -> GateReport {
    chain_seen(name, fail_at, |_| ()).0
}

/// Runs the chain in a kept folder and lets `look` read it before the folder is removed.
fn chain_seen<T>(
    name: &str,
    fail_at: Option<&str>,
    look: impl FnOnce(&std::path::Path) -> T,
) -> (GateReport, T) {
    // `chain-` keeps these folders apart from the fixed names of the other tests (a stage named
    // `native` once shared `atlas-gate-native-<pid>` with the native test, which ran in parallel and
    // deleted it mid-run).
    let dir = std::env::temp_dir().join(format!("atlas-gate-chain-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let options = GateOptions {
        keep: Some(dir.clone()),
        ..GateOptions::default()
    };
    let mut now = clock();
    let report = run(&options, test_text().unwrap(), &mut now, fail_at);
    let seen = look(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    (report, seen)
}

/// The detail of the `ok` line of `stage`.
fn ok_line<'a>(report: &'a GateReport, stage: &str) -> &'a str {
    report
        .lines
        .iter()
        .find(|l| l.starts_with(&format!("ok   {stage} ")))
        .unwrap_or_else(|| panic!("no ok line for {stage}: {:?}", report.lines))
}

/// One passing chain checked for everything a passing chain must show: every stage passed in
/// order, the imported model is a mesh entity of the scene and its GPU picture matches, and the
/// native stage wrote the template next to the data project and moved its entity. These were
/// four tests running the same chain (and the native build twice); one run checks the same
/// (L-ci-30, ci-test-cost 2026-12-01).
#[test]
fn the_whole_chain_passes_in_this_process() {
    let (report, (scene, native_made)) = chain_seen("pass", None, |dir| {
        let scene = std::fs::read_to_string(dir.join("gate/scenes/main.atl")).unwrap_or_default();
        (scene, dir.join("native").join("Cargo.toml").is_file())
    });
    assert_eq!(report.code, 0, "{}", report.lines.join("\n"));
    assert_eq!(report.lines.len(), STAGES.len() + 1);
    for (line, stage) in report.lines.iter().zip(STAGES) {
        assert!(line.starts_with(&format!("ok   {stage} ")), "{line}");
    }
    assert!(report.lines.last().unwrap().starts_with("GATE A: PASSED"));
    gate_a_chain_shows_mesh_entity(&report, &scene);
    gate_a_screenshot_shows_gpu_model_picture(&report);
    gate_a_native_stage_moves_entity(&report, native_made);
}

fn gate_a_chain_shows_mesh_entity(report: &GateReport, scene: &str) {
    assert!(
        scene.contains("Mesh") && scene.contains("assets/tri.gltf"),
        "{scene}"
    );
    let shot = ok_line(report, "screenshot");
    assert!(shot.contains("imported model"), "{shot}");
}

#[test]
fn a_failure_in_each_stage_stops_the_chain_there_and_names_it() {
    for (at, stage) in STAGES.iter().enumerate() {
        let report = chain(stage, Some(stage));
        assert_eq!(report.code, 1, "{stage}");
        assert_eq!(report.failed, Some(*stage));
        for (line, before) in report.lines.iter().zip(&STAGES[..at]) {
            assert!(line.starts_with(&format!("ok   {before} ")), "{line}");
        }
        assert!(
            report.lines[at].starts_with(&format!("FAIL {stage} ")),
            "{:?}",
            report.lines
        );
        assert!(
            report.lines[at + 1].contains("ATL-STUDIO-0005"),
            "{:?}",
            report.lines
        );
        assert!(
            report.lines[at + 2].starts_with("  fix: "),
            "{:?}",
            report.lines
        );
        assert_eq!(
            report.lines.last().unwrap(),
            &format!("GATE A: FAILED at {stage}")
        );
        assert_eq!(report.lines.len(), at + 4, "nothing runs after the failure");
    }
}

#[test]
fn a_stored_hash_that_differs_fails_with_both_values() {
    let mut ctx = Ctx {
        dir: std::env::temp_dir(),
        text: test_text().unwrap(),
        runner: None,
        update: false,
        expected: vec![("run".into(), "aaaa".into())],
        expected_file: "tests/gate-a/expected.txt",
        option: "--gate-a",
        computed: Vec::new(),
        cargo: "cargo".into(),
    };
    let e = ctx.compare("run", "bbbb").unwrap_err().to_string();
    assert!(
        e.contains("ATL-STUDIO-0005") && e.contains("bbbb") && e.contains("aaaa"),
        "{e}"
    );
    assert!(ctx.compare("run", "aaaa").is_ok());
    assert!(
        ctx.compare("content", "cccc").is_err(),
        "a missing stored value fails"
    );
    ctx.update = true;
    assert!(
        ctx.compare("run", "bbbb").is_ok(),
        "--update keeps the new value"
    );
    assert_eq!(stage_error("x", "y").code().to_string(), "ATL-STUDIO-0005");
}

#[test]
fn keep_refuses_a_folder_that_exists() {
    let dir = std::env::temp_dir().join(format!("atlas-gate-keep-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let options = GateOptions {
        keep: Some(dir.clone()),
        ..GateOptions::default()
    };
    let mut now = clock();
    let report = run(&options, test_text().unwrap(), &mut now, None);
    assert_eq!(report.failed, Some("new"));
    assert!(
        report.lines[0].contains("--keep needs a new folder"),
        "{:?}",
        report.lines
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The stages run from the project's folder, where a relative path names another place: a folder
/// given relative is the one below the folder the person is in.
#[test]
fn keep_takes_a_relative_folder() {
    let relative = std::path::Path::new("atlas-gate-never-made").join("kept");
    let options = GateOptions {
        keep: Some(relative.clone()),
        ..GateOptions::default()
    };
    let (dir, temporary) = workspace(&options, &super::GATE_A).unwrap();
    assert!(dir.is_absolute(), "{}", dir.display());
    assert_eq!(dir, std::env::current_dir().unwrap().join(relative));
    assert!(!temporary && !dir.exists());
}

fn gate_a_native_stage_moves_entity(report: &GateReport, made: bool) {
    let detail = ok_line(report, "native");
    assert!(
        made,
        "the stage writes the native template next to the data project"
    );
    // NATIVE_FRAMES ticks of 1/60 s at the template's one metre per second.
    assert_eq!(NATIVE_FRAMES, 30);
    assert!(
        detail.contains("ent_mover1") && detail.contains("0.5 0 0") && detail.contains("1 systems"),
        "{detail}"
    );
}

#[test]
fn gate_a_native_stage_skips_visibly_without_cargo() {
    let dir = std::env::temp_dir().join(format!("atlas-gate-nocargo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let options = GateOptions {
        keep: Some(dir.clone()),
        cargo: Some("atlas-gate-no-such-cargo".into()),
        ..GateOptions::default()
    };
    let mut now = clock();
    let report = run(&options, test_text().unwrap(), &mut now, None);
    let _ = std::fs::remove_dir_all(&dir);
    let lines = report.lines.join(
        "
",
    );
    assert_eq!(report.code, 3, "{lines}");
    assert_eq!(report.failed, None, "{lines}");
    assert_eq!(report.skipped, vec!["native"], "{lines}");
    let at = STAGES.iter().position(|s| *s == "native").unwrap();
    for (line, stage) in report.lines.iter().zip(&STAGES[..at]) {
        assert!(line.starts_with(&format!("ok   {stage} ")), "{line}");
    }
    let skip = &report.lines[at];
    assert!(
        skip.starts_with("SKIP native ") && skip.contains("atlas-gate-no-such-cargo"),
        "{skip}"
    );
    assert!(
        report
            .lines
            .last()
            .unwrap()
            .starts_with("GATE A: NOT PASSED: native skipped"),
        "{lines}"
    );
}

fn gate_a_screenshot_shows_gpu_model_picture(report: &GateReport) {
    let shot = ok_line(report, "screenshot");
    if atlas_rhi::Gpu::shared_headless().is_ok() {
        assert!(
            shot.contains("the GPU picture of the model matches its reference"),
            "{shot}"
        );
    } else {
        assert!(shot.contains("GPU picture skipped: no adapter"), "{shot}");
    }
}

/// The chain works on the engine's source, which an installed engine does not have.
#[test]
fn a_release_has_no_gate() {
    let report = super::not_in_release(&super::GATE_A);
    assert_eq!(report.code, 2);
    assert_eq!(report.lines.len(), 1);
    assert!(
        report.lines[0].starts_with("GATE A: "),
        "{}",
        report.lines[0]
    );
}
