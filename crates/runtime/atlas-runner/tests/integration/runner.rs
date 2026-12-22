//! The runner binary against the contract of the build-system design, section 6.2: a pack cooked
//! from the fixture project runs to the same result as `atlas run` on the folder, reads nothing
//! but its pack, writes only to the user's data folder, and refuses a pack it cannot run.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test may unwrap and fail with a message"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use atlas_assets::{cook, reach, PackManifest, Project, ProjectPath};
use atlas_project::ProjectRules;

/// The runner under test.
pub(crate) const RUNNER: &str = env!("CARGO_BIN_EXE_atlas-runner");
/// The project name of the fixture (its user data folder).
const GAME: &str = "fallgame";
/// Its id, the name of the folder of what it writes.
const ID: &str = "fallgame-5d1c2e7a9b3f4860";

/// A folder of its own under the system's temporary folder, removed at the end.
pub(crate) struct Temp(PathBuf);

impl Temp {
    pub(crate) fn new(test: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "atlas-runner-{test}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub(crate) fn dir(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_dir(from: &Path, to: &Path) {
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

/// A copy of the fixture project in `temp`.
pub(crate) fn project(temp: &Temp, name: &str) -> PathBuf {
    let dir = temp.0.join(name);
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game"),
        &dir,
    );
    dir
}

/// The pack of the project in `dir`, needing `features`: what the project reaches from its
/// manifest, each file as it is.
pub(crate) fn cook_pack(dir: &Path, features: &[&str]) -> Vec<u8> {
    let files = Project::open(dir).unwrap();
    let limits = atlas_format::Limits::project();
    let reached = reach(&files, &["project.atl"], &[&ProjectRules], &limits).unwrap();
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    let products: BTreeMap<ProjectPath, Vec<u8>> = reached
        .files
        .keys()
        .map(|path| (path.clone(), files.read_bytes(path).unwrap()))
        .collect();
    let manifest = PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: "scenes/main.atl".to_owned(),
        seed: 1,
        tick_rate: 60,
        features: features.iter().map(|f| (*f).to_owned()).collect(),
    };
    cook(&reached, &products, manifest).unwrap().pack
}

/// The features the fixture needs.
pub(crate) const NEEDS: [&str; 3] = ["physics", "saves", "scripts"];

/// The result hash of `atlas run` on the folder after `ticks` ticks (the data path of `atlas
/// run` is `atlas_runtime::run_project` with no registration).
fn atlas_run_hash(dir: &Path, ticks: u64) -> String {
    let mut run = atlas_runtime::run_project(dir, |_| {}).unwrap();
    for _ in 0..ticks {
        run.step().unwrap();
    }
    run.report().unwrap().hash.to_string()
}

/// Runs `exe` with `args` in `cwd`, with `user` as the user's data folder.
pub(crate) fn run_in(exe: &Path, args: &[&str], cwd: &Path, user: &Path) -> Output {
    Command::new(exe)
        .args(args)
        .current_dir(cwd)
        .env("APPDATA", user)
        .env("XDG_DATA_HOME", user)
        .output()
        .unwrap()
}

pub(crate) fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The hash of the `atlas runner: <ticks> ticks, result <hash>` line.
fn result_of(output: &Output, ticks: u64) -> String {
    let stdout = text(&output.stdout);
    let prefix = format!("atlas runner: {ticks} ticks, result ");
    stdout
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap_or_else(|| {
            panic!(
                "no result line in {stdout:?} (stderr {:?})",
                text(&output.stderr)
            )
        })
        .to_owned()
}

