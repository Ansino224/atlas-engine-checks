//! The sample rows of the `RUN` domain: the code, a one-line title and the program that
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
    sample!("ATL-RUN-0001", "Play in a Studio with no runner", run_0001),
    sample!(
        "ATL-RUN-0002",
        "A run that ends with an error code",
        run_0002
    ),
    sample!(
        "ATL-RUN-0003",
        "A run that ignores Stop and is killed",
        run_0003
    ),
    sample!("ATL-RUN-0004", "Running a folder with no project", run_0004),
    sample!(
        "ATL-RUN-0007",
        "atlas run --window from an atlas built without the window",
        run_0007
    ),
    sample!(
        "ATL-RUN-0008",
        "A run shown in a Game view with the wrong token",
        run_0008
    ),
];
