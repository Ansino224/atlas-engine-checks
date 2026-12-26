//! Tests of the `--colour` option, of the automatic choice and of the one place that reads the
//! process environment.

use std::path::PathBuf;

use atlas_core::{strip_sgr, ColourMode, Environment};
use proptest::prelude::*;

use crate::testutil::Scratch;
use crate::{execute, execute_in, parse_args, Command};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// The command line with `--colour <value>` in front.
fn with_colour(value: &str, command: &[&str]) -> Vec<String> {
    let mut out = vec!["--colour".to_owned(), value.to_owned()];
    out.extend(command.iter().map(|s| (*s).to_owned()));
    out
}

/// An interactive terminal that wants colour.
fn terminal() -> Environment {
    Environment::from_lookup(true, |name| {
        (name == "TERM").then(|| "xterm-256color".to_owned())
    })
}

/// A project with one document that does not parse, so `check` prints an error line.
fn broken_project() -> Scratch {
    let dir = Scratch::new();
    assert_eq!(execute(&args(&["new", "game"]), dir.path()).code, 0);
    dir.write("game/scenes/broken.atl", "this is not atl\n");
    dir
}

#[test]
fn colour_never_output_is_byte_identical_to_today() {
    let cases: [&[&str]; 4] = [
        &["check", "game"],
        &["build", "game"],
        &["check", "missing"],
        &["frobnicate"],
    ];
    for case in cases {
        // A run that writes must start from the same project twice; a missing folder names a
        // machine path, so it is compared inside one scratch folder.
        let today = broken_project();
        let never = if case.get(1) == Some(&"missing") {
            None
        } else {
            Some(broken_project())
        };
        let plain = execute(&args(case), today.path());
        let off = match &never {
            Some(second) => execute_in(&with_colour("never", case), second.path(), &terminal()),
            None => execute_in(&with_colour("never", case), today.path(), &terminal()),
        };
        assert_eq!(off, plain, "{case:?}");
        if case[0] == "check" && case[1] == "game" {
            assert!(
                plain.stdout.iter().any(|l| l.starts_with("error: ")),
                "the case must print an error line to mean anything"
            );
        }
    }
    let usage = execute_in(
        &with_colour("never", &["frobnicate"]),
        std::env::temp_dir().as_path(),
        &terminal(),
    );
    assert_eq!(
        usage.stderr,
        vec!["error: ATL-CLI-0001: Usage: `frobnicate` is not a command".to_owned()]
    );
}

#[test]
fn colour_always_adds_sgr_and_stripping_gives_the_same_text() {
    let cases: [&[&str]; 2] = [&["check", "game"], &["frobnicate"]];
    for case in cases {
        let plain_dir = broken_project();
        let always_dir = broken_project();
        let plain = execute_in(&with_colour("never", case), plain_dir.path(), &terminal());
        let always = execute_in(
            &with_colour("always", case),
            always_dir.path(),
            &Environment::default(),
        );
        assert_eq!(always.code, plain.code, "{case:?}");
        assert!(
            always
                .stdout
                .iter()
                .chain(&always.stderr)
                .any(|l| l.contains('\u{1b}')),
            "{case:?} must carry SGR with `always`"
        );
        let stripped_out: Vec<String> = always.stdout.iter().map(|l| strip_sgr(l)).collect();
        let stripped_err: Vec<String> = always.stderr.iter().map(|l| strip_sgr(l)).collect();
        assert_eq!(stripped_out, plain.stdout, "{case:?}");
        assert_eq!(stripped_err, plain.stderr, "{case:?}");
    }
}

#[test]
fn colour_auto_is_plain_when_output_is_redirected() {
    let redirected = Environment::from_lookup(false, |name| {
        (name == "TERM").then(|| "xterm-256color".to_owned())
    });
    assert!(!ColourMode::Auto.resolve(&redirected));
    let file_dir = broken_project();
    let out = execute_in(&args(&["check", "game"]), file_dir.path(), &redirected);
    assert!(
        out.stdout
            .iter()
            .chain(&out.stderr)
            .all(|l| !l.contains('\u{1b}')),
        "redirected output must hold no escape byte"
    );
    let tty_dir = broken_project();
    let tty = execute_in(&args(&["check", "game"]), tty_dir.path(), &terminal());
    assert!(
        tty.stdout.iter().any(|l| l.contains('\u{1b}')),
        "a terminal gets colour under auto"
    );
}

