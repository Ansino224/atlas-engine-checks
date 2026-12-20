//! The sample rows of the `COLL` domain: the code, a one-line title and the program that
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
    sample!("ATL-COLL-0001", "Two colliders with the same id", coll_0001),
    sample!(
        "ATL-COLL-0002",
        "A collider at a position that is not a number",
        coll_0002
    ),
    sample!(
        "ATL-COLL-0003",
        "A response matrix that names a layer nobody declared",
        coll_0003
    ),
    sample!(
        "ATL-COLL-0004",
        "A response entry with a response that does not exist",
        coll_0004
    ),
    sample!(
        "ATL-COLL-0005",
        "A collider turned by a matrix that stretches it",
        coll_0005
    ),
];
