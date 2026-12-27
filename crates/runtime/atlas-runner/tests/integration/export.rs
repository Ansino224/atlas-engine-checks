//! `atlas export` with this runner (build-system design, section 6.1, EX-4): the export folder
//! holds the runner renamed to the project's name and its pack (and the licence notices when the
//! preset asks for them) and nothing else, within the size budget, the same bytes every time, with nothing left in the project; and
//! the exported game runs to the result of `atlas run`.

#![expect(
    clippy::unwrap_used,
    reason = "a test may unwrap and fail with a message"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use atlas_cli::export::{
    allowed_files, export_project_checked, export_project_with, Engine, ExportOptions, ExportReport,
};
use atlas_cli::export_verify::verify_export;
use atlas_project::{BuildProfile, Preset};

/// The runner under test.
const RUNNER: &str = env!("CARGO_BIN_EXE_atlas-runner");
/// The project name of the fixture.
pub(crate) const GAME: &str = "fallgame";
/// Its id, the name of the folder of its saves.
pub(crate) const ID: &str = "fallgame-5d1c2e7a9b3f4860";

/// The size budget of an export of the fixture project, in bytes. Set from the first measurement
/// (2026-12-01, this runner built by `cargo test` in the dev profile of the workspace: opt-level
/// 1, line tables, dependencies at opt-level 3, not stripped): the executable 22 860 800 bytes,
/// the pack 2 166; the notices 345 380 (2026-12-02, an export with `notices`). The executable is the debug runner of the test build, so
/// the budget catches growth of the runner's dependency tree and of the pack, not the size of a
/// release product (stripped and LTO-built; not measured yet, see the limitations of atlas-cli).
/// Raised 2026-12-18 (lead) after SV-3 (the clock, animation graphs and resources in a save) took the
/// runner to 27 689 472 bytes: that size plus about 8 percent, so the next large growth is seen again.
/// Raised 2026-12-20 (lead) after SH-4 (materials with code of the project): 30 109 184 bytes, plus
/// about 6 percent. The goal of the release product is T-49 (TG-10 measures what each crate adds).
/// Raised 2026-12-23 (lead) after MV-4: 32 089 600 bytes with the package set of a T1, whose features
/// make the runner 0.8 MB larger than `-p atlas-runner` alone does; `main` was at 32 010 240.
// In a whole-workspace test build cargo unifies features, so this runner also holds our own physics solver
// (atlas-physics turns `own` on for its own tests); built alone it measured 31.6 MB on 2026-12-26 and with the
// workspace's features 33.6 MB. The budget follows the larger one until the test builds the runner alone (L-ci-72).
const EXE_BUDGET: u64 = 35_500_000; // fixed: the measured 33.6 MB debug runner of a workspace build plus about 5 percent
/// The pack of the fixture: three documents and one script.
const PACK_BUDGET: u64 = 4_096; // fixed: the measured 2 166 bytes plus room for a manifest field or two
/// The notices: the runner's crates and their licence texts.
const NOTICES_BUDGET: u64 = 420_000; // fixed: the measured 345 380 bytes plus about 20 percent for new crates
/// The whole export folder.
const TOTAL_BUDGET: u64 = EXE_BUDGET + PACK_BUDGET + NOTICES_BUDGET; // fixed: the sum of the parts

/// A folder of its own under the system's temporary folder, removed at the end.
pub(crate) struct Temp(PathBuf);

impl Temp {
    pub(crate) fn new(test: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "atlas-runner-export-{test}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// A copy of the fixture project.
    pub(crate) fn project(&self) -> PathBuf {
        let dir = self.path("project");
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game"),
            &dir,
        );
        dir
    }

    pub(crate) fn engine(&self) -> Engine {
        Engine::new(PathBuf::from(RUNNER), self.path("cache"))
    }

    pub(crate) fn preset(&self, out: &str) -> Preset {
        Preset {
            out: Some(self.path(out).to_string_lossy().into_owned()),
            ..Preset::default()
        }
    }

