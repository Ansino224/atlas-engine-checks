//! The sample rows of the `HIST` domain: the code, a one-line title and the program that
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
        "ATL-HIST-0001",
        "Asking the store for an object it never stored",
        hist_0001
    ),
    sample!(
        "ATL-HIST-0002",
        "An object whose bytes were changed after it was stored",
        hist_0002
    ),
    sample!(
        "ATL-HIST-0003",
        "A path that escapes the project",
        hist_0003
    ),
    sample!(
        "ATL-HIST-0004",
        "An object bigger than the store accepts",
        hist_0004
    ),
    sample!(
        "ATL-HIST-0005",
        "A tree record that cannot be read",
        hist_0005
    ),
    sample!(
        "ATL-HIST-0007",
        "Restoring a file the version does not have",
        hist_0007
    ),
];
