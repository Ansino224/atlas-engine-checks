//! The sample rows of the `TEXT` domain: the code, a one-line title and the program that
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
    sample!("ATL-TEXT-0001", "Bytes that are not a font", text_0001),
    sample!(
        "ATL-TEXT-0002",
        "A font file above the size limit",
        text_0002
    ),
    sample!(
        "ATL-TEXT-0003",
        "A manifest entry with no licence",
        text_0003
    ),
    sample!("ATL-TEXT-0009", "A manifest with a damaged line", text_0009),
    sample!("ATL-TEXT-0010", "A font size of zero", text_0010),
];
