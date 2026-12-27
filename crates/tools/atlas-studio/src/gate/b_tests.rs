//! The Gate B chain: the whole chain passes on the sample, a failure in any stage stops it there
//! and names that stage, and the stages see the faults they are there for.

use std::path::{Path, PathBuf};
use std::time::Duration;

use atlas_core::Result;

use super::b::{self, GATE_B, STAGES};
use super::{drive, run_b, test_text, Ctx, Done, GateReport, Stages};
use crate::cli::{parse, Command, GateOptions};

fn clock() -> impl FnMut() -> Duration {
    let mut t = Duration::ZERO;
    move || {
        t += Duration::from_millis(1);
        t
    }
}

/// A folder of a test, removed with it.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("atlas-gateb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ctx(dir: &Path) -> Ctx {
    Ctx {
        dir: dir.to_path_buf(),
        text: test_text().unwrap(),
        runner: None,
        update: false,
        expected: Vec::new(),
        expected_file: GATE_B.expected_file,
        option: GATE_B.option,
        computed: Vec::new(),
        cargo: "cargo".into(),
    }
}

/// The detail of the `ok` line of `stage`.
fn ok_line<'a>(report: &'a GateReport, stage: &str) -> &'a str {
    report
        .lines
        .iter()
        .find(|l| l.starts_with(&format!("ok   {stage} ")))
        .unwrap_or_else(|| panic!("no ok line for {stage}: {:?}", report.lines))
}

/// Every stage for real over a copy of the sample, the game in this process (the T2 step runs
/// the chain with the built programs).
#[test]
fn gate_b_chain_passes_on_the_sample() {
    let folder = Folder::new("pass");
    let options = GateOptions {
        keep: Some(folder.0.clone()),
        ..GateOptions::default()
    };
    let report = run_b(&options, test_text().unwrap(), &mut clock(), None);
    let all = report.lines.join("\n");
    assert_eq!(report.code, 0, "{all}");
    assert_eq!(report.lines.len(), STAGES.len() + 1, "{all}");
    assert!(
        report.lines.last().unwrap().starts_with("GATE B: PASSED"),
        "{all}"
    );
    let sample = b::sample();
    let count = std::fs::read_dir(sample.join("tests"))
        .unwrap()
        .filter(|e| {
            let name = e.as_ref().unwrap().file_name();
            name.to_string_lossy().ends_with(".scenario.atl")
        })
        .count();
    assert!(count >= 7, "{count}");
    let scenarios = ok_line(&report, "scenarios");
    assert!(
        scenarios.contains(&format!("{count} scenarios")),
        "{scenarios}"
    );
    let error = ok_line(&report, "error");
    assert!(
        error.contains("ATL-SCR-0002") && error.contains("scripts/platform.as"),
        "{error}"
    );
    let figures = ok_line(&report, "figures");
    assert!(
        figures.contains("tick p50") && figures.contains("frame ") && figures.contains("peak"),
        "{figures}"
    );
    // The edits of the chain are undone: what is exported is the sample.
    let script = |dir: &Path| std::fs::read(dir.join("scripts/platform.as")).unwrap();
    assert_eq!(script(&folder.0.join("gate")), script(&sample));
}

/// Stages that do nothing.
#[derive(Default)]
struct Nothing {
    ran: Vec<&'static str>,
    ended: bool,
}

impl Stages for Nothing {
    fn run(
        &mut self,
        stage: &'static str,
        ctx: &mut Ctx,
        _: &mut dyn FnMut() -> Duration,
    ) -> Result<Done> {
        std::fs::create_dir_all(&ctx.dir).unwrap();
        self.ran.push(stage);
        Ok(Done::Passed(String::new()))
    }

    fn end(&mut self, ctx: &Ctx) {
        self.ended = ctx.dir.is_dir() || self.ran.is_empty();
    }
}

