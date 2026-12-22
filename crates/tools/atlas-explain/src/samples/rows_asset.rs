//! The sample rows of the `ASSET` domain: the code, a one-line title and the program that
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
        "ATL-ASSET-0001",
        "Two documents that declare the same asset id",
        asset_0001
    ),
    sample!(
        "ATL-ASSET-0002",
        "Looking up an asset id no document declares",
        asset_0002
    ),
    sample!(
        "ATL-ASSET-0003",
        "A project path that climbs out of the project",
        asset_0003
    ),
    sample!(
        "ATL-ASSET-0005",
        "A project file that is not valid text",
        asset_0005
    ),
    sample!(
        "ATL-ASSET-0006",
        "A project with more files than the scan allows",
        asset_0006
    ),
    sample!(
        "ATL-ASSET-0007",
        "A document bigger than the file limit",
        asset_0007
    ),
    sample!(
        "ATL-ASSET-0008",
        "A material that refers to a texture no document declares",
        asset_0008
    ),
    sample!(
        "ATL-ASSET-0009",
        "A scene that refers to a file the project does not have",
        asset_0009
    ),
    sample!(
        "ATL-ASSET-0010",
        "A screen reloaded with an element kind the interface does not have",
        asset_0010
    ),
];
