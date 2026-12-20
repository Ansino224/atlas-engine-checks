//! The sample rows of the `CLI` domain: the code, a one-line title and the program that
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
    sample!("ATL-CLI-0001", "A command that does not exist", cli_0001),
    sample!(
        "ATL-CLI-0002",
        "A check that found documents with errors",
        cli_0002
    ),
    sample!("ATL-CLI-0003", "A damaged action table", cli_0003),
    sample!(
        "ATL-CLI-0004",
        "A project template that does not exist",
        cli_0004
    ),
    sample!(
        "ATL-CLI-0005",
        "Feedback notes kept local without the GitHub CLI",
        cli_0005
    ),
    sample!(
        "ATL-CLI-0006",
        "A code to explain that is not an error code",
        cli_0006
    ),
];
