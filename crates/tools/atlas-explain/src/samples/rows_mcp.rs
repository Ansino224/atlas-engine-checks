//! The sample rows of the `MCP` domain: the code, a one-line title and the program that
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
    sample!("ATL-MCP-0001", "Text that is not JSON", mcp_0001),
    sample!(
        "ATL-MCP-0002",
        "JSON nested deeper than the limit",
        mcp_0002
    ),
    sample!("ATL-MCP-0003", "A number JSON cannot write", mcp_0003),
    sample!(
        "ATL-MCP-0004",
        "A documentation path that leaves the folder",
        mcp_0004
    ),
    sample!("ATL-MCP-0005", "A document that does not exist", mcp_0005),
    sample!(
        "ATL-MCP-0006",
        "A documentation root that is not a folder",
        mcp_0006
    ),
    sample!(
        "ATL-MCP-0007",
        "A tool argument outside its range",
        mcp_0007
    ),
    sample!(
        "ATL-MCP-0010",
        "A message that is JSON but not a request",
        mcp_0010
    ),
    sample!("ATL-MCP-0011", "A tool nobody serves", mcp_0011),
    sample!(
        "ATL-MCP-0012",
        "A feedback note missing its fields",
        mcp_0012
    ),
];
