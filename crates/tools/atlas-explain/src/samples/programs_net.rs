//! Sample programs, group net: domain NET (the datagrams and channels of `atlas-net`).
//! The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_net::{Connection, DEFAULT_BYTES, LOOSE_LIMIT, RELIABLE_LIMIT};

pub(super) fn net_0001() -> AtlasError {
    let mut connection = Connection::new(1, DEFAULT_BYTES);
    connection
        .receive(Duration::ZERO, &[1, 2, 3], &mut Vec::new())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn net_0006() -> AtlasError {
    let mut connection = Connection::new(1, DEFAULT_BYTES);
    connection
        .send_loose(&[0; LOOSE_LIMIT + 1])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn net_0008() -> AtlasError {
    let mut connection = Connection::new(1, DEFAULT_BYTES);
    // Four of these fill the 64 KB; `fits_reliable` answers `false` for the fifth.
    let mut run = || -> Result<()> {
        for _ in 0..5 {
            connection.send_reliable(&[0; RELIABLE_LIMIT])?;
        }
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn net_0009() -> AtlasError {
    let mut connection = Connection::new(1, DEFAULT_BYTES);
    let mut run = || -> Result<()> {
        connection.send_input(7, b"jump")?;
        connection.send_input(7, b"jump")
    };
    run().err().unwrap_or_else(unexpected)
}
