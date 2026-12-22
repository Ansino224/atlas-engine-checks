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
    sample!(
        "ATL-SHADER-0005",
        "The budget of a material type is under what one variant needs",
        shader_0005
    ),
    sample!(
        "ATL-SHADER-0006",
        "A pinned option of a material type does not fit its budget",
        shader_0006
    ),
    sample!(
        "ATL-SHADER-0007",
        "A device refused the pipelines of a material type",
        shader_0007
    ),
    sample!(
        "ATL-SHADER-0012",
        "A material turns on a feature the project leaves out",
        shader_0012
    ),
    sample!(
        "ATL-SHADER-0017",
        "The shaders of a project are not the accepted ones",
        shader_0017
    ),
];
