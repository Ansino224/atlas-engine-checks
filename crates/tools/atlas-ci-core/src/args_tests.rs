use std::path::PathBuf;

use crate::args::{parse, Parsed};
use crate::test_support::words;

#[test]
fn a_command_alone() {
    assert_eq!(
        parse(&words("size")),
        Ok(Parsed::Run {
            command: "size".into(),
            root: None,
            rest: vec![]
        })
    );
}

#[test]
fn root_with_a_separate_value() {
    assert_eq!(
        parse(&words("--root /repo size")),
        Ok(Parsed::Run {
            command: "size".into(),
            root: Some(PathBuf::from("/repo")),
            rest: vec![]
        })
    );
}

#[test]
fn root_with_an_equals_sign_after_the_command() {
    assert_eq!(
        parse(&words("size --root=/repo")),
        Ok(Parsed::Run {
            command: "size".into(),
            root: Some(PathBuf::from("/repo")),
            rest: vec![]
        })
    );
}

#[test]
fn root_without_a_value_is_an_error() {
    assert!(parse(&words("size --root")).is_err());
    assert!(parse(&words("size --root=")).is_err());
}

#[test]
fn other_arguments_go_to_the_command_in_order() {
    assert_eq!(
        parse(&words("docs --strict extra -v")),
        Ok(Parsed::Run {
            command: "docs".into(),
            root: None,
            rest: words("--strict extra -v")
        })
    );
}

#[test]
fn help_wins_over_everything() {
    assert_eq!(parse(&words("size --help")), Ok(Parsed::Help));
    assert_eq!(parse(&words("-h")), Ok(Parsed::Help));
}

#[test]
fn no_command_is_an_error() {
    assert!(parse(&[]).is_err());
    assert!(parse(&words("--root /repo")).is_err());
}

#[test]
fn a_dash_argument_before_the_command_is_not_the_command() {
    assert_eq!(
        parse(&words("--flag size")),
        Ok(Parsed::Run {
            command: "size".into(),
            root: None,
            rest: words("--flag")
        })
    );
}

#[test]
fn everything_after_a_double_dash_belongs_to_the_command() {
    assert_eq!(
        parse(&words("locked -- cargo run --help --root x")),
        Ok(Parsed::Run {
            command: "locked".into(),
            root: None,
            rest: words("-- cargo run --help --root x")
        })
    );
}

#[test]
fn options_before_the_double_dash_still_count() {
    assert_eq!(
        parse(&words("locked --root /repo -- cargo")),
        Ok(Parsed::Run {
            command: "locked".into(),
            root: Some(PathBuf::from("/repo")),
            rest: words("-- cargo")
        })
    );
}
