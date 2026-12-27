//! Tests of the strict parser: the defaults, every option, and each kind of error.

use std::path::Path;

use atlas_core::fuzz::mutations;

use crate::cli::{parse, Args, Command};

fn words(line: &str) -> Vec<String> {
    line.split(' ')
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn run(line: &str) -> Args {
    match parse(words(line)) {
        Ok(Command::Run(args)) => args,
        other => panic!("expected a run for `{line}`, got {other:?}"),
    }
}

fn error(line: &str) -> String {
    match parse(words(line)) {
        Err(error) => error.to_string(),
        Ok(command) => panic!("expected an error for `{line}`, got {command:?}"),
    }
}

#[test]
fn no_arguments_open_a_window_with_a_thousand_cubes() {
    let args = run("");
    assert_eq!((args.cubes, args.size), (1_000, (1280, 720)));
    assert_eq!((args.frames, args.capture), (None, None));
    assert!(args.threads >= 1);
}

#[test]
fn every_option_is_read() {
    let args = run("--cubes 50 --threads 3 --size 640x480 --frames 9 --capture a.png");
    assert_eq!((args.cubes, args.threads), (50, 3));
    assert_eq!((args.size, args.frames), ((640, 480), Some(9)));
    assert_eq!(args.capture.as_deref(), Some(Path::new("a.png")));
}

#[test]
fn help_is_not_a_run_and_hides_no_earlier_error() {
    assert_eq!(parse(words("--cubes 3 --help")).unwrap(), Command::Help);
    assert!(error("--bogus --help").contains("`--bogus`"));
}

#[test]
fn an_error_names_the_option_and_the_bad_text() {
    for (option, bad) in [
        ("--cubes", "ten"),
        ("--cubes", "0"),
        ("--cubes", "50001"),
        ("--threads", "0"),
        ("--frames", "-1"),
        ("--frames", "0"),
        ("--size", "640"),
        ("--size", "0x480"),
        ("--size", "1x2x3"),
    ] {
        let text = error(&format!("{option} {bad}"));
        assert!(
            text.contains(option) && text.contains(&format!("`{bad}`")),
            "{text}"
        );
    }
    for option in ["--cubes", "--threads", "--size", "--frames", "--capture"] {
        for line in [option.to_owned(), format!("{option} --help")] {
            let text = error(&line);
            assert!(
                text.contains("needs a value") && text.contains(option),
                "{text}"
            );
        }
    }
}

#[test]
fn a_picture_needs_to_know_after_how_many_frames() {
    assert!(error("--capture a.png").contains("--frames"));
}

#[test]
fn damaged_command_lines_never_panic() {
    let sample = "--cubes 100 --threads 2 --size 64x48 --frames 3 --capture out.png";
    let (mut good, mut bad) = (0_u32, 0_u32);
    for bytes in mutations(sample.as_bytes(), 5_000) {
        match parse(words(&String::from_utf8_lossy(&bytes))) {
            Ok(_) => good += 1,
            Err(_) => bad += 1,
        }
    }
    assert!(good > 0 && bad > 0, "good {good}, bad {bad}");
}
