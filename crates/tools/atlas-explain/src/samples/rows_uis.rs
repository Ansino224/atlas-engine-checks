//! The sample rows of the `UIS` domain: the code, a one-line title and the program that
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
    sample!("ATL-UIS-0001", "A document of another type", uis_0001),
    sample!(
        "ATL-UIS-0002",
        "A theme version this build does not read",
        uis_0002
    ),
    sample!(
        "ATL-UIS-0003",
        "A theme whose content is not a struct",
        uis_0003
    ),
    sample!(
        "ATL-UIS-0004",
        "A top-level field a theme does not have",
        uis_0004
    ),
    sample!("ATL-UIS-0005", "A theme without a base", uis_0005),
    sample!(
        "ATL-UIS-0006",
        "A field with the wrong kind of value",
        uis_0006
    ),
    sample!(
        "ATL-UIS-0007",
        "A base that is not a built-in theme",
        uis_0007
    ),
    sample!(
        "ATL-UIS-0008",
        "A theme name with a control character",
        uis_0008
    ),
    sample!(
        "ATL-UIS-0009",
        "A colour token that does not exist",
        uis_0009
    ),
    sample!("ATL-UIS-0010", "A colour that is not #rrggbb", uis_0010),
];
