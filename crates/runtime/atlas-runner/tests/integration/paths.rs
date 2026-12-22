//! Long and non-ASCII paths (RR-1, runtime robustness section 7): a project is exported from, and
//! its game runs from, a folder over the 260 characters of the old Windows limit with accents in
//! every name, and its saves and logs go to a user folder of the same kind. The length is the same
//! whatever the temporary folder is.

use std::path::{Path, PathBuf};

use atlas_cli::export::{export_project_checked, Engine, ExportOptions};

use crate::export::{copy_dir, Temp, GAME};

/// The length of the folders of these tests: well over the old limit of a Windows path (260).
const LENGTH: usize = 300;

/// The length of `path` as Windows counts it: UTF-16 units, not the bytes of `OsStr::len`, which
/// are more for a name with accents.
fn units(path: &Path) -> usize {
    path.to_string_lossy().encode_utf16().count()
}

/// `base` with folders of accented names below it, exactly [`LENGTH`] units long.
fn long(base: &Path) -> PathBuf {
    let name = "canción de otoño ünïcode"; // lang-ignore
    let whole = name.chars().count() + 1;
    let mut path = base.to_path_buf();
    while LENGTH - units(&path) > 2 * whole {
        path.push(name);
    }
    // The last folder takes what is left, with its separator.
    path.push("ñ".repeat(LENGTH - units(&path) - 1)); // lang-ignore
    assert_eq!(units(&path), LENGTH);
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
    let output = atlas_core::process::command(&game)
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
