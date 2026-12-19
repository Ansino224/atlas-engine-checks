//! The sample rows of the `SHADER` domain: the code, a one-line title and the program that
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
        "ATL-SHADER-0001",
        "A shader imports a module the library does not have",
        shader_0001
    ),
    sample!(
        "ATL-SHADER-0002",
        "A shader calls a function that does not exist",
        shader_0002
    ),
    sample!(
        "ATL-SHADER-0003",
        "A shader reads a texture its pass does not set",
        shader_0003
    ),
    sample!(
        "ATL-SHADER-0004",
        "A parameter block has a padding member of its own",
        shader_0004
    ),
];
