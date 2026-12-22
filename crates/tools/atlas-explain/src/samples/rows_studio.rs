//! The sample rows of the `STUDIO` domain: the code, a one-line title and the program that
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
        "ATL-STUDIO-0001",
        "Undo while the project runs",
        studio_0001
    ),
    sample!(
        "ATL-STUDIO-0002",
        "A journal record replayed on another text",
        studio_0002
    ),
    sample!(
        "ATL-STUDIO-0003",
        "Restoring a version over unsaved changes",
        studio_0003
    ),
    sample!(
        "ATL-STUDIO-0004",
        "Restoring a version the project does not have",
        studio_0004
    ),
    sample!(
        "ATL-STUDIO-0005",
        "A Gate A stage whose hash differs",
        studio_0005
    ),
    sample!(
        "ATL-STUDIO-0006",
        "A Mesh component with no project folder open",
        studio_0006
    ),
    sample!(
        "ATL-STUDIO-0007",
        "A Mesh path that names a picture",
        studio_0007
    ),
    sample!(
        "ATL-STUDIO-0010",
        "Pasting a scene document as component values",
        studio_0010
    ),
    sample!(
        "ATL-STUDIO-0011",
        "Pasting values of a Tag onto a Health",
        studio_0011
    ),
    sample!(
        "ATL-STUDIO-0012",
        "A field outside the range its component declares",
        studio_0012
    ),
    sample!(
        "ATL-STUDIO-0014",
        "A rename the Files panel refuses",
        studio_0014
    ),
    sample!(
        "ATL-STUDIO-0017",
        "An installed Hub whose install records no engine",
        studio_0017
    ),
    sample!(
        "ATL-STUDIO-0018",
        "A double-click on an Atlas file that is not there",
        studio_0018
    ),
    sample!(
        "ATL-STUDIO-0019",
        "A drop between two rows of a list sorted by name",
        studio_0019
    ),
    sample!(
        "ATL-STUDIO-0020",
        "A link to a script line with a code editor that is not installed",
        studio_0020
    ),
];
