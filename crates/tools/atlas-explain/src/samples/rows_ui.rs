//! The sample rows of the `UI` domain: the code, a one-line title and the program that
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
    sample!("ATL-UI-0001", "A node kind that does not exist", ui_0001),
    sample!("ATL-UI-0003", "Two siblings with the same key", ui_0003),
    sample!(
        "ATL-UI-0004",
        "A layout style whose minimum is larger than its maximum",
        ui_0004
    ),
    sample!(
        "ATL-UI-0006",
        "Focusing a node that does not exist",
        ui_0006
    ),
    sample!(
        "ATL-UI-0007",
        "A command id that is not registered",
        ui_0007
    ),
    sample!(
        "ATL-UI-0011",
        "A layout document written by a newer version",
        ui_0011
    ),
    sample!(
        "ATL-UI-0012",
        "A layout document with a stack that has no panels",
        ui_0012
    ),
    sample!(
        "ATL-UI-0013",
        "A condition that stops after an operator",
        ui_0013
    ),
    sample!(
        "ATL-UI-0014",
        "A key chord with an unknown modifier",
        ui_0014
    ),
    sample!(
        "ATL-UI-0015",
        "A shortcut table row without an arrow",
        ui_0015
    ),
];
