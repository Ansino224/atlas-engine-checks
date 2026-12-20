//! The sample rows of the `SIM` domain: the code, a one-line title and the program that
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
        "ATL-SIM-0002",
        "A system that panics under a fail-fast policy",
        sim_0002
    ),
    sample!(
        "ATL-SIM-0006",
        "A fidelity band that is not increasing",
        sim_0006
    ),
    sample!(
        "ATL-SIM-0007",
        "Ordering a system against one that does not exist",
        sim_0007
    ),
    sample!("ATL-SIM-0008", "Systems ordered in a circle", sim_0008),
    sample!(
        "ATL-SIM-0010",
        "Two unordered systems that write the same data, in strict mode",
        sim_0010
    ),
    sample!(
        "ATL-SIM-0011",
        "A system in a group that was never registered",
        sim_0011
    ),
    sample!(
        "ATL-SIM-0012",
        "Two groups registered with the same name",
        sim_0012
    ),
    sample!("ATL-SIM-0013", "Groups ordered in a circle", sim_0013),
    sample!(
        "ATL-SIM-0014",
        "An event scheduled before the current tick",
        sim_0014
    ),
];