#[test]
fn gate_b_chain_names_the_failed_step() {
    // A folder name of its own: the temporary one is removed at the end, also after a failure.
    let chain = super::Chain {
        folder: "atlas-gateb-named",
        ..GATE_B
    };
    let place = std::env::temp_dir().join(format!("atlas-gateb-named-{}", std::process::id()));
    for (at, stage) in STAGES.iter().enumerate() {
        let mut stages = Nothing::default();
        let report = drive(
            &chain,
            &GateOptions::default(),
            test_text().unwrap(),
            &mut clock(),
            Some(stage),
            &mut stages,
        );
        assert_eq!(report.code, 1, "{stage}");
        assert_eq!(report.failed, Some(*stage));
        assert_eq!(stages.ran, STAGES[..at], "nothing runs after the failure");
        assert!(stages.ended, "the Studio closes before the folder goes");
        assert!(!place.exists(), "{stage} left its folder");
        assert_eq!(
            report.lines.last().unwrap(),
            &format!("GATE B: FAILED at {stage}")
        );
        assert!(
            report.lines[at + 1].contains(&format!("`{stage}`"))
                && report.lines[at + 2].contains("atlas-studio --gate-b --keep"),
            "{:?}",
            report.lines
        );
    }
}

fn small_project(folder: &Folder) -> Ctx {
    std::fs::create_dir_all(&folder.0).unwrap();
    atlas_project::create_project(&folder.0).unwrap();
    // The template's own scenario and scene are of another project.
    let _ = std::fs::remove_dir_all(folder.0.join("tests"));
    std::fs::create_dir_all(folder.0.join("tests")).unwrap();
    std::fs::write(
        folder.0.join("scenes/main.atl"),
        "//! atlas scene 1\n{ entities: [ { id: \"ent_stone1\", name: \"Stone\", transform: { position: [0.0, 0.0, 0.0] } } ] }\n",
    )
    .unwrap();
    ctx(&folder.0)
}

fn scenario(folder: &Folder, name: &str, x: f64) {
    let text = format!(
        "//! atlas scenario 1\n{{\n  name: \"{name}\",\n  steps: [\n    {{ id: \"wait\", wait: {{ ticks: 1 }} }},\n    {{ id: \"there\", check: {{ entity: \"ent_stone1\", field: \"position.x\", equals: {x:?}, within: 0.01 }} }},\n  ],\n}}\n"
    );
    let file = folder.0.join("tests").join(format!("{name}.scenario.atl"));
    std::fs::write(file, text).unwrap();
}

#[test]
fn every_scenario_of_the_folder_runs_and_a_failed_one_is_named() {
    let folder = Folder::new("scenarios");
    let ctx = small_project(&folder);
    assert!(
        b::scenarios(&ctx).is_err(),
        "a folder with none proves nothing"
    );
    scenario(&folder, "one", 0.0);
    let first = b::scenarios(&ctx).unwrap();
    assert!(first.contains("1 scenarios"), "{first}");
    scenario(&folder, "added_later", 77.0);
    let e = b::scenarios(&ctx).unwrap_err().to_string();
    assert!(e.contains("added_later"), "{e}");
}

#[test]
fn a_document_that_does_not_read_fails_the_check() {
    let folder = Folder::new("check");
    let ctx = small_project(&folder);
    super::stages::cli(&ctx, "check").unwrap();
    std::fs::write(
        folder.0.join("scenes/main.atl"),
        "//! atlas scene 1\n{ entities: [",
    )
    .unwrap();
    assert!(super::stages::cli(&ctx, "check").is_err());
}

#[test]
fn an_export_holds_only_its_files() {
    let folder = Folder::new("clean");
    std::fs::create_dir_all(folder.0.join("deps")).unwrap();
    for file in ["game.exe", "game.atlaspack"] {
        std::fs::write(folder.0.join(file), "x").unwrap();
    }
    let allowed = ["game.atlaspack".to_owned(), "game.exe".to_owned()];
    assert!(
        b::clean(&folder.0, &allowed).is_err(),
        "an empty folder too"
    );
    std::fs::remove_dir(folder.0.join("deps")).unwrap();
    b::clean(&folder.0, &allowed).unwrap();
    std::fs::write(folder.0.join("game.pdb"), "x").unwrap();
    let e = b::clean(&folder.0, &allowed).unwrap_err().to_string();
    assert!(e.contains("game.pdb"), "{e}");
    std::fs::remove_file(folder.0.join("game.pdb")).unwrap();
    std::fs::remove_file(folder.0.join("game.atlaspack")).unwrap();
    assert!(b::clean(&folder.0, &allowed).is_err(), "a missing file");
}