    fn export(&self, dir: &Path, out: &str) -> ExportReport {
        export_project_with(dir, &self.preset(out), &self.engine()).unwrap()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Every file under `dir` with its bytes, relative with `/`, sorted.
fn files_under(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), base, out);
            } else {
                let relative = entry.path().strip_prefix(base).unwrap().to_owned();
                let name = relative.to_string_lossy().replace('\\', "/");
                out.push((name, std::fs::read(entry.path()).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

fn names(files: &[(String, Vec<u8>)]) -> Vec<String> {
    files.iter().map(|(n, _)| n.clone()).collect()
}

#[test]
fn export_writes_only_allowed_files() {
    let temp = Temp::new("only_allowed_files");
    let dir = temp.project();
    temp.export(&dir, "dist");
    let written = names(&files_under(&temp.path("dist")));
    assert_eq!(written, allowed_files(GAME, false));
    assert_eq!(
        written,
        vec![format!("{GAME}.atlaspack"), format!("{GAME}.exe"),]
    );
    for leftover in [
        ".d", ".rlib", ".rmeta", ".pdb", ".exp", ".lib", ".log", ".tmp",
    ] {
        assert!(
            !written.iter().any(|n| n.ends_with(leftover)),
            "{leftover} in {written:?}"
        );
    }
}

#[test]
fn export_size_within_budget() {
    let temp = Temp::new("size_within_budget");
    let dir = temp.project();
    let preset = Preset {
        notices: true,
        ..temp.preset("dist")
    };
    let report = export_project_with(&dir, &preset, &temp.engine()).unwrap();
    let size = |name: &str| {
        report
            .files
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, s)| *s)
            .unwrap()
    };
    let exe = size(&format!("{GAME}.exe"));
    let pack = size(&format!("{GAME}.atlaspack"));
    let notices = size("THIRD-PARTY-NOTICES.txt");
    eprintln!("export sizes: exe {exe}, pack {pack}, notices {notices}");
    assert!(exe <= EXE_BUDGET, "the executable is {exe} bytes");
    assert!(pack <= PACK_BUDGET, "the pack is {pack} bytes");
    assert!(notices <= NOTICES_BUDGET, "the notices are {notices} bytes");
    assert!(report.total_bytes() <= TOTAL_BUDGET);
    assert_eq!(report.total_bytes(), exe + pack + notices);
}

/// The runner of this test run is the one cargo built beside it: the report names its profile, not
/// the preset's.
#[test]
fn the_report_names_the_runners_real_profile() {
    let temp = Temp::new("real_profile");
    let dir = temp.project();
    let report = temp.export(&dir, "dist");
    assert_eq!(temp.preset("dist").profile, BuildProfile::Release);
    assert_eq!(
        report.profile == Some(BuildProfile::Debug),
        cfg!(debug_assertions),
        "{:?} of {RUNNER}",
        report.profile
    );
    assert_eq!(report.preset_profile, BuildProfile::Release);
}

#[test]
fn export_twice_gives_identical_files() {
    let temp = Temp::new("twice_identical");
    let dir = temp.project();
    let first = temp.export(&dir, "one");
    let before = files_under(&temp.path("one"));
    let again = temp.export(&dir, "one");
    temp.export(&dir, "two");
    assert_eq!(
        files_under(&temp.path("one")),
        before,
        "an export over itself"
    );
    assert_eq!(files_under(&temp.path("two")), before, "a second folder");
    assert_eq!(again.files, first.files);
    assert_eq!(again.entries, first.entries);
    // A copy of the project elsewhere gives the same bytes too.
    let elsewhere = temp.path("moved");
    copy_dir(&dir, &elsewhere);
    temp.export(&elsewhere, "three");
    assert_eq!(files_under(&temp.path("three")), before, "another folder");
}

#[test]
fn export_leaves_no_intermediates_in_the_project() {
    let temp = Temp::new("no_intermediates");
    let dir = temp.project();
    let before = files_under(&dir);
    let report = temp.export(&dir, "dist");
    assert_eq!(files_under(&dir), before, "the project folder is unchanged");
    assert!(!dir.join(".atlas").exists());
    assert!(report.cache.starts_with(temp.path("cache")));
    assert!(report.cache.join("build/manifest.txt").is_file());
}

#[test]
fn exported_game_runs_to_the_result_of_atlas_run() {
    let temp = Temp::new("game_runs");
    let dir = temp.project();
    temp.export(&dir, "dist");
    let mut run = atlas_runtime::run_project(&dir, |_| {}).unwrap();
    for _ in 0..60 {
        run.step().unwrap();
    }
    let expected = run.report().unwrap().hash.to_string();
    let user = temp.path("user");
    std::fs::create_dir_all(&user).unwrap();
    let output = Command::new(temp.path(&format!("dist/{GAME}.exe")))
        .args(["--headless", "--frames", "60", "--result"])
        .current_dir(&user)
        .env("APPDATA", &user)
        .env("XDG_DATA_HOME", &user)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let line = format!("atlas runner: 60 ticks, result {expected}");
    assert!(stdout.lines().any(|l| l == line), "{stdout}");
    assert_eq!(
        names(&files_under(&temp.path("dist"))),
        allowed_files(GAME, false),
        "the game wrote nothing beside itself"
    );
}

#[test]
fn verify_passes_on_a_whole_export_and_leaves_nothing() {
    let temp = Temp::new("verify_whole");
    let dir = temp.project();
    let before = files_under(&dir);
    let options = ExportOptions {
        verify: true,
        ..ExportOptions::default()
    };
    let report =
        export_project_checked(&dir, &temp.preset("dist"), &temp.engine(), &options).unwrap();
    assert_eq!(files_under(&dir), before, "the project folder is unchanged");
    assert_eq!(
        names(&files_under(&temp.path("dist"))),
        allowed_files(GAME, false)
    );
    let verified = report.verified.clone().unwrap();
    let mut run = atlas_runtime::run_project(&dir, |_| {}).unwrap();
    for _ in 0..60 {
        run.step().unwrap();
    }
    assert_eq!(verified.ticks, 60);
    assert_eq!(verified.result, run.report().unwrap().hash.to_string());
    let line = format!("verified: 60 ticks, result {}", verified.result);
    assert!(
        report.lines().iter().any(|l| l.contains(&line)),
        "{:?}",
        report.lines()
    );
    // Without the option nothing is run and nothing claimed.
    let report = temp.export(&dir, "plain");
    assert_eq!(report.verified, None);
    assert!(!report.lines().iter().any(|l| l.contains("verified")));
}

#[test]
fn verify_fails_on_a_broken_export() {
    let temp = Temp::new("verify_broken");
    let dir = temp.project();
    let report = temp.export(&dir, "dist");
    verify_export(&dir, &report).unwrap();
    let pack = temp.path(&format!("dist/{GAME}.atlaspack"));
    let whole = std::fs::read(&pack).unwrap();
    let fails = |why: &str| {
        let error = verify_export(&dir, &report).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-EXPORT-0012", "{error}");
        assert!(error.to_string().contains(why), "{why}: {error}");
    };
    // A damaged pack, a cut one and none.
    let mut damaged = whole.clone();
    let last = damaged.len() - 1;
    damaged[last] ^= 1;
    std::fs::write(&pack, &damaged).unwrap();
    fails("exit code 2");
    std::fs::write(&pack, &whole[..whole.len() / 2]).unwrap();
    fails("exit code 2");
    std::fs::remove_file(&pack).unwrap();
    fails("exit code 2");
    std::fs::write(&pack, &whole).unwrap();
    verify_export(&dir, &report).unwrap();
    // A game that runs to another result than its project.
    let scene = dir.join("scenes/main.atl");
    let text = std::fs::read_to_string(&scene).unwrap();
    let moved = text.replacen("position: [", "position: [1", 1);
    assert_ne!(moved, text);
    std::fs::write(&scene, moved).unwrap();
    fails("its result is ");
    // A project folder that does not run.
    std::fs::write(&scene, "//! atlas scene 1\n{").unwrap();
    fails("the project folder does not run");
}
