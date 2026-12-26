//! The sample rows of the `MATERIAL` domain: the code, a one-line title and the program that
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
        "ATL-MATERIAL-0001",
        "A material sets a parameter its type does not declare",
        material_0001
    ),
    sample!(
        "ATL-MATERIAL-0002",
        "The template of a material type is a path, not a module",
        material_0002
    ),
    sample!(
        "ATL-MATERIAL-0003",
        "A material sets a roughness above its range",
        material_0003
    ),
];
