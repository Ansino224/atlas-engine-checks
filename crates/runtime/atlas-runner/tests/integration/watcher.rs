//! The runner watched by itself (RR-17): the same run, output and exit code as one that is not,
//! nothing left by a clean end, and a game that ends with the program its starter holds. The ends
//! that go wrong are tested in `atlas-runtime` (`watcher_tests.rs`).

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::runner::{cook_pack, files_under, project, run_in, text, Temp, NEEDS, RUNNER};

/// How long a test waits for a process before it calls it hung: a guard, never a speed claim.
const HANG: Duration = Duration::from_mins(5);

/// An exported game in a folder with a space and an accent, as a person has it.
fn game(temp: &Temp) -> PathBuf {
    let dist = temp.dir("Mi juego ñ"); // lang-ignore
    let exe = dist.join(format!("el juego{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(RUNNER, &exe).unwrap();
    let pack = cook_pack(&project(temp, "project"), &NEEDS);
    std::fs::write(exe.with_extension("atlaspack"), pack).unwrap();
    exe
}

#[test]
fn a_watched_run_is_the_same_run() {
    let temp = Temp::new("watched_run_is_the_same_run");
    let exe = game(&temp);
    let args = ["--headless", "--frames", "90", "--result"];
    let out = temp.dir("out");
    let alone = run_in(&exe, &args, &out, &temp.dir("user a"));
    let user = temp.dir("user ñ"); // lang-ignore
    let watched = run_in(&exe, &[&args[..], &["--watch"]].concat(), &out, &user);
    assert_eq!(alone.status.code(), Some(0), "{}", text(&alone.stderr));
    assert_eq!(watched.status.code(), Some(0), "{}", text(&watched.stderr));
    assert_eq!(text(&watched.stdout), text(&alone.stdout));
    assert_eq!(text(&watched.stderr), text(&alone.stderr));
    let written = files_under(&user);
    assert!(
        written.iter().all(|f| !f.contains("/reports/")),
        "{written:?}"
    );
    let logs = written.iter().filter(|f| f.contains("/logs/")).count();
    assert_eq!(logs, 1, "the watcher writes no log of its own: {written:?}");
}

#[test]
fn a_watched_run_that_cannot_start_says_so_once() {
    let temp = Temp::new("watched_run_that_cannot_start");
    let exe = game(&temp);
    std::fs::write(exe.with_extension("atlaspack"), "not a pack").unwrap();
    let user = temp.dir("user");
    let ended = run_in(&exe, &["--headless", "--watch"], &temp.dir("out"), &user);
    assert_eq!(ended.status.code(), Some(2));
    let errors = text(&ended.stderr);
    assert_eq!(errors.matches("error: ").count(), 1, "{errors}");
    assert!(errors.contains("ATL-PACK-0001"), "{errors}");
    assert!(files_under(&user).iter().all(|f| !f.contains("/reports/")));
}

/// Waits until `done`, at most [`HANG`].
#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < HANG, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// `exe` with `args` and its data in `user`, running.
fn started(exe: &Path, args: &[&str], user: &Path) -> Child {
    Command::new(exe)
        .args(args)
        .env("APPDATA", user)
        .env("XDG_DATA_HOME", user)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

/// Windows does not remove the file of a program that runs.
#[cfg(windows)]
#[test]
fn ending_the_program_ends_the_game_it_watches() {
    let temp = Temp::new("ending_the_program");
    let exe = game(&temp);
    let user = temp.dir("user");
    let forever = ["--headless", "--frames", "1000000000000", "--watch"];
    let mut watcher = started(&exe, &forever, &user);
    until("the game runs", || {
        files_under(&user).iter().any(|f| f.contains("/saves/"))
    });
    watcher.kill().unwrap();
    watcher.wait().unwrap();
    until("the game ends", || std::fs::remove_file(&exe).is_ok());
}

/// What Windows says of the process `id`: private bytes, and milliseconds of processor time.
#[cfg(windows)]
fn usage(id: u32) -> (u64, f64) {
    let script = format!(
        "$p = Get-Process -Id {id}; \"$($p.PrivateMemorySize64) $([int]($p.TotalProcessorTime.Ticks / 100))\""
    );
    let said = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .unwrap();
    let said = text(&said.stdout);
    let (memory, ticks) = said.trim().split_once(' ').unwrap();
    let ticks: u32 = ticks.parse().unwrap();
    (memory.parse().unwrap(), f64::from(ticks) / 100.0)
}

/// T-159: what the watcher costs, and the whole path of a game a person starts.
#[cfg(windows)]
#[test]
#[ignore = "opens a window and measures; run by hand"]
fn the_watcher_of_a_window_costs_little() {
    let temp = Temp::new("watcher_costs_little");
    let exe = game(&temp);
    let user = temp.dir("user");
    let (mut alone, mut watched) = (Duration::MAX, Duration::MAX);
    for _ in 0..20 {
        for (args, best) in [
            (&["--headless", "--frames", "1"][..], &mut alone),
            (&["--headless", "--frames", "1", "--watch"], &mut watched),
        ] {
            let start = Instant::now();
            assert!(started(&exe, args, &user).wait().unwrap().success());
            *best = start.elapsed().min(*best);
        }
    }
    println!("start and end of one tick: {alone:?} alone, {watched:?} watched (fastest of 20)");
    let user = temp.dir("window");
    let mut game = started(&exe, &[], &user);
    until("the game runs", || {
        assert!(game.try_wait().unwrap().is_none(), "the window opens");
        files_under(&user).iter().any(|f| f.contains("/saves/"))
    });
    std::thread::sleep(Duration::from_secs(5));
    let (memory, before) = usage(game.id());
    std::thread::sleep(Duration::from_secs(30));
    let (_, after) = usage(game.id());
    println!(
        "the watcher: {memory} private bytes, {:.2} ms of processor time in 30 s",
        after - before
    );
    game.kill().unwrap();
    game.wait().unwrap();
    until("the game ends", || std::fs::remove_file(&exe).is_ok());
    assert!(memory < 4_000_000, "T-159: {memory}");
}
