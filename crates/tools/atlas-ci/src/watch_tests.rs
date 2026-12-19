//! Tests of the watcher around each test binary (L-test-12): the crash it must not lose is played
//! by this very test binary, started again for one ignored test.

use std::fs;
use std::path::{Path, PathBuf};

use crate::exec::{Cmd, Runner};
use crate::retry::run_classified;
use crate::test_support::Fixture;
use crate::watch::{
    cargo_args, crash_name, crash_note, find_debugger, finished, keep_newest, unfinished, Watch,
    KEPT,
};

/// Not a check: the program the tests below start. It ends with the code Windows gives a process
/// whose heap it found damaged, while another test still runs.
#[test]
#[ignore = "ends this process on purpose; the watch tests start it"]
fn played_a_heap_corruption() {
    std::process::exit(-1_073_740_940); // 0xC0000374
}

/// Not a check: ends by the abort of the standard library, a real exception a debugger sees.
#[test]
#[ignore = "ends this process on purpose; the watch tests start it"]
fn played_an_abort() {
    std::thread::sleep(std::time::Duration::from_secs(3)); // the debugger needs time to attach
    std::process::abort();
}

/// Runs this binary for the tests `args` select under the watcher; its exit code and output.
fn watched(crashes: &Path, debugger: Option<PathBuf>, args: &[&str]) -> (i32, String) {
    let mut out = Vec::new();
    let watch = Watch {
        crashes: crashes.to_path_buf(),
        debugger,
    };
    let args: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
    let code = watch
        .run(&std::env::current_exe().unwrap(), &args, &mut out)
        .unwrap();
    (code, String::from_utf8_lossy(&out).into_owned())
}

fn folders(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(dir)
        .map(|entries| entries.map(|e| e.unwrap().path()).collect())
        .unwrap_or_default();
    found.sort();
    found
}

#[test]
fn a_crash_keeps_its_exit_code_its_unfinished_tests_and_its_binary() {
    let dir = Fixture::new();
    let crashes = dir.root().join("crashes");
    let (code, out) = watched(
        &crashes,
        None,
        &[
            "--ignored",
            "--exact",
            "watch_tests::played_a_heap_corruption",
        ],
    );
    assert_eq!(code, -1_073_740_940, "cargo sees the code of the binary");
    let note = crash_note(&out).expect("one line says what happened");
    assert!(note.contains("0xC0000374 heap corruption"), "{note}");
    let kept = folders(&crashes);
    assert_eq!(kept.len(), 1, "{kept:?}");
    let text = fs::read_to_string(kept[0].join("crash.txt")).unwrap();
    assert!(text.contains("0xC0000374 heap corruption"), "{text}");
    assert!(
        text.contains("\n  watch_tests::played_a_heap_corruption\n"),
        "the unfinished test is named: {text}"
    );
    let me = std::env::current_exe().unwrap();
    let copy = kept[0].join(me.file_name().unwrap());
    assert_eq!(
        fs::metadata(copy).unwrap().len(),
        fs::metadata(&me).unwrap().len(),
        "a later build replaces the binary the dump needs"
    );
}

#[test]
fn a_binary_that_ends_by_itself_leaves_nothing_and_keeps_its_output() {
    let dir = Fixture::new();
    let crashes = dir.root().join("crashes");
    let (code, out) = watched(&crashes, None, &["--list"]);
    assert_eq!(code, 0);
    assert!(out.contains("watch_tests::played_an_abort: test"), "{out}");
    let (code, out) = watched(&crashes, None, &["--no-such-flag-xyz"]);
    assert_eq!(code, 101, "a failed harness is a failure, not a crash");
    assert_eq!(crash_note(&out), None);
    assert!(folders(&crashes).is_empty());
}

#[test]
fn a_debugger_leaves_the_dump_and_the_stacks_of_a_crash() {
    let Some(debugger) = find_debugger() else {
        eprintln!("skipping: no console debugger on this machine");
        return;
    };
    let dir = Fixture::new();
    let crashes = dir.root().join("crashes");
    let (code, out) = watched(
        &crashes,
        Some(debugger),
        &["--ignored", "--exact", "watch_tests::played_an_abort"],
    );
    assert!(crash_name(code).is_some(), "{code:#x} {out}");
    let kept = folders(&crashes);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(fs::metadata(kept[0].join("crash.dmp")).unwrap().len() > 0);
    let log = fs::read_to_string(kept[0].join("debugger.log")).unwrap();
    assert!(log.contains("played_an_abort"), "the stack names it: {log}");
}

#[test]
fn a_debugger_leaves_nothing_of_a_binary_that_ends_by_itself() {
    let Some(debugger) = find_debugger() else {
        eprintln!("skipping: no console debugger on this machine");
        return;
    };
    let dir = Fixture::new();
    let crashes = dir.root().join("crashes");
    let (code, out) = watched(&crashes, Some(debugger), &["--list"]);
    assert_eq!(code, 0);
    assert_eq!(crash_note(&out), None);
    assert!(folders(&crashes).is_empty(), "{:?}", folders(&crashes));
}

