//! The sample rows of the `ECS` domain: the code, a one-line title and the program that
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
        "ATL-ECS-0001",
        "A bundle with the same component twice",
        ecs_0001
    ),
    sample!(
        "ATL-ECS-0002",
        "A query that names one component twice",
        ecs_0002
    ),
    sample!(
        "ATL-ECS-0003",
        "Restoring a snapshot into a world that is not empty",
        ecs_0003
    ),
    sample!(
        "ATL-ECS-0004",
        "An entity table that contradicts itself",
        ecs_0004
    ),
    sample!(
        "ATL-ECS-0005",
        "Two systems that write the same component at once",
        ecs_0005
    ),
    sample!(
        "ATL-ECS-0006",
        "Using a component the system did not declare",
        ecs_0006
    ),
    sample!(
        "ATL-ECS-0007",
        "More entities than a world has identifiers for",
        ecs_0007
    ),
    sample!(
        "ATL-ECS-0008",
        "Another period for a level that entities have",
        ecs_0008
    ),
];
