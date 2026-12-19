//! The sample rows of the `WIRE` domain: the code, a one-line title and the program that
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
    sample!("ATL-WIRE-0001", "A message cut short", wire_0001),
    sample!("ATL-WIRE-0002", "A tag no version knows", wire_0002),
    sample!(
        "ATL-WIRE-0003",
        "A number written longer than necessary",
        wire_0003
    ),
    sample!("ATL-WIRE-0004", "Bytes left after the message", wire_0004),
    sample!(
        "ATL-WIRE-0005",
        "A message bigger than the limit",
        wire_0005
    ),
    sample!("ATL-WIRE-0006", "Text that is not valid UTF-8", wire_0006),
    sample!(
        "ATL-WIRE-0007",
        "More bits than a number can be quantized into",
        wire_0007
    ),
    sample!(
        "ATL-WIRE-0008",
        "A snapshot that contradicts itself",
        wire_0008
    ),
    sample!(
        "ATL-WIRE-0009",
        "A snapshot made with a different set of types",
        wire_0009
    ),
    sample!(
        "ATL-WIRE-0010",
        "A delta applied to the wrong base",
        wire_0010
    ),
];
