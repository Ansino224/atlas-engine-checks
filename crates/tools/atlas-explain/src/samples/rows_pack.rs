//! The sample rows of the `PACK` domain: the code, a one-line title and the program that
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
    sample!("ATL-PACK-0001", "A text file read as a pack", pack_0001),
    sample!(
        "ATL-PACK-0002",
        "A pack whose copy stopped early",
        pack_0002
    ),
    sample!(
        "ATL-PACK-0003",
        "A pack entry changed after the export",
        pack_0003
    ),
    sample!(
        "ATL-PACK-0004",
        "A pack whose entry scene is not in it",
        pack_0004
    ),
    sample!(
        "ATL-PACK-0005",
        "A pack that needs a feature the runtime lacks",
        pack_0005
    ),
    sample!("ATL-PACK-0006", "The same path added twice", pack_0006),
    sample!(
        "ATL-PACK-0007",
        "A scene names a sound that is not in the project",
        pack_0007
    ),
    sample!(
        "ATL-PACK-0008",
        "Cooking before the project was built",
        pack_0008
    ),
    sample!(
        "ATL-PACK-0009",
        "A build manifest line without its hash",
        pack_0009
    ),
    sample!(
        "ATL-PACK-0010",
        "A pack cooked for another tick rate",
        pack_0010
    ),
    sample!(
        "ATL-PACK-0011",
        "A game started without a user data folder",
        pack_0011
    ),
    sample!("ATL-PACK-0012", "A clip that is not in the pack", pack_0012),
    sample!("ATL-PACK-0013", "A model product that was cut", pack_0013),
    sample!(
        "ATL-PACK-0014",
        "A sound whose name code built that the pack lacks",
        pack_0014
    ),
];
