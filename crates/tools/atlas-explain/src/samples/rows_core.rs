//! The sample rows of the `CORE` domain: the code, a one-line title and the program that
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
    sample!("ATL-CORE-0001", "A tick rate of zero", core_0001),
    sample!("ATL-CORE-0002", "A path that points to nothing", core_0002),
    sample!("ATL-CORE-0003", "Two modules with the same name", core_0003),
    sample!(
        "ATL-CORE-0004",
        "A module that depends on one nobody registered",
        core_0004
    ),
    sample!(
        "ATL-CORE-0005",
        "Two modules that depend on each other",
        core_0005
    ),
    sample!(
        "ATL-CORE-0010",
        "A boot option with a value that is not a number",
        core_0010
    ),
    sample!(
        "ATL-CORE-0011",
        "A real-time frame on a simulated clock",
        core_0011
    ),
    sample!(
        "ATL-CORE-0013",
        "A headless run with no tick limit",
        core_0013
    ),
    sample!(
        "ATL-CORE-0014",
        "An edit whose span is outside the text",
        core_0014
    ),
    sample!(
        "ATL-CORE-0015",
        "Two edits that touch the same bytes",
        core_0015
    ),
    sample!(
        "ATL-CORE-0016",
        "A module that needs a service nobody provides",
        core_0016
    ),
    sample!(
        "ATL-CORE-0017",
        "Two modules that cannot run together",
        core_0017
    ),
    sample!(
        "ATL-CORE-0018",
        "A module that never becomes ready",
        core_0018
    ),
];
