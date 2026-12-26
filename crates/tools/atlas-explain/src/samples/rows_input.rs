//! The sample rows of the `INPUT` domain: the code, a one-line title and the program that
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
        "ATL-INPUT-0001",
        "Two contexts with the same name",
        input_0001
    ),
    sample!(
        "ATL-INPUT-0002",
        "Activating a context that was never defined",
        input_0002
    ),
    sample!(
        "ATL-INPUT-0003",
        "Remapping an action the context does not define",
        input_0003
    ),
    sample!("ATL-INPUT-0004", "A key name in small letters", input_0004),
    sample!(
        "ATL-INPUT-0005",
        "A vector of an action no context defines",
        input_0005
    ),
];
