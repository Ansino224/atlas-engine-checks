//! The sample rows of the `REPLAY` domain: the code, a one-line title and the program that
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
        "ATL-REPLAY-0001",
        "A replay whose state hash differs from the recording",
        replay_0001
    ),
    sample!(
        "ATL-REPLAY-0002",
        "An input recorded for a tick that already passed",
        replay_0002
    ),
    sample!(
        "ATL-REPLAY-0003",
        "Two checkpoints for the same tick",
        replay_0003
    ),
    sample!(
        "ATL-REPLAY-0004",
        "A file that is not a recording",
        replay_0004
    ),
    sample!(
        "ATL-REPLAY-0005",
        "Replaying with a different configuration",
        replay_0005
    ),
    sample!(
        "ATL-REPLAY-0006",
        "Replaying with a different system schedule",
        replay_0006
    ),
    sample!(
        "ATL-REPLAY-0007",
        "Replaying from a different starting world",
        replay_0007
    ),
    sample!(
        "ATL-REPLAY-0008",
        "Replaying with another world hash version",
        replay_0008
    ),
    sample!(
        "ATL-REPLAY-0009",
        "Two components with the same hash type id",
        replay_0009
    ),
];
