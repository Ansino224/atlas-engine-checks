//! The sample rows of the `IMAGE` domain: the code, a one-line title and the program that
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
        "ATL-IMAGE-0001",
        "Pixel data that does not match the size",
        image_0001
    ),
    sample!("ATL-IMAGE-0002", "Bytes that are not a PNG", image_0002),
    sample!(
        "ATL-IMAGE-0003",
        "Comparing two images of different size",
        image_0003
    ),
    sample!(
        "ATL-IMAGE-0004",
        "A reference image that does not exist",
        image_0004
    ),
    sample!(
        "ATL-IMAGE-0006",
        "A compressed stream that is cut short",
        image_0006
    ),
    sample!("ATL-IMAGE-0007", "A JPEG cut short", image_0007),
];
