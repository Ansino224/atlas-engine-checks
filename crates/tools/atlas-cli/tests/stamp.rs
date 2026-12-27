//! `atlas stamp` on a real engine executable (WID-2): a copy of the `atlas` binary stamped as the
//! Hub is read by Windows' own reader of version information, and a stamped copy still runs, as
//! a program of the console and as a program with windows.
#![expect(clippy::expect_used, reason = "a test may panic with a message")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// A folder of its own, removed at the end of the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("atlas-stamp-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("make the folder");
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn output(command: &mut Command) -> Output {
    command
        .stdin(Stdio::null())
        .output()
        .expect("start the process")
}

/// A copy of the `atlas` binary named `file` in `dir`, stamped by the binary itself.
fn stamped(dir: &Path, file: &str, role: &str) -> PathBuf {
    let exe = dir.join(file);
    std::fs::copy(env!("CARGO_BIN_EXE_atlas"), &exe).expect("copy the binary");
    let out = output(Command::new(env!("CARGO_BIN_EXE_atlas")).args([
        "stamp",
        exe.to_str().expect("utf-8 path"),
        "--as",
        role,
        "--version",
        "0.1.0-beta.3",
    ]));
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe
}

#[test]
fn stamp_keeps_the_image_runnable() {
    let folder = Folder::new("run");
    for (file, role) in [("atlas.exe", "cli"), ("atlas-hub.exe", "hub")] {
        let exe = stamped(&folder.0, file, role);
        let out = output(Command::new(&exe).arg("--version"));
        assert!(out.status.success(), "{role}: {out:?}");
        let line = String::from_utf8_lossy(&out.stdout);
        assert!(line.starts_with("atlas "), "{role}: {line}");
    }
}

/// Windows' own reader of version information (`VersionInfo` of Windows PowerShell, part of the
/// system) reads the Hub's names and both versions.
#[cfg(windows)]
#[test]
fn windows_reads_the_hub_stamp() {
    let folder = Folder::new("read");
    let exe = stamped(&folder.0, "atlas-hub.exe", "hub");
    let script = "$v = (Get-Item -LiteralPath $env:ATLAS_TEST_EXE).VersionInfo; \
         \"$($v.CompanyName)|$($v.ProductName)|$($v.FileDescription)|$($v.FileVersion)|$($v.ProductVersion)|$($v.FileMajorPart).$($v.FileMinorPart).$($v.FileBuildPart).$($v.FilePrivatePart)|$($v.OriginalFilename)\"";
    let out = match Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("ATLAS_TEST_EXE", &exe)
        .stdin(Stdio::null())
        .output()
    {
        Ok(out) => out,
        Err(error) => {
            eprintln!("SKIPPED Windows' reading of the version: {error}");
            return;
        }
    };
    let said = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    assert_eq!(
        said,
        "Atlas Engine|Atlas Hub|Atlas Hub|0.1.0.3|0.1.0-beta.3|0.1.0.3|atlas-hub.exe",
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
