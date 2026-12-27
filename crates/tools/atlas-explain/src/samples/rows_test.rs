//! The sample rows of the `TEST` domain: the code, a one-line title and the program that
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
        "ATL-TEST-0001",
        "A scenario with a wait of no ticks",
        test_0001
    ),
    sample!(
        "ATL-TEST-0002",
        "A check of a place the entity is not at",
        test_0002
    ),
    sample!(
        "ATL-TEST-0003",
        "A query of an entity the scene does not have",
        test_0003
    ),
    sample!(
        "ATL-TEST-0004",
        "A golden replay of a scene that changed",
        test_0004
    ),
    sample!(
        "ATL-TEST-0005",
        "A golden replay that was never recorded",
        test_0005
    ),
    sample!(
        "ATL-TEST-0006",
        "A scenario that asks for a rate no run has",
        test_0006
    ),
    sample!(
        "ATL-TEST-0008",
        "A golden replay recorded with other checkpoints",
        test_0008
    ),
    sample!(
        "ATL-TEST-0009",
        "A picture that is not like its reference",
        test_0009
    ),
    sample!(
        "ATL-TEST-0010",
        "A picture that was never recorded",
        test_0010
    ),
    sample!(
        "ATL-TEST-0011",
        "A picture on a machine with no adapter",
        test_0011
    ),
    sample!(
        "ATL-TEST-0012",
        "A picture recorded without a reason",
        test_0012
    ),
];
