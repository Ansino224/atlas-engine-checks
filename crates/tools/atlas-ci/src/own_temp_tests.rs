use std::fs;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::exec::{Cmd, Runner};
use crate::own_temp::{env, folder, sweep, KEPT};
use crate::test_support::Fixture;

/// The line the child test below prints before its temporary folder.
const MARK: &str = "own-temp-child: ";

/// Not a check of its own: the program the tests below start, which says where it writes.
#[test]
fn a_child_says_its_temporary_folder() {
    let temp = std::env::temp_dir();
    let lock = crate::lock::Config::from_process_env().unwrap().path;
    println!("\n{MARK}{}|{}", temp.display(), lock.display());
}

/// The temporary folder and the lock file of a program that a run of `checkout` starts.
fn seen_by_a_child(checkout: &Fixture) -> (PathBuf, PathBuf) {
    let repo = checkout.repo();
    let runner = Runner::new(&repo).with_own_temp().unwrap();
    let me = std::env::current_exe().unwrap();
    let child = Cmd::new(
        "child",
        &me.to_string_lossy(),
        &[
            "--exact",
            "own_temp_tests::a_child_says_its_temporary_folder",
            "--nocapture",
        ],
    );
    let captured = runner.capture(&child).unwrap();
    let (result, kept) = runner.run_keep_stdout(&child);
    result.unwrap();
    let read = |text: &str| {
        let line = text.lines().find_map(|l| l.strip_prefix(MARK)).unwrap();
        let (temp, lock) = line.split_once('|').unwrap();
        (PathBuf::from(temp), PathBuf::from(lock))
    };
    assert_eq!(read(&captured), read(&kept), "every way to start a program");
    read(&captured)
}

/// The cause of the stale `ATL-TEST-0004` page (2026-12-12): programs of two runs that write the
/// same fixed name in the temporary folder wrote the same folder.
#[test]
fn two_checkouts_give_their_programs_different_temporary_folders() {
    let (one, two) = (Fixture::new(), Fixture::new());
    let (first, lock) = seen_by_a_child(&one);
    let (second, same_lock) = seen_by_a_child(&two);
    assert_ne!(first, second);
    assert!(first.is_dir() && second.is_dir());
    assert_eq!(first, seen_by_a_child(&one).0, "one checkout keeps its own");
    let machine = crate::lock::Config::from_process_env().unwrap().path;
    assert_eq!(lock, machine, "the lock stays the machine's");
    assert_eq!(same_lock, machine);
    for dir in [first, second] {
        fs::remove_dir_all(dir).unwrap();
    }
}

/// `sccache` keeps the temporary folder of whoever started its server, and that server compiles
/// for every checkout: a command that only compiles keeps the machine's folder.
#[test]
fn a_command_that_only_compiles_keeps_the_machines_folder() {
    for args in [
        &["clippy", "--locked"][..],
        &["build", "--locked"],
        &["test", "--locked", "--no-run"],
    ] {
        assert!(!Cmd::cargo("c", args).starts_our_programs(), "{args:?}");
    }
    assert!(Cmd::cargo("t", &["test", "--locked"]).starts_our_programs());
    assert!(Cmd::new("p", "atlas-explain", &["--check"]).starts_our_programs());
}

#[test]
fn the_folder_is_short_and_outside_the_checkout() {
    let checkout = Fixture::new();
    let temp = std::env::temp_dir();
    let dir = folder(&temp, checkout.root());
    assert_eq!(dir.parent(), Some(temp.as_path()));
    assert!(!dir.starts_with(checkout.root()));
    assert!(dir.file_name().unwrap().len() <= 20, "{}", dir.display());
}

#[test]
fn the_sweep_removes_what_is_older_than_a_day_and_nothing_else() {
    let temp = Fixture::new()
        .with("old/deep/file.txt", "x")
        .with("old.txt", "x")
        .with("new/file.txt", "x");
    let now = SystemTime::now();
    sweep(temp.root(), now);
    assert!(temp.root().join("old").is_dir(), "all of it is new");
    fs::write(temp.root().join("new.txt"), "x").unwrap();
    let later = fs::OpenOptions::new()
        .write(true)
        .open(temp.root().join("new.txt"))
        .unwrap();
    later.set_modified(now + KEPT).unwrap();
    drop(later);
    sweep(temp.root(), now + KEPT + Duration::from_mins(1));
    let left: Vec<_> = fs::read_dir(temp.root())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["new.txt"]);
}

#[test]
fn a_folder_that_cannot_be_made_is_an_error_not_a_shared_folder() {
    let checkout = Fixture::new();
    let place = Fixture::new();
    let dir = folder(place.root(), checkout.root());
    fs::write(&dir, "a file in its place").unwrap();
    let error = env(place.root(), checkout.root(), None).unwrap_err();
    assert!(error.contains("temporary folder"), "{error}");
}
