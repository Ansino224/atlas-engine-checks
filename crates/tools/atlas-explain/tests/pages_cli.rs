//! The page commands, run as a user would: write the pages, check them, damage them, check again.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::PathBuf;
use std::process::Command;

/// A temporary folder of the calling test alone: the samples write fixed-name folders inside it,
/// so tests that run in parallel must not share one (the hosted CI failed on that race).
fn private_temp() -> PathBuf {
    let test = std::thread::current()
        .name()
        .unwrap_or("test")
        .replace("::", "-");
    let dir =
        std::env::temp_dir().join(format!("atlas-explain-temp-{}-{test}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(args: &[&str]) -> (i32, String) {
    let temp = private_temp();
    let output = Command::new(env!("CARGO_BIN_EXE_atlas-explain"))
        .args(args)
        .env("TMP", &temp)
        .env("TEMP", &temp)
        .env("TMPDIR", &temp)
        .output()
        .unwrap();
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn fresh_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("atlas-explain-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[test]
fn written_pages_pass_the_check_and_damage_is_reported() {
    let dir = fresh_dir("pages");
    let path = dir.to_str().unwrap();
    assert_eq!(run(&["--pages", path]).0, 0);
    assert_eq!(
        run(&["--check-pages", path]).0,
        0,
        "fresh pages are current"
    );

    // A page that was edited by hand.
    let page = dir.join("ATL-CORE-0003.md");
    let mut text = std::fs::read_to_string(&page).unwrap();
    text.push_str("a line added by hand\n");
    std::fs::write(&page, text).unwrap();
    let (code, message) = run(&["--check-pages", path]);
    assert_eq!(code, 1);
    assert!(
        message.contains("ATL-CORE-0003.md is missing or stale"),
        "{message}"
    );
    assert_eq!(run(&["--pages", path]).0, 0, "writing again repairs it");
    assert_eq!(run(&["--check-pages", path]).0, 0);

    // A missing page.
    std::fs::remove_file(&page).unwrap();
    assert_eq!(run(&["--check-pages", path]).0, 1);
    assert_eq!(run(&["--pages", path]).0, 0);

    // A page of a code that no longer exists is reported, and writing removes it.
    let stale = dir.join("ATL-GONE-0001.md");
    std::fs::write(&stale, "old").unwrap();
    let (code, message) = run(&["--check-pages", path]);
    assert_eq!(code, 1);
    assert!(message.contains("ATL-GONE-0001.md"), "{message}");
    assert_eq!(run(&["--pages", path]).0, 0);
    assert!(!stale.exists(), "the stale page was removed");
    // Files that are not pages are left alone.
    let note = dir.join("README.md");
    std::fs::write(&note, "kept").unwrap();
    assert_eq!(run(&["--pages", path]).0, 0);
    assert!(note.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_page_commands_need_a_directory() {
    assert_eq!(run(&["--pages"]).0, 2);
    assert_eq!(run(&["--check-pages"]).0, 2);
}

/// Reads every file of a folder as `(name, bytes)`, sorted.
fn read_all(dir: &PathBuf) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            (
                path.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(&path).unwrap(),
            )
        })
        .collect();
    files.sort();
    files
}

#[test]
fn the_pages_do_not_change_with_the_language_or_the_temporary_folder() {
    let plain = fresh_dir("env-plain");
    let other = fresh_dir("env-other");
    let elsewhere = fresh_dir("env-temp");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let marker = "env-other-folder";

    let own = private_temp();
    let output = Command::new(env!("CARGO_BIN_EXE_atlas-explain"))
        .args(["--pages", plain.to_str().unwrap()])
        .env("TMP", &own)
        .env("TEMP", &own)
        .env("TMPDIR", &own)
        .output()
        .unwrap();
    assert!(output.status.success());

    let output = Command::new(env!("CARGO_BIN_EXE_atlas-explain"))
        .args(["--pages", other.to_str().unwrap()])
        .env_remove("LANG")
        .env_remove("LC_ALL")
        .env_remove("LC_MESSAGES")
        .env_remove("LANGUAGE")
        .env("TMP", &elsewhere)
        .env("TEMP", &elsewhere)
        .env("TMPDIR", &elsewhere)
        .output()
        .unwrap();
    assert!(output.status.success());

    let first = read_all(&plain);
    let second = read_all(&other);
    assert!(first.len() > 100, "{marker}: the pages were written");
    let differing: Vec<&str> = first
        .iter()
        .zip(&second)
        .filter(|(left, right)| left != right)
        .map(|(left, _)| left.0.as_str())
        .collect();
    assert_eq!(
        first.len(),
        second.len(),
        "the pages written differ in number"
    );
    assert!(
        differing.is_empty(),
        "the pages depend on the environment: {differing:?}"
    );
    for (name, bytes) in &first {
        let text = String::from_utf8_lossy(bytes);
        assert!(
            !text.contains(elsewhere.to_str().unwrap()),
            "{name} names the temporary folder"
        );
    }
    for dir in [plain, other, elsewhere] {
        let _ = std::fs::remove_dir_all(&dir);
    }
}
