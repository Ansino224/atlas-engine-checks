//! The sample rows of the `NAV` domain: the code, a one-line title and the program that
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
        "ATL-NAV-0001",
        "A grid with fewer costs than cells",
        nav_0001
    ),
    sample!(
        "ATL-NAV-0002",
        "A path query from outside the grid",
        nav_0002
    ),
    sample!(
        "ATL-NAV-0003",
        "Resuming a search the scratch no longer holds",
        nav_0003
    ),
    sample!(
        "ATL-NAV-0004",
        "Baking again a grid built from costs",
        nav_0004
    ),
];
