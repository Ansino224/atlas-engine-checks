//! The CI must not disturb the person at the keyboard: the windowed steps run hidden by default,
//! the step that minimises and restores a window needs `--windows` or `CI`, and no process the CI
//! starts opens a console window.

use std::path::PathBuf;

use crate::exec::Cmd;
use crate::plan::{Plan, Scope};
use crate::quiet::{self, CREATE_NO_WINDOW, IDLE_PRIORITY_CLASS};
use crate::run::parse_args;
use crate::steps::{stress_skip_reason, windowed};
use crate::tier::Tier;

fn plan(windows: bool, hosted_ci: bool) -> Plan {
    Plan {
        tier: Tier::T2,
        scope: Scope::Full,
        target_dir: PathBuf::from("/t"),
        base: None,
        windows,
        hosted_ci,
        features: Vec::new(),
        first: Vec::new(),
    }
}

fn has(cmd: &Cmd, flag: &str) -> bool {
    cmd.args.iter().any(|a| a == flag)
}

/// The commands that start a program (not the cargo build).
fn runs(commands: &[Cmd]) -> Vec<&Cmd> {
    commands.iter().filter(|c| c.program != "cargo").collect()
}

fn stress_count(commands: &[Cmd]) -> usize {
    commands
        .iter()
        .filter(|c| has(c, "--stress-window"))
        .count()
}

#[test]
fn windowed_steps_pass_hidden_by_default() {
    let commands = windowed(&plan(false, false));
    let programs = runs(&commands);
    assert_eq!(programs.len(), 2, "the cube and the boids");
    for cmd in programs {
        assert!(has(cmd, "--hidden"), "{} runs visible", cmd.label);
        assert!(has(cmd, "--frames"));
    }
}

#[test]
fn the_stress_step_is_skipped_without_windows_or_ci_with_a_reason() {
    let p = plan(false, false);
    assert_eq!(stress_count(&windowed(&p)), 0);
    let reason = stress_skip_reason(&p).expect("a reason");
    assert!(!reason.contains('\n'), "one line");
    assert!(reason.contains("--windows") && reason.contains("CI"));
}

#[test]
fn the_stress_step_runs_with_the_windows_option() {
    let p = plan(true, false);
    assert_eq!(stress_count(&windowed(&p)), 1);
    assert_eq!(stress_skip_reason(&p), None);
}

#[test]
fn the_stress_step_runs_when_ci_is_set() {
    let p = plan(false, true);
    let commands = windowed(&p);
    assert_eq!(stress_count(&commands), 1);
    assert_eq!(stress_skip_reason(&p), None);
    // The other two programs stay hidden even on the hosted CI.
    let hidden = runs(&commands)
        .iter()
        .filter(|c| has(c, "--hidden"))
        .count();
    assert_eq!(hidden, 2);
}

#[test]
fn windows_option_runs_the_visible_step() {
    let commands = windowed(&plan(true, false));
    assert_eq!(runs(&commands).len(), 3);
    for cmd in &commands {
        assert!(!has(cmd, "--hidden"), "{} is hidden", cmd.label);
    }
}

#[test]
fn the_step_list_is_deterministic_and_stress_is_present_exactly_when_asked() {
    for windows in [false, true] {
        for hosted_ci in [false, true] {
            let p = plan(windows, hosted_ci);
            let first = windowed(&p);
            assert_eq!(first, windowed(&p), "windows {windows} ci {hosted_ci}");
            assert_eq!(stress_count(&first) == 1, windows || hosted_ci);
            assert_eq!(stress_skip_reason(&p).is_none(), windows || hosted_ci);
            assert_eq!(first.len(), 3 + usize::from(windows || hosted_ci));
        }
    }
}

#[test]
fn the_ci_variable_counts_only_when_it_has_a_value() {
    use std::ffi::OsStr;
    assert!(crate::run::ci_is_set(Some(OsStr::new("true"))));
    assert!(crate::run::ci_is_set(Some(OsStr::new("1"))));
    assert!(!crate::run::ci_is_set(Some(OsStr::new(""))));
    assert!(!crate::run::ci_is_set(None));
}

#[test]
fn the_windows_option_is_parsed_at_any_tier() {
    let args = |l: &[&str]| parse_args(&l.iter().map(|s| (*s).to_string()).collect::<Vec<_>>());
    assert!(!args(&[]).unwrap().windows);
    assert!(args(&["--windows"]).unwrap().windows);
    assert!(args(&["--tier", "t1", "--windows"]).unwrap().windows);
}

#[test]
fn every_spawned_command_has_no_console_window_flag_without_a_terminal() {
    assert_eq!(
        quiet::creation_flags(false, false) & CREATE_NO_WINDOW,
        CREATE_NO_WINDOW
    );
    let low = quiet::creation_flags(true, false);
    assert_eq!(low & CREATE_NO_WINDOW, CREATE_NO_WINDOW);
    assert_eq!(low & IDLE_PRIORITY_CLASS, IDLE_PRIORITY_CLASS);
    assert_eq!(quiet::creation_flags(false, false) & IDLE_PRIORITY_CLASS, 0);
    let command = quiet::command("some-program");
    assert_eq!(command.get_program(), "some-program");
}

