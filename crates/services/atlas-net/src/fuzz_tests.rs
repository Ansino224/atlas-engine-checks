use std::time::Duration;

use atlas_core::fuzz::mutations;

use crate::connection_tests::BAD;
use crate::packet::Packet;
use crate::reliable::{WAITING_BYTES, WAITING_PIECES};
use crate::{
    errors, Client, Conditions, Connection, Event, Link, LinkEnd, Server, ServerKey, Transport,
    DEFAULT_BYTES, MAX_DATAGRAM, RELIABLE_LIMIT,
};

/// What a connection may keep, whatever comes: both directions, a message that is arriving and
/// the loose ones.
fn within_limits(connection: &Connection) {
    let (bytes, pieces) = connection.kept();
    assert!(bytes <= 2 * WAITING_BYTES + 2 * RELIABLE_LIMIT, "{bytes}");
    assert!(pieces <= 2 * WAITING_PIECES, "{pieces}");
}

/// Datagrams with every kind of part.
fn good_datagrams() -> Vec<Vec<u8>> {
    let mut from = Connection::new(1, 10_000_000);
    let mut datagrams = Vec::new();
    for tick in 0..8_u64 {
        from.send_input(tick, &[tick as u8; 9]).unwrap();
        from.send_reliable(&vec![1; 700 * tick as usize]).unwrap();
        from.send_loose(b"loose").unwrap();
        let mut bytes = Vec::new();
        while from
            .write(Duration::ZERO, b"state", &mut bytes)
            .unwrap()
            .is_some()
        {
            datagrams.push(bytes.clone());
            if datagrams.len() % 4 == 0 {
                break;
            }
        }
    }
    datagrams
}

#[test]
fn damaged_datagrams_never_panic() {
    let good = good_datagrams();
    let mut refused = 0;
    let mut taken = 0;
    for (place, datagram) in good.iter().enumerate() {
        // One that keeps what it was given, and a new one for each datagram.
        let mut old = Connection::new(1, DEFAULT_BYTES);
        for damaged in mutations(datagram, 1_500) {
            let mut events = Vec::new();
            for connection in [&mut old, &mut Connection::new(1, DEFAULT_BYTES)] {
                let now = Duration::from_millis(place as u64);
                match connection.receive(now, &damaged, &mut events) {
                    Ok(()) => taken += 1,
                    Err(error) => {
                        refused += 1;
                        assert_eq!(error.code(), errors::DATAGRAM_DAMAGED.code);
                    }
                }
                within_limits(connection);
            }
            let told: usize = events.iter().map(size).sum();
            assert!(told <= 2 * MAX_DATAGRAM + 2 * (WAITING_BYTES + RELIABLE_LIMIT));
        }
    }
    assert!(refused > 1_000 && taken > 1_000, "{refused} {taken}");
}

fn size(event: &Event) -> usize {
    match event {
        Event::Acknowledged(_) | Event::Lost(_) => 0,
        Event::State { bytes, .. }
        | Event::Input { bytes, .. }
        | Event::Reliable(bytes)
        | Event::Loose(bytes) => bytes.len(),
    }
}

#[test]
fn two_ends_live_through_damage_on_the_way() {
    let link = Link::new(21, Conditions { damage: 40, ..BAD });
    let mut ends = [link.end(), link.end()];
    let mut sides = [
        Connection::new(1, DEFAULT_BYTES),
        Connection::new(1, DEFAULT_BYTES),
    ];
    let mut damaged = 0;
    let mut bytes = Vec::new();
    for tick in 0..3_000_u64 {
        let now = Duration::from_millis(16 * tick);
        for here in 0..2 {
            let mut buffer = [0; MAX_DATAGRAM];
            let mut events = Vec::new();
            while let Some((_, length)) = ends[here].take(now, &mut buffer) {
                let result = sides[here].receive(now, &buffer[..length], &mut events);
                damaged += u32::from(result.is_err());
            }
            sides[here].update(now, &mut events);
            if sides[here].fits_reliable(300) {
                sides[here].send_reliable(&[tick as u8; 300]).unwrap();
            }
            sides[here].send_input(tick, b"input").unwrap();
            sides[here].send_loose(b"loose").unwrap();
            let to = ends[1 - here].address();
            while sides[here].write(now, &[], &mut bytes).unwrap().is_some() {
                assert!(Packet::read(&bytes).is_ok(), "what we write we can read");
                ends[here].send(now, to, &bytes).unwrap();
            }
            within_limits(&sides[here]);
        }
    }
    assert!(damaged > 100, "{damaged}");
}

/// A datagram, and whether it went to the server.
type Sent = (bool, Vec<u8>);

/// Every kind of datagram of a handshake and of a session, as the two ends wrote them.
fn good_session(random: u64) -> (Server, Client, [LinkEnd; 2], Vec<Sent>) {
    let link = Link::new(random, Conditions::default());
    let (mut at, mut end) = (link.end(), link.end());
    let mut server = Server::new(ServerKey::new().unwrap(), 8, DEFAULT_BYTES).unwrap();
    let mut client = Client::new(at.address(), None, DEFAULT_BYTES).unwrap();
    let mut datagrams = Vec::new();
    let mut buffer = [0; MAX_DATAGRAM];
    for step in 0..12 {
        let now = Duration::from_millis(step);
        client.update(now, &mut end, &mut Vec::new());
        while let Some((_, length)) = at.take(now, &mut buffer) {
            datagrams.push((true, buffer[..length].to_vec()));
            end.send(now, at.address(), &buffer[..length]).unwrap();
            server.update(now, &mut at, &mut Vec::new());
        }
        server.update(now, &mut at, &mut Vec::new());
        while let Some((_, length)) = end.take(now, &mut buffer) {
            datagrams.push((false, buffer[..length].to_vec()));
            at.send(now, end.address(), &buffer[..length]).unwrap();
            client.update(now, &mut end, &mut Vec::new());
        }
    }
    assert!(client.session().is_some() && server.sessions().count() == 1);
    (server, client, [at, end], datagrams)
}

#[test]
fn damaged_handshakes_never_panic() {
    let (mut server, mut client, [mut at, mut end], datagrams) = good_session(3);
    let kinds: std::collections::BTreeSet<u8> = datagrams.iter().map(|(_, d)| d[0]).collect();
    assert_eq!(
        kinds.len(),
        5,
        "a question, an answer, twice, and a sealed one: {kinds:?}"
    );
    let now = Duration::from_millis(20);
    let (mut told, mut heard) = (Vec::new(), Vec::new());
    for (to_server, datagram) in &datagrams {
        // One that is still asking, too: it reads the answers.
        let mut asking = Client::new(at.address(), None, DEFAULT_BYTES).unwrap();
        for mut damaged in mutations(datagram, 1_500) {
            damaged.truncate(MAX_DATAGRAM);
            if *to_server {
                end.send(now, at.address(), &damaged).unwrap();
                server.update(now, &mut at, &mut told);
                while end.take(now, &mut [0; MAX_DATAGRAM]).is_some() {}
            } else {
                for client in [&mut client, &mut asking] {
                    at.send(now, end.address(), &damaged).unwrap();
                    client.update(now, &mut end, &mut heard);
                }
                while at.take(now, &mut [0; MAX_DATAGRAM]).is_some() {}
            }
        }
        assert!(asking.session().is_none());
    }
    assert!(server.refused() > 1_000 && client.refused() > 1_000);
    assert!(
        told.is_empty() && heard.is_empty(),
        "nothing damaged was handed over"
    );
    assert_eq!(server.sessions().count(), 1);
}
