//! The identity of an exported executable (EXP-D) on the real runner: the subsystem by profile,
//! the icon, the version information and the manifest read back by our reader and by Windows,
//! and the result it still prints when its output is redirected.

#![expect(
    clippy::unwrap_used,
    reason = "a test may unwrap and fail with a message"
)]

use std::process::{Command, Stdio};

use atlas_cli::export::export_project_with;
use atlas_cli::identity::{version_texts, MANIFEST_TEXT};
use atlas_cli::pe_resources::{self, Id, GROUP_ICON, ICON, MANIFEST, VERSION};
use atlas_cli::{pe, pe_edit};
use atlas_project::{BuildProfile, GameIdentity, GameVersion, Preset};

use crate::export::{Temp, GAME};

/// The executable of an export with `preset`.
fn exported(temp: &Temp, preset: &Preset) -> (std::path::PathBuf, Vec<u8>) {
    let report = export_project_with(&temp.project(), preset, &temp.engine()).unwrap();
    let exe = report.out.join(format!("{GAME}.exe"));
    let bytes = std::fs::read(&exe).unwrap();
    (exe, bytes)
}

#[test]
fn release_export_is_gui_debug_is_console() {
    for (profile, subsystem) in [(BuildProfile::Release, 2), (BuildProfile::Debug, 3)] {
        let temp = Temp::new("subsystem");
        let preset = Preset {
            profile,
            ..temp.preset("dist")
        };
        let (_, bytes) = exported(&temp, &preset);
        assert_eq!(
            pe::read(&bytes).unwrap().subsystem,
            subsystem,
            "{profile:?}"
        );
    }
}

#[test]
fn exported_exe_has_icon_version_and_manifest() {
    let temp = Temp::new("identity");
    let preset = Preset {
        identity: GameIdentity {
            company: Some("Acme".to_owned()),
            product: Some("Fall Game".to_owned()),
            version: GameVersion::parse("1.2.3"),
            ..GameIdentity::default()
        },
        ..temp.preset("dist")
    };
    let (exe, bytes) = exported(&temp, &preset);
    let resources = pe_resources::read(&bytes).unwrap();
    let of = |kind: u16| {
        resources
            .iter()
            .filter(|r| r.kind == Id::Number(kind))
            .collect::<Vec<_>>()
    };
    assert_eq!((of(ICON).len(), of(GROUP_ICON).len()), (6, 1));
    assert_eq!(of(MANIFEST)[0].bytes, MANIFEST_TEXT.as_bytes());
    let texts = version_texts(&of(VERSION)[0].bytes).unwrap();
    for (key, value) in [
        ("CompanyName", "Acme"),
        ("ProductName", "Fall Game"),
        ("ProductVersion", "1.2.3"),
    ] {
        assert!(
            texts.contains(&(key.to_owned(), value.to_owned())),
            "{texts:?}"
        );
    }
    // A valid checksum, and the libraries and the time stamp of the runner as they were.
    let edited = pe::read(&bytes).unwrap();
    assert_eq!(pe_edit::checksum(&bytes), Some(edited.checksum));
    let runner = pe::read(&std::fs::read(temp.engine().runner).unwrap()).unwrap();
    assert_eq!(edited.libraries, runner.libraries);
    assert_eq!(edited.time_stamp, runner.time_stamp);
    windows_reads_the_version(&exe);
}

/// Windows' own reader of version information (`VersionInfo` of Windows PowerShell, part of the
/// system).
#[cfg(windows)]
fn windows_reads_the_version(exe: &std::path::Path) {
    let script = "$v = (Get-Item -LiteralPath $env:ATLAS_TEST_EXE).VersionInfo; \
         \"$($v.CompanyName)|$($v.ProductName)|$($v.FileDescription)|$($v.FileVersion)|$($v.FileMajorPart).$($v.FileMinorPart).$($v.FileBuildPart)|$($v.OriginalFilename)\"";
    let output = match Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("ATLAS_TEST_EXE", exe)
        .stdin(Stdio::null())
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            eprintln!("SKIPPED Windows' reading of the version: {error}");
            return;
        }
    };
    let said = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    assert_eq!(
        said,
        format!("Acme|Fall Game|Fall Game|1.2.3|1.2.3|{GAME}.exe"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(not(windows))]
fn windows_reads_the_version(_exe: &std::path::Path) {}

#[test]
fn headless_result_prints_when_redirected() {
    let temp = Temp::new("redirected");
    let (exe, bytes) = exported(&temp, &temp.preset("dist"));
    assert_eq!(pe::read(&bytes).unwrap().subsystem, 2, "no console");
    let user = temp.path("user");
    std::fs::create_dir_all(&user).unwrap();
    let game = || {
        let mut command = Command::new(&exe);
        command
            .current_dir(&user)
            .env("APPDATA", &user)
            .env("XDG_DATA_HOME", &user)
            .stdin(Stdio::null());
        command
    };
    let mut headless = game();
    headless.args(["--headless", "--frames", "60", "--result"]);
    // Through a pipe, and into a file.
    let piped = headless.output().unwrap();
    assert_eq!(piped.status.code(), Some(0));
    let piped = String::from_utf8(piped.stdout).unwrap();
    assert!(
        piped
            .lines()
            .any(|l| l.starts_with("atlas runner: 60 ticks, result ")),
        "{piped}"
    );
    let log = temp.path("log.txt");
    let status = headless
        .stdout(std::fs::File::create(&log).unwrap())
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(std::fs::read_to_string(&log).unwrap(), piped);
    // An error too: no pack beside the game.
    std::fs::remove_file(exe.with_extension("atlaspack")).unwrap();
    let failed = game()
        .args(["--headless", "--frames", "1"])
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&failed.stderr).contains("ATL-"));
}
