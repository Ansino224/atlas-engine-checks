//! The sample rows of the `SAVE` domain: the code, a one-line title and the program that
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
    sample!("ATL-SAVE-0001", "A text file read as a save", save_0001),
    sample!(
        "ATL-SAVE-0002",
        "A save whose copy stopped early",
        save_0002
    ),
    sample!(
        "ATL-SAVE-0003",
        "A save changed after it was written",
        save_0003
    ),
    sample!("ATL-SAVE-0004", "A save of a later build", save_0004),
    sample!(
        "ATL-SAVE-0005",
        "A save above the game's ceiling",
        save_0005
    ),
    sample!(
        "ATL-SAVE-0006",
        "A slot name with capitals and a space",
        save_0006
    ),
    sample!("ATL-SAVE-0007", "Loading a slot nobody saved to", save_0007),
    sample!(
        "ATL-SAVE-0009",
        "A save of another game in this game's slot",
        save_0009
    ),
    sample!(
        "ATL-SAVE-0010",
        "A world section that is not a world",
        save_0010
    ),
    sample!(
        "ATL-SAVE-0018",
        "A save with a section for each of 300 things",
        save_0018
    ),
];
