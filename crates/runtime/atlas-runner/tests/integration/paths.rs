//! Long and non-ASCII paths (RR-1, runtime robustness section 7): a project is exported from, and
//! its game runs from, a folder over the 260 characters of the old Windows limit with accents in
//! every name, and its saves and logs go to a user folder of the same kind.

#![expect(
    clippy::unwrap_used,
    reason = "a test may unwrap and fail with a message"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use atlas_cli::export::{export_project_checked, Engine, ExportOptions};

use crate::export::{copy_dir, Temp, GAME};

/// The old limit of a Windows path, which the folders of these tests are over.
const OLD_LIMIT: usize = 260;

/// `base` with folders of accented names below it, until the path is over the old limit.
fn long(base: &Path) -> PathBuf {
    let mut path = base.to_path_buf();
    while path.as_os_str().len() <= OLD_LIMIT {
        path.push("canción de otoño ünïcode"); // lang-ignore
    }
    path
}

#[test]
fn runner_runs_from_a_long_non_ascii_path() {
    let temp = Temp::new("long_path");
    let dir = long(&temp.path("project"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game"),
        &dir,
    );
    let out = long(&temp.path("dist"));
    let user = long(&temp.path("user"));
    std::fs::create_dir_all(&user).unwrap();
    // Exported, and checked by running the exported game, from and to long folders.
    let options = ExportOptions {
        verify: true,
        ..ExportOptions::default()
    };
    let report = export_project_checked(
        &dir,
        &atlas_project::Preset {
            out: Some(out.to_str().unwrap().to_owned()),
            ..atlas_project::Preset::default()
        },
        &Engine::new(
            PathBuf::from(env!("CARGO_BIN_EXE_atlas-runner")),
            temp.path("cache"),
        ),
        &options,
    )
    .unwrap();
    let verified = report.verified.unwrap();
    // Played by a person whose user folder is long too. The folder the process starts in is short:
    // Windows has no longer one.
    let game = out.join(format!("{GAME}.exe"));
    let output = Command::new(&game)
        .args([
            "--headless",
            "--frames",
            &verified.ticks.to_string(),
            "--result",
        ])
        .current_dir(temp.path("cache"))
        .env("APPDATA", &user)
        .env("XDG_DATA_HOME", &user)
        .output()
        .unwrap();
    let printed = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{printed}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(printed.contains(&verified.result), "{printed}");
    for folder in ["saves", "logs"] {
        let kept = std::fs::read_dir(user.join(GAME).join(folder)).map(Iterator::count);
        assert!(
            kept.as_ref().is_ok_and(|n| *n > 0),
            "nothing in {folder}: {kept:?}"
        );
    }
}
