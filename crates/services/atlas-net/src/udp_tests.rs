use std::sync::Arc;
use std::time::{Duration, Instant};

use super::UdpTransport;
use crate::{
    errors, Address, Client, Event, Server, ServerKey, SessionEvent, Transport, MAX_DATAGRAM,
};

/// Only a guard against a hang: no test takes seconds.
const HANG: Duration = Duration::from_mins(5);

/// This machine, a port of the system. `None` when the machine has no such address.
fn here(ipv6: bool) -> Option<UdpTransport> {
    let at = if ipv6 { "[::1]:0" } else { "127.0.0.1:0" };
    let socket = UdpTransport::bind(at.parse().unwrap());
    assert!(ipv6 || socket.is_ok(), "every machine has 127.0.0.1");
    socket.ok()
}

/// Calls `step` with the time until it answers `true`.
fn until(mut step: impl FnMut(Duration) -> bool) {
    let start = Instant::now();
    while !step(start.elapsed()) {
        assert!(start.elapsed() < HANG, "it hangs");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn receive(socket: &mut UdpTransport) -> (Address, Vec<u8>) {
    let mut buffer = [0; MAX_DATAGRAM];
    let mut got = None;
    until(|now| {
        got = socket
            .take(now, &mut buffer)
            .map(|(from, length)| (from, buffer[..length].to_vec()));
        got.is_some()
    });
    got.unwrap()
}

fn reliable<'a>(events: impl Iterator<Item = &'a SessionEvent>) -> Vec<Vec<u8>> {
    events
        .filter_map(|event| match event {
            SessionEvent::Channel(Event::Reliable(bytes)) => Some(bytes.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn two_ends_open_a_session_on_this_machine() {
    for ipv6 in [false, true] {
        let (Some(mut at), Some(mut end)) = (here(ipv6), here(ipv6)) else {
            continue;
        };
        let key = ServerKey::new().unwrap();
        let public = key.public_key().unwrap();
        let mut server = Server::new(key, 8, 1_000_000).unwrap();
        let mut client = Client::new(at.address(), Some(public), 1_000_000).unwrap();
        let messages: Vec<Vec<u8>> = (0..1_000_u32).map(|n| n.to_le_bytes().to_vec()).collect();
        let (mut told, mut heard) = (Vec::new(), Vec::new());
        let mut sent = [0; 2];
        until(|now| {
            server.update(now, &mut at, &mut told);
            client.update(now, &mut end, &mut heard);
            let id = server.sessions().next();
            let sides = [
                (id.and_then(|id| server.session(id)), &mut at),
                (client.session(), &mut end),
            ];
            for ((session, socket), sent) in sides.into_iter().zip(&mut sent) {
                let Some(session) = session else { continue };
                while *sent < messages.len() && session.connection().fits_reliable(4) {
                    session
                        .connection()
                        .send_reliable(&messages[*sent])
                        .unwrap();
                    *sent += 1;
                }
                while session.send(now, socket, &[]).unwrap().is_some() {}
            }
            reliable(heard.iter()).len() == 1_000
                && reliable(told.iter().map(|(_, event)| event)).len() == 1_000
        });
        assert_eq!(reliable(heard.iter()), messages);
        assert_eq!(reliable(told.iter().map(|(_, event)| event)), messages);
        assert_eq!(heard[0], SessionEvent::Opened);
        assert_eq!(told[0].1, SessionEvent::Opened);
    }
}

#[test]
fn a_datagram_arrives_whole_with_its_address() {
    let (mut a, mut b) = (here(false).unwrap(), here(false).unwrap());
    let now = Duration::ZERO;
    for length in [0, 1, MAX_DATAGRAM] {
        let bytes = vec![7; length];
        a.send(now, b.address(), &bytes).unwrap();
        let (from, got) = receive(&mut b);
        assert_eq!(from, a.address());
        assert_eq!(got, bytes);
    }
    let long = [0; MAX_DATAGRAM + 1];
    let error = a.send(now, b.address(), &long).unwrap_err();
    assert_eq!(error.code(), errors::MESSAGE_TOO_LONG.code);
    // One of another program that is too long is dropped, and the next one arrives.
    let other = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    other.send_to(&long, b.address().socket_address()).unwrap();
    a.send(now, b.address(), b"next").unwrap();
    assert_eq!(receive(&mut b).1, b"next");
}

/// Windows tells the next receive that an earlier send found nobody.
#[test]
fn a_send_that_finds_nobody_does_not_stop_the_socket() {
    let (mut a, mut b) = (here(false).unwrap(), here(false).unwrap());
    let nobody = here(false).unwrap().address();
    for _ in 0..50 {
        a.send(Duration::ZERO, nobody, b"nobody").unwrap();
    }
    b.send(Duration::ZERO, a.address(), b"somebody").unwrap();
    assert_eq!(receive(&mut a).1, b"somebody");
}

#[test]
fn closing_ends_the_thread() {
    let socket = here(false).unwrap();
    let at = socket.address();
    let held = Arc::downgrade(&socket.socket);
    assert!(held.upgrade().is_some());
    drop(socket);
    assert!(held.upgrade().is_none(), "the thread held the socket too");
    assert!(
        UdpTransport::bind(at.socket_address()).is_ok(),
        "the port is free again"
    );
}

#[test]
fn a_used_port_is_a_coded_error() {
    let socket = here(false).unwrap();
    let error = UdpTransport::bind(socket.address().socket_address())
        .err()
        .unwrap();
    assert_eq!(error.code(), errors::SYSTEM_REFUSED.code);
}

#[test]
fn a_socket_and_both_ends_can_move_to_another_thread() {
    fn moves<T: Send>() {}
    moves::<UdpTransport>();
    moves::<Server>();
    moves::<Client>();
}
