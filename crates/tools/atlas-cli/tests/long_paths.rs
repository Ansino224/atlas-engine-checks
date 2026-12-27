//! The command line on a project in a folder over the 260 characters of the old Windows limit,
//! with accents (RR-1): made, checked, built and run by the real `atlas` binary.
#![expect(clippy::expect_used, reason = "a test may panic with a message")]

use std::path::{Path, PathBuf};
use std::process::Command;

/// A folder of its own, removed at the end of the test.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn atlas(verb: &str, dir: &Path, rest: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_atlas"))
        .arg(verb)
        .arg(dir)
        .args(rest)
        .output()
        .expect("start atlas");
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{verb}: {text}");
    text
}

#[test]
fn a_project_in_a_long_accented_folder_is_made_checked_built_and_run() {
    let top = std::env::temp_dir().join(format!("atlas-long-path-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&top);
    let _folder = Folder(top.clone());
    let dir = top
        .join("canción de otoño ünïcode/".repeat(10)) // lang-ignore
        .join("game");
    assert!(dir.as_os_str().len() > 260);
    atlas("new", &dir, &[]);
    atlas("check", &dir, &[]);
    atlas("build", &dir, &[]);
    assert!(dir.join(".atlas/build/manifest.txt").is_file());
    let played = atlas("run", &dir, &["--frames", "5"]);
    assert!(played.contains("result"), "{played}");
}
