//! What `atlas export --verify` says of an executable that cannot be run; the tests of
//! `atlas-runner` verify real exports, whole and broken.

use std::path::Path;
use std::time::Duration;

use super::{copy_project, result_of, run, verify_export};
use crate::export::export_project_with;
use crate::export_tests::{files_under, Rig};

#[test]
fn verify_of_an_executable_that_does_not_start_is_a_coded_error() {
    let rig = Rig::new();
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    // No `MZ` in front: Windows would offer to run a program of another age.
    std::fs::write(rig.out("dist/fall.exe"), "no program").unwrap();
    let error = verify_export(&rig.project(), &report).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0012", "{error}");
    assert!(error.to_string().contains("fall.exe"), "{error}");
    assert_eq!(crate::export::exit_code(&error), 1);
    // The files are there to look at, and the check left nothing beside them.
    assert_eq!(
        files_under(&rig.out("dist")),
        ["fall.atlaspack", "fall.exe"]
    );
    assert!(!rig.project().join(".atlas").exists());
}

#[test]
fn the_result_is_read_from_its_line() {
    let output = "atlas run: tick 60 result aa\natlas runner: 60 ticks, result bb\r\ntail\n";
    assert_eq!(result_of(output, "atlas runner: ").unwrap(), "bb");
    assert_eq!(
        result_of(
            "atlas run: tick 60 result aa\natlas run: 60 ticks, 3 entities, result cc\n",
            "atlas run: "
        )
        .unwrap(),
        "cc",
        "the last line wins"
    );
    for none in ["", "atlas runner: 60 ticks", "a result b"] {
        let error = result_of(none, "atlas runner: ").unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-EXPORT-0012", "{none}");
    }
}

/// A program of this machine that ends with code 3, and one that waits.
#[cfg(windows)]
#[test]
fn a_failed_and_a_hung_program_are_coded_errors() {
    let rig = Rig::new();
    let user = rig.scratch.path();
    let log = user.join("log");
    let shell = std::path::PathBuf::from(std::env::var_os("ComSpec").unwrap());
    let call = |script: &str, deadline: Duration| {
        run(&shell, &["/C", script], Path::new(user), &log, deadline)
    };
    let patient = Duration::from_mins(1);
    let fine = call("echo %APPDATA%", patient).unwrap();
    assert_eq!(fine.trim(), user.to_string_lossy());
    let error = call("echo why&& exit 3", patient).unwrap_err().to_string();
    assert!(error.contains("exit code 3: why"), "{error}");
    let error = call("exit 4", patient).unwrap_err().to_string();
    assert!(error.contains("it printed nothing"), "{error}");
    let start = std::time::Instant::now();
    let error = call("for /L %i in (0,0,1) do @rem", Duration::from_millis(200))
        .unwrap_err()
        .to_string();
    assert!(error.contains("did not end"), "{error}");
    assert!(start.elapsed() < Duration::from_secs(15));
}

#[test]
fn a_native_project_is_checked_on_a_copy_without_its_saves() {
    let rig = Rig::new();
    for file in [
        ".atlas/saves/slot.atlsave",
        "target/release/game.exe",
        "dist/game.exe",
        "src/target/aim.atl",
    ] {
        rig.scratch.write(&format!("game/{file}"), "x");
    }
    let before = files_under(&rig.project());
    let to = rig.out("copy");
    let skip = [rig.project().join("target"), rig.project().join("dist")];
    copy_project(&rig.project(), &to, &skip).unwrap();
    let copied = files_under(&to);
    assert!(
        copied.iter().any(|f| f == "src/target/aim.atl"),
        "{copied:?}"
    );
    assert!(copied.iter().any(|f| f == "project.atl"), "{copied:?}");
    for file in &copied {
        assert!(!file.starts_with(".atlas/"), "{file}");
        assert!(!file.starts_with("target/"), "{file}");
        assert!(!file.starts_with("dist/"), "{file}");
        let bytes = std::fs::read(rig.project().join(file)).unwrap();
        assert_eq!(std::fs::read(to.join(file)).unwrap(), bytes);
    }
    assert_eq!(files_under(&rig.project()), before);
}
