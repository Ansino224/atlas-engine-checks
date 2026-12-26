//! The sample rows of the `LUA` domain: the code, a one-line title and the program that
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
    sample!("ATL-LUA-0001", "A script that does not compile", lua_0001),
    sample!("ATL-LUA-0002", "A script that reads the clock", lua_0002),
    sample!(
        "ATL-LUA-0003",
        "Precompiled bytecode instead of a script",
        lua_0003
    ),
    sample!("ATL-LUA-0004", "A script with no access table", lua_0004),
    sample!("ATL-LUA-0005", "A tick that never ends", lua_0005),
    sample!(
        "ATL-LUA-0006",
        "A script that builds a string past its memory limit",
        lua_0006
    ),
    sample!("ATL-LUA-0007", "A tick that raises an error", lua_0007),
    sample!(
        "ATL-LUA-0008",
        "A write to a component declared read-only",
        lua_0008
    ),
    sample!(
        "ATL-LUA-0009",
        "A component the script does not declare",
        lua_0009
    ),
    sample!("ATL-LUA-0010", "A number field set to a string", lua_0010),
    sample!(
        "ATL-LUA-0011",
        "A count kept in a local of the file",
        lua_0011
    ),
    sample!(
        "ATL-LUA-0012",
        "An annotation with a typing mistake",
        lua_0012
    ),
    sample!("ATL-LUA-0013", "A range with one number", lua_0013),
    sample!("ATL-LUA-0014", "A table as an exported field", lua_0014),
    sample!(
        "ATL-LUA-0015",
        "A field in a script that is no behaviour",
        lua_0015
    ),
    sample!(
        "ATL-LUA-0016",
        "A field written with another name",
        lua_0016
    ),
];