#[test]
fn a_changed_export_hash_names_the_stored_one_and_its_file() {
    let mut ctx = ctx(Path::new("nowhere"));
    ctx.expected = vec![("export".to_owned(), "aaaa".to_owned())];
    let e = ctx.compare("export", "bbbb").unwrap_err().to_string();
    assert!(
        e.contains("aaaa") && e.contains("bbbb") && e.contains("tests/gate-b/expected.txt"),
        "{e}"
    );
}

#[test]
fn gate_b_takes_the_options_of_a_gate() {
    let args = |list: &[&str]| parse(&list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>());
    let Ok(Command::GateB(options)) = args(&["--gate-b", "--runner", "a", "--update"]) else {
        panic!("no Gate B command");
    };
    assert_eq!(options.runner, Some(PathBuf::from("a")));
    assert!(options.update && options.keep.is_none());
    assert!(matches!(args(&["--gate-a"]), Ok(Command::GateA(_))));
    for bad in [
        &["--gate-a", "--gate-b"][..],
        &["--gate-b", "--uninstall"],
        &["--gate-b", "--scene", "a.atl"],
        &["--update"],
    ] {
        assert!(args(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_console_names_the_line_only_with_its_whole_number() {
    use super::b_play::names;
    for right in [
        "tick 4 script:scripts/platform.as: division by zero (line 18)",
        "scripts/platform.as:18: division by zero",
    ] {
        assert!(names(right, 18), "{right}");
        assert!(!names(right, 1), "{right}");
    }
    assert!(!names("scripts/platform.as: division by zero", 18));
}

#[test]
fn a_picture_shows_the_panel_only_in_its_colour_and_size() {
    use super::b_play::shows;
    let frame = |panel: [u8; 4], of: usize| {
        let mut pixels = [90, 100, 80, 255].repeat(1000 - of);
        pixels.extend(panel.repeat(of));
        pixels
    };
    let green = frame([10, 200, 12, 255], 100);
    assert!(shows(&green, 1) && !shows(&green, 0));
    let red = frame([200, 9, 12, 255], 100);
    assert!(shows(&red, 0) && !shows(&red, 1));
    assert!(!shows(&frame([200, 9, 12, 255], 10), 0), "too small");
    assert!(!shows(&frame([200, 120, 40, 255], 500), 0), "an orange");
}

/// A machine with no adapter leaves the reload stage out: the error stage then plays with no
/// picture, and the sample is as it was after it.
#[test]
fn the_error_stage_plays_without_the_reload_stage() {
    let folder = Folder::new("error");
    let ctx = ctx(&folder.0.join("gate"));
    b::copy(&b::sample(), &ctx.dir).unwrap();
    let before = super::content_hash(&ctx.dir).unwrap();
    let mut play = super::b_play::PlayStages::default();
    let said = play.error(&ctx);
    drop(play);
    b::forget_caches(&ctx);
    let said = said.unwrap();
    assert!(said.contains("scripts/platform.as line "), "{said}");
    assert_eq!(super::content_hash(&ctx.dir).unwrap(), before);
}

#[test]
fn a_chain_passes_without_a_card_and_says_what_it_left_out() {
    struct NoCard;
    impl Stages for NoCard {
        fn run(
            &mut self,
            stage: &'static str,
            _: &mut Ctx,
            _: &mut dyn FnMut() -> Duration,
        ) -> Result<Done> {
            Ok(match stage {
                "reload" => Done::Without("no graphics adapter".to_owned()),
                _ => Done::Passed(String::new()),
            })
        }
        fn end(&mut self, _: &Ctx) {}
    }
    let chain = super::Chain {
        folder: "atlas-gateb-no-card",
        ..GATE_B
    };
    let text = test_text().unwrap();
    let options = GateOptions::default();
    let report = drive(&chain, &options, text, &mut clock(), None, &mut NoCard);
    let last = report.lines.last().unwrap();
    assert_eq!(report.code, 0);
    assert!(
        last.starts_with("GATE B: PASSED")
            && last.ends_with("; reload skipped: no graphics adapter"),
        "{last}"
    );
}
