//! The sample rows of the `CFG` domain: the code, a one-line title and the program that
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
    sample!("ATL-CFG-0001", "A key nobody declared", cfg_0001),
    sample!("ATL-CFG-0002", "A value of the wrong type", cfg_0002),
    sample!(
        "ATL-CFG-0003",
        "A number outside the declared range",
        cfg_0003
    ),
    sample!(
        "ATL-CFG-0004",
        "A text that is not one of the choices",
        cfg_0004
    ),
    sample!(
        "ATL-CFG-0005",
        "The same parameter declared twice",
        cfg_0005
    ),
    sample!(
        "ATL-CFG-0006",
        "A command-line value that cannot be read as its type",
        cfg_0006
    ),
    sample!(
        "ATL-CFG-0007",
        "A security parameter offered by a package",
        cfg_0007
    ),
    sample!(
        "ATL-CFG-0008",
        "A default that breaks its own range",
        cfg_0008
    ),
    sample!(
        "ATL-CFG-0010",
        "A tag with characters that are not allowed",
        cfg_0010
    ),
    sample!(
        "ATL-CFG-0011",
        "A value for a read-only parameter",
        cfg_0011
    ),
    sample!(
        "ATL-CFG-0012",
        "An end user's file setting a simulation parameter in a protected build",
        cfg_0012
    ),
];
