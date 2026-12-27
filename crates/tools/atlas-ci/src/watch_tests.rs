//! Tests of the watcher around each test binary (L-test-12): the crash it must not lose is played
//! by this very test binary, started again for one ignored test.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::exec::{Cmd, Runner};
use crate::retry::run_classified;
use crate::test_support::Fixture;
use crate::watch::{
    await_proof, cannot_start, cargo_args, crash_name, crash_note, find_debugger, finished,
    hosted_proof, keep_newest, limit, over, unfinished, Times, Watch, FLOOR, KEPT,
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

/// Not a check: a test that hangs (it ends by itself long after the watcher gave up on it).
#[test]
#[ignore = "sleeps ten minutes; the watch tests start it and kill it"]
fn played_a_hang() {
    std::thread::sleep(Duration::from_mins(10));
}

/// Not a check: what a step of `atlas-ci run` starts, from a process of normal priority.
#[cfg(windows)]
#[test]
#[ignore = "prints the priority of a step's child; a watch test starts it at normal priority"]
fn played_a_step() {
    let dir = Fixture::new();
    let repo = dir.repo();
    let ask = Cmd::new(
        "priority",
        "powershell",
        &[
            "-NoProfile",
            "-Command",
            "(Get-Process -Id $PID).PriorityClass",
        ],
    );
    println!(
        "child: {}",
        Runner::new(&repo).capture(&ask).unwrap().trim()
    );
}

/// Runs this binary for the tests `args` select under the watcher; its exit code and output.
fn watched(crashes: &Path, debugger: Option<PathBuf>, args: &[&str]) -> (i32, String) {
    watched_within(crashes, debugger, args, FLOOR)
}

/// [`watched`] with another shortest time limit.
fn watched_within(
    crashes: &Path,
    debugger: Option<PathBuf>,
    args: &[&str],
    floor: Duration,
) -> (i32, String) {
    let mut out = Vec::new();
    let watch = Watch {
        crashes: crashes.to_path_buf(),
        debugger,
        floor,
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

/// WF-19: a hung test held a T2 and its permit until somebody looked. The watcher ends the
/// program, names it and the tests it did not finish, and the step fails with that line.
#[test]
fn a_test_program_past_its_limit_is_killed_and_named() {
    let dir = Fixture::new();
    let crashes = dir.root().join("crashes");
    let (code, out) = watched_within(
        &crashes,
        None,
        &["--ignored", "--exact", "watch_tests::played_a_hang"],
        Duration::from_secs(2),
    );
    assert_eq!(code, 1, "{out}");
    let me = std::env::current_exe().unwrap();
    let name = me.file_name().unwrap().to_string_lossy().into_owned();
    let line = crash_note(&out).expect("one line says what happened");
    assert!(
        line.starts_with(&format!("killed: {name} timed out after ")),
        "{line}"
    );
    assert!(line.contains("watch_tests::played_a_hang"), "{line}");
    assert!(out.contains(crate::watch::FAILED_BINARY), "{out}");
    assert!(folders(&crashes).is_empty(), "no crash to keep");
    assert_eq!(
        Times::beside(&crashes).slowest(&me, &["--ignored".to_string()]),
        None,
        "only a pass is recorded"
    );
    // The step carries the line, and the train reads it as a time budget, not a change's fault.
    let verdict = crate::train::Verdict {
        note: format!("failed: tests ({line})"),
        step: "tests (f64)".to_string(),
        ..crate::train::Verdict::default()
    };
    assert_eq!(verdict.cause(), crate::train::Cause::Budget);
}

#[test]
fn a_program_with_no_history_gets_the_floor() {
    let minutes = Duration::from_mins;
    assert_eq!(FLOOR, minutes(10));
    assert_eq!(limit(None, FLOOR), minutes(10));
    assert_eq!(limit(Some(Duration::from_secs(28)), FLOOR), minutes(10));
    assert_eq!(limit(Some(minutes(21)), FLOOR), minutes(84), "four times");
}

/// The limit may never end an honest slow run: past it, a program that still reports tests goes
/// on, and only one that said nothing for the whole floor is ended.
#[test]
fn a_slow_program_that_still_reports_is_not_ended() {
    let (long, short) = (Duration::from_mins(30), Duration::from_mins(1));
    let at_limit = Duration::from_mins(10);
    assert!(
        !over(long, short, at_limit, FLOOR),
        "a test ended a minute ago"
    );
    assert!(over(long, FLOOR, at_limit, FLOOR));
    assert!(!over(short, short, at_limit, FLOOR));
    assert!(
        !over(FLOOR, FLOOR, Duration::from_mins(84), FLOOR),
        "its history allows more"
    );
}

#[test]
fn the_slowest_pass_of_a_program_is_kept_whatever_its_hash() {
    let dir = Fixture::new();
    let times = Times::beside(&dir.root().join("crashes"));
    let build = |hash: &str| PathBuf::from(format!("C:/t/deps/atlas_x-{hash}.exe"));
    let (one, two) = (build("0123456789abcdef"), build("fedcba9876543210"));
    assert_eq!(times.slowest(&one, &[]), None);
    for (seconds, kept) in [(30, 30), (90, 90), (40, 90)] {
        times.passed(&one, &[], Duration::from_secs(seconds));
        assert_eq!(times.slowest(&two, &[]), Some(Duration::from_secs(kept)));
    }
    // The ignored tests of a program are another run: the nested builds of atlas-cli take
    // minutes, its plain tests seconds.
    assert_eq!(times.slowest(&one, &["--ignored".to_string()]), None);
    // A pass seen by the watcher is recorded.
    let (code, _) = watched(&dir.root().join("crashes"), None, &["--list"]);
    assert_eq!(code, 0);
    let me = std::env::current_exe().unwrap();
    assert!(times.slowest(&me, &[]).is_some());
}

/// The nested builds say nothing for as long as cargo compiles, 1 256 s on a loaded machine.
#[test]
fn the_nested_builds_get_a_longer_floor() {
    let step = crate::steps::STEPS
        .iter()
        .find(|s| s.name == crate::steps::NATIVE_STEP)
        .unwrap();
    let crate::plan::Action::Build(commands) = step.action else {
        panic!("a build step");
    };
    let plan = crate::plan::Plan {
        tier: crate::tier::Tier::T2,
        scope: crate::plan::Scope::Full,
        target_dir: PathBuf::from("/t"),
        base: None,
        windows: false,
        hosted_ci: false,
        features: Vec::new(),
        first: Vec::new(),
    };
    let env = commands(&plan)[0].env.clone();
    assert_eq!(
        env,
        [(crate::watch::FLOOR_VAR.to_string(), "60".to_string())]
    );
    assert_eq!(crate::watch::floor(Some("60")), Duration::from_hours(1));
    for other in [None, Some(""), Some("x"), Some("3")] {
        assert_eq!(
            crate::watch::floor(other),
            FLOOR,
            "never shorter: {other:?}"
        );
    }
}

/// WF-19: a test program ran at normal priority and starved every build below it (2026-12-19).
/// What a step starts is below normal even when `atlas-ci` itself is not.
#[cfg(windows)]
#[test]
fn a_child_of_a_step_runs_below_normal() {
    use std::os::windows::process::CommandExt;
    const NORMAL_PRIORITY_CLASS: u32 = 0x0000_0020;
    let output = crate::quiet::command(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "--nocapture",
            "watch_tests::played_a_step",
        ])
        .env_remove("ATLAS_LOW")
        .creation_flags(crate::quiet::flags_with_priority(
            NORMAL_PRIORITY_CLASS,
            crate::quiet::this_process_on_terminal(),
        ))
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(text.contains("child: BelowNormal"), "{text}");
}

#[test]
fn only_the_named_packages_run_when_a_step_names_them() {
    use crate::watch::left_alone;
    assert!(!left_alone(None, Some("x")));
    assert!(!left_alone(Some("x,y"), Some("y")));
    assert!(left_alone(Some("x,y"), Some("z")));
    assert!(left_alone(Some("xy"), Some("x")));
    assert!(
        !left_alone(Some("x"), None),
        "a program of unknown package runs"
    );
}

#[test]
fn a_binary_blocked_by_the_antivirus_is_named_as_such() {
    let says = |code| {
        let error = std::io::Error::from_raw_os_error(code);
        cannot_start(Path::new("a.exe"), &error).contains("BLOCKED BY THE ANTIVIRUS")
    };
    assert_eq!([says(225), says(226)], [cfg!(windows); 2]);
    assert!(!says(2), "a missing file is not a block");
}

#[test]
fn only_a_green_hosted_run_of_the_same_commit_stands_in_for_a_blocked_binary() {
    let dir = Fixture::new();
    let target = dir.repo().root().join("target");
    let crashes = target.join("ci/crashes");
    let green = target.join("hosted/green");
    fs::create_dir_all(&green).unwrap();
    fs::write(green.join("aaa"), "123\n").unwrap();
    fs::write(green.join("ccc"), "").unwrap();
    let proof = |name, head| hosted_proof(&crashes, Path::new(name), head);
    assert_eq!(proof("atlas_ui-1.exe", Some("aaa")).as_deref(), Some("123"));
    assert_eq!(proof("atlas_ui-1.exe", Some("bbb")), None, "another commit");
    assert_eq!(proof("atlas_ui-1.exe", Some("ccc")), None, "no run named");
    assert_eq!(proof("atlas_ui-1.exe", None), None, "changed files");
    assert_eq!(proof("atlas_ci-1.exe", Some("aaa")), None, "not run there");
}

#[test]
fn a_blocked_binary_waits_for_the_hosted_run_that_still_goes_on() {
    let dir = Fixture::new();
    let target = dir.repo().root().join("target");
    let crashes = target.join("ci/crashes");
    let (green, waiting) = (target.join("hosted/green"), target.join("hosted/waiting"));
    fs::create_dir_all(&green).unwrap();
    fs::create_dir_all(&waiting).unwrap();
    let tick = Duration::from_millis(5);
    let ask = |head| await_proof(&crashes, Path::new("atlas_ui-1.exe"), Some(head), tick);
    assert_eq!(ask("none"), None, "nothing to wait for");
    let old = fs::File::create(waiting.join("dead")).unwrap();
    old.set_modified(std::time::SystemTime::now() - Duration::from_mins(6))
        .unwrap();
    assert_eq!(ask("dead"), None, "the script that waited is gone");
    for (head, passes) in [("good", true), ("bad", false)] {
        fs::write(waiting.join(head), "").unwrap();
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| ask(head));
            std::thread::sleep(Duration::from_millis(50));
            assert!(!asked.is_finished(), "{head}: the run still goes on");
            if passes {
                fs::write(green.join(head), "77").unwrap();
            }
            fs::remove_file(waiting.join(head)).unwrap();
            assert_eq!(asked.join().unwrap().is_some(), passes, "{head}");
        });
    }
}
