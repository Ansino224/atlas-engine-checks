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

use atlas_net::{
    Client, Conditions, Connection, Link, PublicKey, Server, ServerKey, SessionEvent,
    DEFAULT_BYTES, LOOSE_LIMIT, RELIABLE_LIMIT,
};

pub(super) fn net_0001() -> AtlasError {
    let mut connection = Connection::new(1, DEFAULT_BYTES);
    connection
        .receive(Duration::ZERO, &[1, 2, 3], &mut Vec::new())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn net_0005() -> AtlasError {
    let run = || -> Result<AtlasError> {
        let link = Link::new(1, Conditions::default());
        let (mut at, mut end) = (link.end(), link.end());
        let mut server = Server::new(ServerKey::new()?, 8, DEFAULT_BYTES)?;
        // The key came with the address, and this server has another one.
        let key = PublicKey::new([7; 32]);
        let mut client = Client::new(at.address(), Some(key), DEFAULT_BYTES)?;
        let mut events = Vec::new();
        for tick in 0..100 {
            let now = Duration::from_millis(16 * tick);
            client.update(now, &mut end, &mut events);
            server.update(now, &mut at, &mut Vec::new());
            if let Some(SessionEvent::Ended(end)) = events.last() {
                return Ok(end.error());
            }
        }
        Ok(unexpected())
    };
    run().unwrap_or_else(|error| error)
}

pub(super) fn net_0006() -> AtlasError {
    let mut connection = Connection::new(1, DEFAULT_BYTES);
    connection
        .send_loose(&[0; LOOSE_LIMIT + 1])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn net_0007() -> AtlasError {
    let run = || -> Result<()> {
        let link = Link::new(1, Conditions::default());
        let (mut at, mut end) = (link.end(), link.end());
        let mut server = Server::new(ServerKey::new()?, 8, DEFAULT_BYTES)?;
        let mut client = Client::new(at.address(), None, DEFAULT_BYTES)?;
        for tick in 0..100 {
            let now = Duration::from_millis(16 * tick);
            client.update(now, &mut end, &mut Vec::new());
            server.update(now, &mut at, &mut Vec::new());
            if let Some(session) = client.session() {
                // The program that reads the messages finds one after another that it cannot use.
                session.blame(now)?;
            }
        }
        Ok(())
    };
    run().err().unwrap_or_else(unexpected)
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

pub(super) fn net_0011() -> AtlasError {
    let run = || -> Result<AtlasError> {
        let link = Link::new(1, Conditions::default());
        let (nobody, mut end) = (link.end(), link.end());
        let mut client = Client::new(nobody.address(), None, DEFAULT_BYTES)?;
        let mut events = Vec::new();
        for second in 0..=10 {
            client.update(Duration::from_secs(second), &mut end, &mut events);
        }
        match events.last() {
            Some(SessionEvent::Ended(end)) => Ok(end.error()),
            _ => Ok(unexpected()),
        }
    };
    run().unwrap_or_else(|error| error)
}
