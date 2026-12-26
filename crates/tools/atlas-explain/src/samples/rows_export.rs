//! The sample rows of the `EXPORT` domain: the code, a one-line title and the program that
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
        "ATL-EXPORT-0001",
        "An export preset for the web",
        export_0001
    ),
    sample!(
        "ATL-EXPORT-0003",
        "atlas export without an output folder",
        export_0003
    ),
    sample!(
        "ATL-EXPORT-0004",
        "An export into a folder with other files",
        export_0004
    ),
    sample!(
        "ATL-EXPORT-0007",
        "An export of a project whose scene does not parse",
        export_0007
    ),
    sample!(
        "ATL-EXPORT-0009",
        "No user folder for the build cache",
        export_0009
    ),
    sample!(
        "ATL-EXPORT-0010",
        "An animation in a scene of the export",
        export_0010
    ),
    sample!(
        "ATL-EXPORT-0011",
        "atlas export --strict with an animation in the scene",
        export_0011
    ),
    sample!(
        "ATL-EXPORT-0013",
        "An export with a runner that is no Windows executable",
        export_0013
    ),
    sample!(
        "ATL-EXPORT-0014",
        "An export whose icon is not a picture",
        export_0014
    ),
    sample!(
        "ATL-EXPORT-0015",
        "A preset that signs without a signing command",
        export_0015
    ),
    sample!(
        "ATL-EXPORT-0016",
        "A signing command without the place of the file",
        export_0016
    ),
];
