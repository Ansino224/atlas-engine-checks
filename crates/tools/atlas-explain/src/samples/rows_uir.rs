//! The sample rows of the `UIR` domain: the code, a one-line title and the program that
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
        "ATL-UIR-0001",
        "An interface element of a kind that does not exist",
        uir_0001
    ),
    sample!(
        "ATL-UIR-0002",
        "A label bound to a resource no one registered",
        uir_0002
    ),
    sample!(
        "ATL-UIR-0003",
        "Two interface documents with one name",
        uir_0003
    ),
];
