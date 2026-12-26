//! The sample rows of the `NET` domain: the code, a one-line title and the program that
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
    sample!("ATL-NET-0001", "Bytes that are no datagram", net_0001),
    sample!(
        "ATL-NET-0006",
        "A loose message longer than its limit",
        net_0006
    ),
    sample!(
        "ATL-NET-0008",
        "Reliable messages nobody acknowledges",
        net_0008
    ),
    sample!("ATL-NET-0009", "The input of a tick given twice", net_0009),
];
