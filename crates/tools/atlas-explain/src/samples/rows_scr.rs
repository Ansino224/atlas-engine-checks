//! The sample rows of the `SCR` domain: the code, a one-line title and the program that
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
        "ATL-SCR-0001",
        "A loop that never ends, stopped by the step budget",
        scr_0001
    ),
    sample!("ATL-SCR-0002", "An integer division by zero", scr_0002),
    sample!(
        "ATL-SCR-0003",
        "Recursion deeper than the depth limit",
        scr_0003
    ),
    sample!(
        "ATL-SCR-0007",
        "A loop that makes texts until the call has too many",
        scr_0007
    ),
    sample!(
        "ATL-SCR-0008",
        "A text joined to itself without end",
        scr_0008
    ),
    sample!(
        "ATL-SCR-0011",
        "A tick that writes a component it declares read-only",
        scr_0011
    ),
    sample!(
        "ATL-SCR-0012",
        "A tick that uses a component it does not declare",
        scr_0012
    ),
    sample!(
        "ATL-SCR-0013",
        "A text cut in the middle of a letter",
        scr_0013
    ),
    sample!(
        "ATL-SCR-0014",
        "A contact index past the contacts of the entity",
        scr_0014
    ),
    sample!(
        "ATL-SCR-0015",
        "An impulse for an entity without a body",
        scr_0015
    ),
    sample!("ATL-SCR-0016", "Reading a hit before any cast", scr_0016),
    sample!(
        "ATL-SCR-0017",
        "A script that writes 300 log lines in one tick",
        scr_0017
    ),
    sample!(
        "ATL-SCR-0021",
        "Calling a function the module does not have",
        scr_0021
    ),
    sample!(
        "ATL-SCR-0031",
        "A script in deterministic mode that reads a setting of the person who plays",
        scr_0031
    ),
    sample!(
        "ATL-SCR-0070",
        "Bytecode that writes a local the function does not have",
        scr_0070
    ),
    sample!(
        "ATL-SCR-0071",
        "An integer addition on float registers",
        scr_0071
    ),
    sample!(
        "ATL-SCR-0072",
        "A jump to a block that does not exist",
        scr_0072
    ),
    sample!(
        "ATL-SCR-0075",
        "A bool constant that is neither 0 nor 1",
        scr_0075
    ),
    sample!(
        "ATL-SCR-0076",
        "A call with an argument the callee does not take",
        scr_0076
    ),
    sample!(
        "ATL-SCR-0077",
        "A host call with no host to answer it",
        scr_0077
    ),
    sample!(
        "ATL-SCR-0078",
        "A script without the permission of the save slots that saves",
        scr_0078
    ),
    sample!("ATL-SCR-0079", "Bytes that are not a program", scr_0079),
    sample!(
        "ATL-SCR-0080",
        "A clip played by a script that runs for no entity",
        scr_0080
    ),
    sample!(
        "ATL-SCR-0081",
        "A text with a unit read as a number",
        scr_0081
    ),
    sample!(
        "ATL-SCR-0082",
        "The square root of -1 stored in the world",
        scr_0082
    ),
    sample!("ATL-SCR-0083", "A number too large for an `int`", scr_0083),
];
