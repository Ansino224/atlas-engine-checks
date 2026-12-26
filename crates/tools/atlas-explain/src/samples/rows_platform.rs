//! The sample rows of the `PLATFORM` domain: the code, a one-line title and the program that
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
        "ATL-PLATFORM-0005",
        "A dialog while another is open",
        platform_0005
    ),
    sample!(
        "ATL-PLATFORM-0006",
        "A dialog in a build without dialogs",
        platform_0006
    ),
    sample!(
        "ATL-PLATFORM-0007",
        "Showing a path that holds a quote",
        platform_0007
    ),
];
