//! The sample rows of the `PHYS` domain: the code, a one-line title and the program that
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
        "ATL-PHYS-0001",
        "Reading a body after removing it",
        phys_0001
    ),
    sample!(
        "ATL-PHYS-0002",
        "A sphere with a negative radius",
        phys_0002
    ),
    sample!(
        "ATL-PHYS-0004",
        "Restoring a state another backend saved",
        phys_0004
    ),
    sample!(
        "ATL-PHYS-0005",
        "A motor for a joint that does not exist",
        phys_0005
    ),
    sample!(
        "ATL-PHYS-0015",
        "A physics material with a restitution above 1",
        phys_0015
    ),
    sample!(
        "ATL-PHYS-0019",
        "Reading a saved physics state whose bytes changed",
        phys_0019
    ),
];
