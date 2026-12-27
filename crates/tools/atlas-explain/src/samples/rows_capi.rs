//! The sample rows of the `CAPI` domain: the code, a one-line title and the program that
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
        "ATL-CAPI-0001",
        "A module built for another version of the interface",
        capi_0001
    ),
    sample!(
        "ATL-CAPI-0002",
        "Another document in place of the description of a module",
        capi_0002
    ),
    sample!(
        "ATL-CAPI-0003",
        "A library that no longer has the script",
        capi_0003
    ),
    sample!(
        "ATL-CAPI-0004",
        "A script that asks for a number its component does not have",
        capi_0004
    ),
    sample!(
        "ATL-CAPI-0005",
        "A script that writes a component it only reads",
        capi_0005
    ),
    sample!(
        "ATL-CAPI-0006",
        "A whole number where a call takes a real one",
        capi_0006
    ),
    sample!(
        "ATL-CAPI-0009",
        "A script for several threads that sets a game value",
        capi_0009
    ),
    sample!(
        "ATL-CAPI-0010",
        "A script that fails with its own words",
        capi_0010
    ),
    sample!(
        "ATL-CAPI-0011",
        "A module that names a row it did not get",
        capi_0011
    ),
    sample!(
        "ATL-CAPI-0014",
        "A call this engine does not have",
        capi_0014
    ),
    sample!(
        "ATL-CAPI-0015",
        "A component that a script declares twice",
        capi_0015
    ),
];
