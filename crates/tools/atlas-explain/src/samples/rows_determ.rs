//! The sample rows of the `DETERM` domain: the code, a one-line title and the program that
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
    sample!(
        "ATL-DETERM-0001",
        "A file that is not a golden",
        determ_0001
    ),
    sample!(
        "ATL-DETERM-0003",
        "Checking a golden file that does not exist",
        determ_0003
    ),
];
