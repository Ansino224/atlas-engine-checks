//! The sample rows of the `CMD` domain: the code, a one-line title and the program that
//! provokes it. One file per error domain, rows in code order, so packages adding codes of
//! different domains add rows in different files. The `sample!` macro is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the rows name every program of the domain and a list of names would hide them"
    )
)]
use super::*;

pub(super) const ROWS: &[Sample] = &[
    sample!("ATL-CMD-0001", "A command id nobody registered", cmd_0001),
    sample!("ATL-CMD-0002", "Two commands with the same id", cmd_0002),
    sample!(
        "ATL-CMD-0003",
        "A command whose example does not match its schema",
        cmd_0003
    ),
    sample!("ATL-CMD-0004", "Arguments of the wrong type", cmd_0004),
    sample!("ATL-CMD-0005", "An edit without the edit grant", cmd_0005),
    sample!(
        "ATL-CMD-0006",
        "A dangerous command without approval",
        cmd_0006
    ),
    sample!(
        "ATL-CMD-0007",
        "An editor command in a headless host",
        cmd_0007
    ),
    sample!(
        "ATL-CMD-0010",
        "An atomic batch with a failing step",
        cmd_0010
    ),
    sample!(
        "ATL-CMD-0011",
        "Undoing a step that is not the latest",
        cmd_0011
    ),
    sample!("ATL-CMD-0012", "An actor id with a space", cmd_0012),
    sample!(
        "ATL-CMD-0015",
        "A mistyped command id in the console",
        cmd_0015
    ),
    sample!(
        "ATL-CMD-0016",
        "A console word that does not fit its field",
        cmd_0016
    ),
    sample!(
        "ATL-CMD-0017",
        "A console line with an open quote",
        cmd_0017
    ),
];