/// L-ci-14: a child that shares the terminal's console gets the Ctrl-C typed there; a child
/// with its own hidden console does not. With a terminal there is a console to share, so no
/// window can flash and the flag is left off.
#[test]
fn a_child_of_a_terminal_shares_its_console_so_ctrl_c_reaches_it() {
    assert_eq!(quiet::creation_flags(false, true), 0);
    assert_eq!(quiet::creation_flags(true, true), IDLE_PRIORITY_CLASS);
    assert!(quiet::on_terminal([false, false, true]), "stderr alone");
    assert!(quiet::on_terminal([true, false, false]), "stdin alone");
    assert!(!quiet::on_terminal([false, false, false]), "all redirected");
}

/// The cause fix: commands are built in one place. A new `Command::new` anywhere else would be a
/// path that flashes a console, so the build fails instead. Every crate of the tool is read.
#[test]
fn no_source_file_builds_a_process_outside_the_one_place() {
    let tools = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut offenders = Vec::new();
    let mut read = 0;
    let crates = ["atlas-ci", "atlas-ci-core", "atlas-ci-checks"];
    for entry in crates
        .iter()
        .flat_map(|name| std::fs::read_dir(tools.join(name).join("src")).unwrap())
    {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        read += usize::from(["quiet.rs", "run.rs", "docs.rs"].contains(&name.as_str()));
        if path.extension().is_none_or(|e| e != "rs")
            || name.ends_with("_tests.rs")
            || name == "quiet.rs"
        {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for (number, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if code.contains("Command::new(") || code.contains("Process::new(") {
                offenders.push(format!("{name}:{}", number + 1));
            }
        }
    }
    assert_eq!(read, 3, "the core, the checks and the run were read");
    assert!(offenders.is_empty(), "use quiet::command: {offenders:?}");
}

/// A priority class asked for by a step (the benchmarks' `--priority`) is added to the console
/// rule, never put in its place: `creation_flags(priority)` alone dropped `CREATE_NO_WINDOW`.
#[test]
fn a_priority_class_keeps_the_no_window_flag() {
    const ABOVE_NORMAL: u32 = 0x0000_8000;
    let flags = quiet::flags_with_priority(ABOVE_NORMAL, false);
    assert_eq!(flags, CREATE_NO_WINDOW | ABOVE_NORMAL);
    assert_eq!(quiet::flags_with_priority(ABOVE_NORMAL, true), ABOVE_NORMAL);
    assert_eq!(quiet::flags_with_priority(0, false), CREATE_NO_WINDOW);
}

/// The cause fix for the flags: a step that sets its own creation flags replaced the console rule
/// of `quiet::command` (the benchmarks' cargo ran with a priority class only). Every
/// `.creation_flags(` call outside `quiet.rs` must take its value from `quiet`.
#[test]
fn every_creation_flags_call_takes_its_value_from_quiet() {
    let tools = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut offenders = Vec::new();
    let mut calls = 0;
    for name in ["atlas-ci", "atlas-ci-core", "atlas-ci-checks"] {
        for entry in std::fs::read_dir(tools.join(name).join("src")).unwrap() {
            let path = entry.unwrap().path();
            let file = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.extension().is_none_or(|e| e != "rs")
                || file.ends_with("_tests.rs")
                || file == "quiet.rs"
            {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let lines: Vec<&str> = text.lines().collect();
            for (number, line) in lines.iter().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                if !code.contains(".creation_flags(") {
                    continue;
                }
                calls += 1;
                // The value may continue on the next lines (rustfmt splits long calls).
                let call: String = lines[number..lines.len().min(number + 3)].concat();
                if !call.contains("quiet::") {
                    offenders.push(format!("{file}:{}", number + 1));
                }
            }
        }
    }
    assert!(calls >= 1, "the lock's low-priority start sets flags");
    assert!(offenders.is_empty(), "flags not from quiet: {offenders:?}");
}

fn env_of<'a>(cmd: &'a Cmd, key: &str) -> Option<&'a str> {
    cmd.env
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// The owner's rule (2026-12-05): every window a CI process opens is off screen and out of the
/// taskbar. Every process the CI starts through the lock carries `ATLAS_HEADLESS_WINDOWS=1`,
/// which `atlas-platform` reads in `run_window`; cargo hands it to the tests and they to the
/// programs they start.
#[test]
fn every_ci_process_asks_for_headless_windows() {
    assert_eq!(
        crate::locked::HEADLESS_WINDOWS_VAR,
        "ATLAS_HEADLESS_WINDOWS"
    );
    let process = crate::locked::prepare("some-program", &[], false);
    let value = process
        .get_envs()
        .find(|(k, _)| *k == "ATLAS_HEADLESS_WINDOWS")
        .and_then(|(_, v)| v);
    assert_eq!(value, Some(std::ffi::OsStr::new("1")));
}

/// Only what asks to be seen opens a visible window: the windowed examples under `--windows`
/// and the stress step, which minimises and restores a real window.
#[test]
fn only_the_asked_for_visible_runs_turn_headless_windows_off() {
    for (windows, hosted_ci) in [(false, false), (true, false), (false, true)] {
        for cmd in runs(&windowed(&plan(windows, hosted_ci))) {
            let want = if windows || has(cmd, "--stress-window") {
                Some("0")
            } else {
                None
            };
            assert_eq!(env_of(cmd, "ATLAS_HEADLESS_WINDOWS"), want, "{}", cmd.label);
        }
    }
}
