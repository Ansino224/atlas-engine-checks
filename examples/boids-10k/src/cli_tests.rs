//! Tests of the strict parser: valid lines, each error kind, odd inputs, and fuzz-lite.

use atlas_core::fuzz::mutations;
use atlas_rhi::PresentMode;

use crate::cli::{parse, Args, Command};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn run(items: &[&str]) -> Args {
    match parse(args(items)) {
        Ok(Command::Run(a)) => a,
        other => panic!("expected a run for {items:?}, got {other:?}"),
    }
}

fn error(items: &[&str]) -> String {
    match parse(args(items)) {
        Err(e) => e.to_string(),
        Ok(c) => panic!("expected an error for {items:?}, got {c:?}"),
    }
}

#[test]
fn no_arguments_give_the_defaults() {
    let a = run(&[]);
    assert_eq!((a.boids, a.ticks, a.seed), (10_000, 300, 1));
    assert_eq!(a.size, (1280, 720));
    assert!(a.threads >= 1);
    assert_eq!((a.frames, a.snapshot.clone(), a.bench), (None, None, false));
    assert_eq!(a.present, PresentMode::Vsync);
}

#[test]
fn every_option_is_read() {
    let a = run(&[
        "--boids",
        "5",
        "--ticks",
        "6",
        "--threads",
        "7",
        "--seed",
        "8",
        "--frames",
        "9",
        "--size",
        "640x480",
        "--snapshot",
        "a.png",
        "--bench",
        "--no-vsync",
    ]);
    assert_eq!((a.boids, a.ticks, a.threads, a.seed), (5, 6, 7, 8));
    assert_eq!(a.frames, Some(9));
    assert_eq!(a.size, (640, 480));
    assert_eq!(a.snapshot.as_deref(), Some(std::path::Path::new("a.png")));
    assert!(a.bench);
    assert_eq!(a.present, PresentMode::Immediate);
}

#[test]
fn help_is_not_a_run() {
    assert_eq!(parse(args(&["--help"])).unwrap(), Command::Help);
    assert_eq!(
        parse(args(&["--boids", "3", "--help"])).unwrap(),
        Command::Help
    );
}

#[test]
fn help_does_not_hide_an_earlier_error() {
    assert!(error(&["--bogus", "--help"]).contains("--bogus"));
}

#[test]
fn an_unknown_option_names_itself() {
    let e = error(&["--boidz", "5"]);
    assert!(
        e.contains("unknown option") && e.contains("`--boidz`"),
        "{e}"
    );
    assert!(error(&["stray"]).contains("`stray`"));
}

#[test]
fn a_missing_value_names_the_option() {
    for option in [
        "--boids",
        "--ticks",
        "--threads",
        "--seed",
        "--frames",
        "--snapshot",
        "--size",
    ] {
        let e = error(&[option]);
        assert!(e.contains("needs a value") && e.contains(option), "{e}");
    }
}

#[test]
fn an_invalid_value_names_option_and_text() {
    for (option, bad) in [
        ("--boids", "ten"),
        ("--boids", "-5"),
        ("--boids", "1.5"),
        ("--boids", ""),
        ("--ticks", "99999999999999999999999"),
        ("--threads", "x"),
        ("--seed", "0x10"),
        ("--frames", "-1"),
        ("--size", "640"),
        ("--size", "640x"),
        ("--size", "x480"),
        ("--size", "axb"),
        ("--size", "1x2x3"),
        ("--size", "640X480"),
        ("--size", "4294967296x1"),
        ("--snapshot", ""),
    ] {
        let e = error(&[option, bad]);
        assert!(e.contains(option), "{e}");
        assert!(e.contains(&format!("`{bad}`")), "{e}");
    }
}

#[test]
fn a_value_that_looks_like_an_option_is_a_missing_value() {
    let e = error(&["--boids", "--bench"]);
    assert!(e.contains("needs a value") && e.contains("--boids"), "{e}");
    let e = error(&["--snapshot", "--bench"]);
    assert!(
        e.contains("needs a value") && e.contains("--snapshot"),
        "{e}"
    );
}

#[test]
fn a_repeated_option_keeps_the_last_value() {
    let a = run(&["--boids", "1", "--boids", "2", "--bench", "--bench"]);
    assert_eq!(a.boids, 2);
    assert!(a.bench);
}

#[test]
fn an_empty_argument_is_an_unknown_option() {
    assert!(error(&[""]).contains("unknown option"));
}

#[test]
fn a_very_long_argument_is_an_error_not_a_panic() {
    let long = "x".repeat(100_000);
    assert!(error(&[&long]).contains("unknown option"));
    let digits = "9".repeat(100_000);
    assert!(error(&["--boids", &digits]).contains("--boids"));
}

#[test]
fn the_largest_values_are_accepted() {
    let a = run(&["--ticks", "18446744073709551615", "--size", "4294967295x1"]);
    assert_eq!((a.ticks, a.size), (u64::MAX, (u32::MAX, 1)));
}

#[test]
fn damaged_command_lines_never_panic() {
    let sample = "--boids 100 --ticks 5 --threads 2 --seed 7 --frames 3 --size 64x48 --snapshot out.png --bench --no-vsync";
    let (mut ok, mut bad) = (0_u32, 0_u32);
    for bytes in mutations(sample.as_bytes(), 5_000) {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        match parse(text.split(' ').map(str::to_owned)) {
            Ok(_) => ok += 1,
            Err(_) => bad += 1,
        }
    }
    assert!(
        ok > 0 && bad > 0,
        "ok {ok}, bad {bad}: the corpus is one-sided"
    );
}

#[test]
fn the_hidden_option_is_a_flag_without_a_value() {
    assert!(!run(&[]).hidden);
    assert!(run(&["--hidden", "--frames", "5"]).hidden);
    assert!(run(&["--frames", "5", "--hidden"]).hidden);
}