/// Every file under `dir`, relative, sorted.
pub(crate) fn files_under(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), base, out);
            } else {
                let relative = entry.path().strip_prefix(base).unwrap().to_owned();
                out.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn runner_result_hash_equals_atlas_run() {
    let temp = Temp::new("result_hash_equals_atlas_run");
    let cooked = project(&temp, "cooked");
    let pack = temp.dir("out").join("game.atlaspack");
    std::fs::write(&pack, cook_pack(&cooked, &NEEDS)).unwrap();
    let expected = atlas_run_hash(&project(&temp, "folder"), 90);
    let user = temp.dir("user");
    let output = run_in(
        Path::new(RUNNER),
        &[
            "--pack",
            pack.to_str().unwrap(),
            "--headless",
            "--frames",
            "90",
            "--result",
        ],
        &temp.dir("out"),
        &user,
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(result_of(&output, 90), expected);
}

#[test]
fn runner_reads_nothing_outside_its_pack_and_the_user_folder() {
    let temp = Temp::new("reads_nothing_outside_its_pack_and_the_user_folder");
    let dir = project(&temp, "project");
    let pack = cook_pack(&dir, &NEEDS);
    let expected = atlas_run_hash(&project(&temp, "folder"), 30);
    // The project is gone: only the exported executable and its pack are left.
    std::fs::remove_dir_all(&dir).unwrap();
    let dist = temp.dir("dist");
    let exe = dist.join(format!("{GAME}{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(RUNNER, &exe).unwrap();
    std::fs::write(dist.join(format!("{GAME}.atlaspack")), pack).unwrap();
    let before = files_under(&dist);
    let (elsewhere, user) = (temp.dir("elsewhere"), temp.dir("user"));
    let output = run_in(
        &exe,
        &["--headless", "--frames", "30", "--result"],
        &elsewhere,
        &user,
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(result_of(&output, 30), expected);
    assert_eq!(files_under(&dist), before, "nothing written beside the exe");
    assert!(files_under(&elsewhere).is_empty(), "nothing in the cwd");
    assert!(files_under(&user)
        .iter()
        .all(|f| f.starts_with(&format!("{ID}/"))));
}

#[test]
fn runner_refuses_a_pack_that_needs_a_missing_feature() {
    let temp = Temp::new("refuses_a_pack_that_needs_a_missing_feature");
    let dir = project(&temp, "project");
    let pack = temp.dir("out").join("game.atlaspack");
    std::fs::write(&pack, cook_pack(&dir, &["physics", "warp-drive"])).unwrap();
    let output = run_in(
        Path::new(RUNNER),
        &["--pack", pack.to_str().unwrap(), "--headless"],
        &temp.dir("out"),
        &temp.dir("user"),
    );
    assert_eq!(output.status.code(), Some(2));
    let stderr = text(&output.stderr);
    assert!(stderr.contains("ATL-PACK-0005"), "{stderr}");
    assert!(stderr.contains("warp-drive"), "{stderr}");
    let written = files_under(&temp.0.join("user"));
    let [log] = written.as_slice() else {
        panic!("one log, no save, no report: {written:?}");
    };
    // The game does not start, but its pack is whole: the log is where its others are (RR-26).
    assert!(log.starts_with(&format!("{ID}/logs/")), "{log}");
    let log = std::fs::read_to_string(temp.0.join("user").join(log)).unwrap();
    assert!(log.contains("ATL-PACK-0005"), "{log}");
}

#[test]
fn runner_refuses_a_newer_pack_version() {
    let temp = Temp::new("refuses_a_newer_pack_version");
    let dir = project(&temp, "project");
    let mut bytes = cook_pack(&dir, &NEEDS);
    // The pack version is the u32 after the 8-byte mark.
    let newer = atlas_assets::PACK_VERSION + 1;
    bytes[8..12].copy_from_slice(&newer.to_le_bytes());
    let pack = temp.dir("out").join("game.atlaspack");
    std::fs::write(&pack, bytes).unwrap();
    let output = run_in(
        Path::new(RUNNER),
        &["--pack", pack.to_str().unwrap(), "--headless"],
        &temp.dir("out"),
        &temp.dir("user"),
    );
    assert_eq!(output.status.code(), Some(2));
    let stderr = text(&output.stderr);
    assert!(stderr.contains("ATL-FORMAT-0007"), "{stderr}");
}

#[test]
fn runner_binary_exit_codes() {
    let temp = Temp::new("binary_exit_codes");
    let dir = project(&temp, "project");
    let pack = temp.dir("out").join("game.atlaspack");
    std::fs::write(&pack, cook_pack(&dir, &NEEDS)).unwrap();
    let (out, user) = (temp.dir("out"), temp.dir("user"));
    let code = |args: &[&str]| run_in(Path::new(RUNNER), args, &out, &user).status.code();
    let file = pack.to_str().unwrap();
    assert_eq!(
        code(&["--pack", file, "--headless", "--frames", "2"]),
        Some(0)
    );
    assert_eq!(code(&["--pack", file, "--no-such-option"]), Some(2));
    assert_eq!(
        code(&["--pack", "missing.atlaspack", "--headless"]),
        Some(2)
    );
    // No pack beside the test runner's own executable.
    assert_eq!(code(&["--headless"]), Some(2));
    let version = run_in(Path::new(RUNNER), &["--version"], &out, &user);
    assert_eq!(version.status.code(), Some(0));
    assert!(text(&version.stdout).contains(&format!("pack version {}", atlas_assets::PACK_VERSION)));
}

#[test]
fn runner_writes_saves_to_the_user_folder() {
    let temp = Temp::new("writes_saves_to_the_user_folder");
    let dir = project(&temp, "project");
    let pack_dir = temp.dir("out");
    let pack = pack_dir.join("game.atlaspack");
    std::fs::write(&pack, cook_pack(&dir, &NEEDS)).unwrap();
    let user = temp.dir("user");
    let output = run_in(
        Path::new(RUNNER),
        &[
            "--pack",
            pack.to_str().unwrap(),
            "--headless",
            "--frames",
            "5",
        ],
        &pack_dir,
        &user,
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let saved = files_under(&user);
    // The saves the game asks for and nothing else: the log of a run that ended well goes.
    assert!(!saved.is_empty());
    assert!(
        saved.iter().all(|f| f.starts_with(&format!("{ID}/saves/"))),
        "{saved:?}"
    );
    assert_eq!(files_under(&pack_dir), ["game.atlaspack"]);
}
