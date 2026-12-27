//! The sample rows of the `ANIM` domain: the code, a one-line title and the program that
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
        "ATL-ANIM-0001",
        "Two bones that are each other's parent",
        anim_0001
    ),
    sample!(
        "ATL-ANIM-0002",
        "A track on a bone the skeleton lacks",
        anim_0002
    ),
    sample!("ATL-ANIM-0003", "Key times that go backwards", anim_0003),
    sample!(
        "ATL-ANIM-0004",
        "A pose made for another skeleton",
        anim_0004
    ),
    sample!(
        "ATL-ANIM-0005",
        "Sampling at a time that is not a number",
        anim_0005
    ),
    sample!(
        "ATL-ANIM-0006",
        "A blend layer with a negative weight",
        anim_0006
    ),
    sample!(
        "ATL-ANIM-0007",
        "An Animator on a model without a skin",
        anim_0007
    ),
    sample!(
        "ATL-ANIM-0008",
        "An Animator asks for a clip the model lacks",
        anim_0008
    ),
    sample!(
        "ATL-ANIM-0009",
        "A vertex names a joint the palette lacks",
        anim_0009
    ),
    sample!(
        "ATL-ANIM-0010",
        "A graph condition names an undeclared parameter",
        anim_0010
    ),
    sample!(
        "ATL-ANIM-0011",
        "A bool parameter set as a float",
        anim_0011
    ),
];
