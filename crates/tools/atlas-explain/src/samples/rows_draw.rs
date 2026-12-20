//! The sample rows of the `DRAW` domain: the code, a one-line title and the program that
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
        "ATL-DRAW-0001",
        "A Mesh component read with no project folder",
        draw_0001
    ),
    sample!(
        "ATL-DRAW-0002",
        "A Mesh path that names a picture",
        draw_0002
    ),
    sample!(
        "ATL-DRAW-0003",
        "An Environment with an unknown tone curve",
        draw_0003
    ),
    sample!(
        "ATL-DRAW-0004",
        "A spot Light whose outer angle is smaller than its inner one",
        draw_0004
    ),
];
