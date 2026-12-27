use super::*;
use crate::seal::{answer, KEY};
use crate::{Conditions, Link, LinkEnd, Server, ServerKey, DEFAULT_BYTES};

/// A client, its end, and the end of a server that the test plays.
fn alone() -> (Client, LinkEnd, LinkEnd) {
    let link = Link::new(1, Conditions::default());
    let (server, end) = (link.end(), link.end());
    let client = Client::with(server.address(), None, DEFAULT_BYTES, Random::fixed(1)).unwrap();
    (client, end, server)
}

fn next(end: &mut LinkEnd, now: Duration) -> Option<Vec<u8>> {
    let mut buffer = [0; MAX_DATAGRAM];
    let (_, length) = end.take(now, &mut buffer)?;
    Some(buffer[..length].to_vec())
}

#[test]
fn it_asks_four_times_a_second_and_shows_a_cookie_for_two_seconds() {
    let (mut client, mut end, mut server) = alone();
    let mut events = Vec::new();
    let mut asked = |client: &mut Client, millis| {
        let now = Duration::from_millis(millis);
        client.update(now, &mut end, &mut events);
        next(&mut server, now)
    };
    let first = asked(&mut client, 0).unwrap();
    assert!(asked(&mut client, 249).is_none());
    assert_eq!(asked(&mut client, 250).unwrap(), first, "the same try");
    assert!(asked(&mut client, 499).is_none());

    let answer = [&[ANSWER][..], &first[1..=NONCE], &[5; COOKIE]].concat();
    let now = Duration::from_millis(499);
    client
        .take(now, client.server, &answer, &mut Vec::new())
        .unwrap();
    let second = asked(&mut client, 499).unwrap();
    assert_eq!(second[0], OPEN);
    assert_eq!(asked(&mut client, 749).unwrap(), second);
    assert_eq!(asked(&mut client, 2_498).unwrap(), second);
    let again = asked(&mut client, 2_499).unwrap();
    assert_eq!(again[0], ASK, "the cookie is old");
    assert_ne!(again, first, "and this is another try");
}

#[test]
fn an_answer_nobody_asked_for_is_refused() {
    let (mut client, mut end, mut server) = alone();
    let mut now = Duration::ZERO;
    let mut events = Vec::new();
    client.update(now, &mut end, &mut events);
    let first = next(&mut server, now).unwrap();
    let nonce = &first[1..=NONCE];
    let mut refuses = |client: &mut Client, from: Address, bytes: &[u8]| {
        client
            .take(Duration::ZERO, from, bytes, &mut events)
            .is_none()
    };
    let (at, stranger) = (server.address(), end.address());
    let good = [&[ANSWER][..], nonce, &[5; COOKIE]].concat();
    assert!(refuses(&mut client, stranger, &good));
    assert!(refuses(&mut client, at, &good[..good.len() - 1]));
    assert!(refuses(
        &mut client,
        at,
        &[&[ANSWER][..], &[0; NONCE], &[5; COOKIE]].concat()
    ));
    assert!(refuses(&mut client, at, &[]));
    assert!(!refuses(&mut client, at, &good));
    assert!(refuses(&mut client, at, &good), "once is enough");

    now += Duration::from_millis(1);
    client.update(now, &mut end, &mut Vec::new());
    let open = next(&mut server, now).unwrap();
    let hello = &open[1 + NONCE + COOKIE..][..KEY];
    let key = ServerKey::from_bytes([7; KEY]);
    let (second, _) = answer(&key, &mut Random::fixed(2), hello, [1, 0, 0, 0]).unwrap();
    let good = [&[REPLY][..], nonce, &second].concat();
    assert!(refuses(&mut client, stranger, &good));
    assert!(refuses(&mut client, at, &good[..good.len() - 1]));
    assert!(refuses(
        &mut client,
        at,
        &[&[REPLY][..], &[0; NONCE], &second].concat()
    ));
    assert!(client.session().is_none());
    assert!(!refuses(&mut client, at, &good));
    assert!(client.session().is_some());
}

#[test]
fn a_quiet_client_gives_a_sign_of_life_twice_a_second() {
    let (mut client, mut end, mut at) = alone();
    let mut server = Server::new(ServerKey::from_bytes([7; KEY]), 1, DEFAULT_BYTES).unwrap();
    let mut now = Duration::ZERO;
    while client.session().is_none() {
        now += Duration::from_millis(10);
        client.update(now, &mut end, &mut Vec::new());
        server.update(now, &mut at, &mut Vec::new());
    }
    assert_eq!(server.sessions().count(), 1, "the first came at once");
    let start = now;
    let mut signs = Vec::new();
    while now < start + Duration::from_secs(2) {
        now += Duration::from_millis(10);
        client.update(now, &mut end, &mut Vec::new());
        while next(&mut at, now).is_some() {
            signs.push(now.saturating_sub(start).as_millis());
        }
    }
    assert_eq!(signs, [500, 1_000, 1_500, 2_000]);
}

#[test]
fn nobody_answers() {
    let (mut client, mut end, _) = alone();
    let mut events = Vec::new();
    for (millis, told) in [(0, 0), (9_999, 0), (10_000, 1), (11_000, 1)] {
        client.update(Duration::from_millis(millis), &mut end, &mut events);
        assert_eq!(events.len(), told, "after {millis} ms");
    }
    assert_eq!(events, [SessionEvent::Ended(End::NobodyAnswered)]);
}
