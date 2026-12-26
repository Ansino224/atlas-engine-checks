//! Tests of `atlas explain <code>` that need no `atlas-explain` program; the ones that run it
//! live in atlas-explain (`tests/explain_command.rs`), the crate that builds it.

use std::path::{Path, PathBuf};

use crate::explain::{explain_with, tool_beside};
use crate::{parse_args, Command};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn usage_code(items: &[&str]) -> String {
    parse_args(&args(items)).unwrap_err().code().to_string()
}

#[test]
fn explain_takes_exactly_one_code() {
    assert_eq!(
        parse_args(&args(&["explain", "ATL-CLI-0001"])).unwrap(),
        Command::Explain {
            code: "ATL-CLI-0001".to_owned()
        }
    );
    assert_eq!(usage_code(&["explain"]), "ATL-CLI-0001");
    assert_eq!(
        usage_code(&["explain", "ATL-CLI-0001", "ATL-CLI-0002"]),
        "ATL-CLI-0001"
    );
}

#[test]
fn a_malformed_code_is_refused_before_the_tool_runs() {
    // The tool does not exist: a run of it would give ATL-CLI-0007, not the unknown code.
    let nowhere = Path::new("no-such-folder").join("atlas-explain");
    for bad in ["frobnicate", "ATL-CLI", "atl-cli-0001", "ATL-CLI-00001"] {
        let outcome = explain_with(&args(&["explain", bad]), &nowhere);
        assert_eq!(outcome.code, 2, "{bad}: {outcome:?}");
        assert!(
            outcome.stderr.iter().any(|l| l.contains("ATL-CLI-0006")),
            "{bad}: {outcome:?}"
        );
    }
}

#[test]
fn a_missing_tool_is_a_coded_error() {
    let nowhere = Path::new("no-such-folder").join("atlas-explain");
    let outcome = explain_with(&args(&["explain", "ATL-CLI-0001"]), &nowhere);
    assert_eq!(outcome.code, 2, "{outcome:?}");
    assert!(outcome.stdout.is_empty(), "{outcome:?}");
    assert!(
        outcome.stderr.iter().any(|l| l.contains("ATL-CLI-0007")),
        "{outcome:?}"
    );
}

#[test]
fn the_tool_sits_beside_atlas() {
    let exe = PathBuf::from("engine").join(format!("atlas{}", std::env::consts::EXE_SUFFIX));
    assert_eq!(
        tool_beside(&exe),
        PathBuf::from("engine").join(format!("atlas-explain{}", std::env::consts::EXE_SUFFIX))
    );
}