#[test]
fn colour_option_rejects_unknown_values_with_a_usage_error() {
    let dir = Scratch::new();
    for bad in [
        &["--colour", "sometimes", "check"][..],
        &["--colour"],
        &["check", "--colour"],
        &["--colour", "auto", "--colour", "never", "check"],
        &["--colour=always", "check"],
        &["--colour", "Always", "check"],
    ] {
        let out = execute(&args(bad), dir.path());
        assert_eq!(out.code, 2, "{bad:?}");
        assert!(
            out.stderr[0].starts_with("error: ATL-CLI-0001"),
            "{bad:?}: {:?}",
            out.stderr
        );
    }
}

#[test]
fn the_process_environment_is_read_in_one_place_only() {
    // One reader per concern, each reading once: the colour variables, the user folders of
    // the build cache (`atlas export`, `atlas clean`), the folders no shipped executable names,
    // and the folders of `atlas install`. Commands take the values, never the process.
    const READERS: [(&str, &str); 5] = [
        ("colour.rs", "pub fn process_environment"),
        ("cache_place.rs", "pub fn process_cache_base"),
        ("export.rs", "pub fn process_sign_command"),
        ("shipped.rs", "pub fn process_places"),
        ("install_commands.rs", "pub fn process_install_variables"),
    ];
    let src = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    let needle = concat!("env::", "var");
    let mut inside = [0_u32; READERS.len()];
    let mut outside = Vec::new();
    for entry in std::fs::read_dir(src).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") || name.ends_with("_tests.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let mut in_function = None;
        for (number, line) in text.lines().enumerate() {
            if let Some(reader) = READERS
                .iter()
                .position(|(file, start)| *file == name && line.starts_with(start))
            {
                in_function = Some(reader);
            } else if in_function.is_some() && line == "}" {
                in_function = None;
            }
            if line.contains(needle) {
                match in_function {
                    Some(reader) => inside[reader] += 1,
                    None => outside.push(format!("{name}:{}", number + 1)),
                }
            }
        }
    }
    assert_eq!(
        inside,
        [1, 1, 1, 1, 1],
        "one read in each reader: {READERS:?}"
    );
    assert!(outside.is_empty(), "environment read outside: {outside:?}");
}

const COMMANDS: &[&[&str]] = &[
    &["check"],
    &["check", "game"],
    &["build", "game"],
    &["new", "game"],
    &["help"],
    &["test", "--determinism"],
    &["test", "--determinism", "--filter", "a", "--threads", "1,2"],
    &["mcp", "serve", "--project", "game"],
    &[
        "mcp",
        "serve",
        "--project",
        "game",
        "--allow",
        "run,dangerous",
    ],
    &["mcp", "serve", "--docs", "docs"],
];

proptest! {
    /// A `--colour` value anywhere in the line is read before the command, so the command parses
    /// as it does without it.
    #[test]
    fn any_colour_value_and_any_command_parse_back(
        value in prop::sample::select(vec!["auto", "always", "never"]),
        command in 0..COMMANDS.len(),
        position in 0_usize..6,
    ) {
        let plain = args(COMMANDS[command]);
        prop_assert!(parse_args(&plain).is_ok());
        let mut with = plain.clone();
        let at = position.min(with.len());
        with.splice(at..at, ["--colour".to_owned(), value.to_owned()]);
        prop_assert_eq!(parse_args(&with).ok(), parse_args(&plain).ok());
    }
}

#[test]
fn the_default_colour_option_is_auto_and_the_command_is_unchanged() {
    assert_eq!(
        parse_args(&args(&["check", "--colour", "auto"])).unwrap(),
        Command::Run {
            mode: crate::Mode::Check,
            folder: PathBuf::from(".")
        }
    );
}