#[test]
fn only_the_codes_of_a_crash_are_crashes() {
    let of = |code: u32| crash_name(i32::from_ne_bytes(code.to_ne_bytes()));
    assert_eq!(of(0xC000_0374), Some("heap corruption"));
    assert_eq!(of(0xC000_0005), Some("access violation"));
    assert_eq!(of(0xC000_00FD), Some("stack overflow"));
    assert_eq!(of(0xC000_0409), Some("abort"));
    assert_eq!(of(0x8000_0003), Some("breakpoint"));
    assert_eq!(of(0xC000_0094), Some("abnormal end"));
    assert_eq!(of(0xC000_013A), None, "the person typed Ctrl-C");
    assert_eq!(of(0), None);
    assert_eq!(of(101), None, "failed tests");
    assert_eq!(of(u32::MAX), None, "a program's own -1");
}

#[test]
fn the_unfinished_tests_are_the_listed_ones_without_a_verdict() {
    let seen = "running 5 tests\ntest a::one ... ok\r\ntest a::two ... FAILED\n\
        test b ... ignored, slow\ntest c - should panic ... ok\n[layer] loaded\ntest d ... ";
    let done = finished(seen);
    let names: Vec<&str> = done.iter().map(String::as_str).collect();
    assert_eq!(names, ["a::one", "a::two", "b", "c"]);
    let listed =
        "a::one: test\na::two: test\nb: test\nc: test\nd: test\ne::f: test\ng: benchmark\n";
    assert_eq!(unfinished(listed, seen), ["d", "e::f"]);
}

#[test]
fn only_the_newest_crashes_are_kept() {
    let dir = Fixture::new();
    let crashes = dir.root().join("crashes");
    for n in 0..KEPT + 2 {
        fs::create_dir_all(crashes.join(format!("{:012}-{n}-x", 1000 + n))).unwrap();
    }
    let running = crashes.join(".4242");
    fs::create_dir_all(&running).unwrap();
    keep_newest(&crashes);
    assert!(
        running.exists(),
        "a binary that still runs keeps its folder"
    );
    fs::remove_dir_all(&running).unwrap();
    let left = folders(&crashes);
    assert_eq!(left.len(), KEPT);
    assert!(left[0].ends_with(format!("{:012}-2-x", 1002)), "{left:?}");
}

#[test]
fn a_new_crash_replaces_the_oldest_one_kept() {
    let dir = Fixture::new();
    let crashes = dir.root().join("crashes");
    for n in 0..KEPT {
        fs::create_dir_all(crashes.join(format!("{n:012}-1-x"))).unwrap();
    }
    let played = "watch_tests::played_a_heap_corruption";
    watched(&crashes, None, &["--ignored", "--exact", played]);
    let left = folders(&crashes);
    assert_eq!(left.len(), KEPT, "{left:?}");
    assert!(left[0].ends_with(format!("{:012}-1-x", 1)), "{left:?}");
    assert!(left[KEPT - 1].join("crash.txt").exists(), "{left:?}");
}

#[test]
fn the_tests_of_a_run_start_through_the_watcher_and_nothing_else_does() {
    let dir = Fixture::new();
    let repo = dir.repo();
    let runner = Runner::new(&repo).with_watch(Path::new("C:/t/atlas-ci.exe"));
    let tests = Cmd::cargo("t", &["test", "--locked", "-p", "a", "--", "x"]);
    let args = runner.arguments(&tests);
    assert_eq!(args[..2], ["test", "--config"]);
    assert!(
        args[2].starts_with("target.'cfg(all())'.runner=['C:/t/atlas-ci.exe', 'watch-test', '"),
        "{}",
        args[2]
    );
    assert_eq!(args[3..], ["--locked", "-p", "a", "--", "x"]);
    let build = Cmd::cargo("b", &["build", "--locked"]);
    assert_eq!(runner.arguments(&build), build.args);
    assert_eq!(Runner::new(&repo).arguments(&tests), tests.args);
    assert_eq!(
        cargo_args(Path::new("C:/it's/atlas-ci.exe"), Path::new("C:/t")),
        None,
        "a path a TOML literal cannot hold runs unwatched"
    );
}

#[test]
fn the_failure_of_a_step_says_that_a_binary_crashed() {
    let cmd = Cmd::cargo("t", &["test"]);
    let (result, _) = run_classified(&cmd, &mut |_: &Cmd| {
        (
            Err("failed: t".to_string()),
            "test a ... ok\ncrashed: x.exe 0xC0000374 heap corruption, 2 tests not finished, kept in d\n"
                .to_string(),
        )
    });
    let message = result.unwrap_err();
    assert_eq!(
        message,
        "failed: t (crashed: x.exe 0xC0000374 heap corruption, 2 tests not finished, kept in d)"
    );
}

#[test]
fn a_failed_binary_is_named_after_its_output() {
    let dir = Fixture::new();
    let crashes = dir.root().join("crashes");
    let (code, out) = watched(&crashes, None, &["--no-such-flag-xyz"]);
    assert_eq!(code, 101);
    let stem = std::env::current_exe()
        .unwrap()
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        out.contains(&format!("{}{stem}", crate::watch::FAILED_BINARY)),
        "{out}"
    );
    let (code, out) = watched(&crashes, None, &["--list"]);
    assert_eq!(code, 0);
    assert!(!out.contains(crate::watch::FAILED_BINARY), "{out}");
}
