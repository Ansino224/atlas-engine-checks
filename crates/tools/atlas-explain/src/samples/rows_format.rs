//! The sample rows of the `FORMAT` domain: the code, a one-line title and the program that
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
    sample!("ATL-FORMAT-0001", "A field name with no colon", format_0001),
    sample!(
        "ATL-FORMAT-0002",
        "A document nested deeper than the limit",
        format_0002
    ),
    sample!("ATL-FORMAT-0003", "A file with no header line", format_0003),
    sample!(
        "ATL-FORMAT-0004",
        "A field written twice in one struct",
        format_0004
    ),
    sample!(
        "ATL-FORMAT-0005",
        "A document written for another type",
        format_0005
    ),
    sample!(
        "ATL-FORMAT-0006",
        "A number that is not a number",
        format_0006
    ),
    sample!(
        "ATL-FORMAT-0007",
        "A file from a newer version of the engine",
        format_0007
    ),
    sample!(
        "ATL-FORMAT-0008",
        "A document type name that cannot be written",
        format_0008
    ),
    sample!(
        "ATL-FORMAT-0009",
        "A document of another type read as parameters",
        format_0009
    ),
    sample!(
        "ATL-FORMAT-0010",
        "Documents that extend each other in a circle",
        format_0010
    ),
    sample!(
        "ATL-FORMAT-0011",
        "A path that climbs out of the project",
        format_0011
    ),
    sample!(
        "ATL-FORMAT-0012",
        "An edit that removes a field that is not there",
        format_0012
    ),
    sample!(
        "ATL-FORMAT-0013",
        "A document that extends one of another type",
        format_0013
    ),
    sample!(
        "ATL-FORMAT-0014",
        "A document that extends a file that is missing",
        format_0014
    ),
    sample!(
        "ATL-FORMAT-0015",
        "A document with no migration to the current version",
        format_0015
    ),
    sample!(
        "ATL-FORMAT-0016",
        "Two migrations from the same version",
        format_0016
    ),
    sample!(
        "ATL-FORMAT-0018",
        "An identifier with no underscore",
        format_0018
    ),
    sample!(
        "ATL-FORMAT-0019",
        "Two elements with the same identifier",
        format_0019
    ),
    sample!(
        "ATL-FORMAT-0020",
        "A reference to an identifier nothing has",
        format_0020
    ),
    sample!(
        "ATL-FORMAT-0021",
        "A `use` that gives a value to a field the fragment does not have",
        format_0021
    ),
];
