use std::net::SocketAddr;

use proptest::prelude::*;

use super::server::machine;
use super::*;
use crate::connection_tests::BAD;
use crate::seal::{Asked, Random, KEY, NONCE};
use crate::{Conditions, Link, LinkEnd, PublicKey, ServerKey, DEFAULT_BYTES};

const TICK: Duration = Duration::from_millis(16);

/// A server and the clients that want in, over a network in memory.
struct Town {
    link: Link,
    now: Duration,
    server: Server,
    at: LinkEnd,
    clients: Vec<(Client, LinkEnd)>,
    /// What the server was told, and each client.
    told: Vec<(u32, SessionEvent)>,
    heard: Vec<Vec<SessionEvent>>,
}

impl Town {
    fn new(conditions: Conditions, clients: usize) -> Self {
        let link = Link::new(11, conditions);
        let at = link.end();
        let mut town = Self {
            now: Duration::from_secs(100),
            server: Server::with(
                ServerKey::from_bytes([7; KEY]),
                40,
                DEFAULT_BYTES,
                Random::fixed(1),
            )
            .unwrap(),
            at,
            clients: Vec::new(),
            told: Vec::new(),
            heard: Vec::new(),
            link,
        };
        for _ in 0..clients {
            town.enter(None);
        }
        town
    }

    fn enter(&mut self, key: Option<PublicKey>) {
        let random = Random::fixed(100 + self.clients.len() as u64);
        let client = Client::with(self.at.address(), key, DEFAULT_BYTES, random).unwrap();
        self.clients.push((client, self.link.end()));
        self.heard.push(Vec::new());
    }

    fn tick(&mut self) {
        self.now += TICK;
        self.server.update(self.now, &mut self.at, &mut self.told);
        for ((client, end), heard) in self.clients.iter_mut().zip(&mut self.heard) {
            client.update(self.now, end, heard);
        }
    }

    /// Ticks until this holds, for at most `seconds`.
    fn until(&mut self, seconds: u64, mut done: impl FnMut(&mut Self) -> bool) -> bool {
        let end = self.now + Duration::from_secs(seconds);
        while self.now < end {
            self.tick();
            if done(self) {
                return true;
            }
        }
        false
    }

    /// Ticks until every client is in.
    fn all_in(&mut self) {
        let everybody = self.clients.len();
        assert!(self.until(5, |town| {
            town.server.sessions().count() == everybody
                && town.clients.iter_mut().all(|(c, _)| c.session().is_some())
        }));
    }

    fn only(&mut self) -> &mut Session {
        self.clients[0].0.session().unwrap()
    }
}

fn channel(event: &SessionEvent) -> Option<&Event> {
    match event {
        SessionEvent::Channel(event) => Some(event),
        _ => None,
    }
}

fn ends(events: &[SessionEvent]) -> Vec<End> {
    let of = |event: &SessionEvent| match event {
        SessionEvent::Ended(end) => Some(*end),
        _ => None,
    };
    events.iter().filter_map(of).collect()
}

/// A datagram with this kind, and `rest` after it, as long as a question is.
fn question(kind: u8, rest: &[u8]) -> Vec<u8> {
    let mut bytes = vec![kind];
    bytes.extend(rest);
    bytes.resize(MAX_DATAGRAM, 0);
    bytes
}

/// What waits for an end now.
fn waiting(end: &mut LinkEnd, now: Duration) -> Vec<Vec<u8>> {
    let mut buffer = [0; MAX_DATAGRAM];
    std::iter::from_fn(|| {
        let (_, length) = end.take(now, &mut buffer)?;
        Some(buffer[..length].to_vec())
    })
    .collect()
}

/// A stranger who asks for the 16 bytes and gets them: their question of the second step.
fn second_question(town: &mut Town, end: &mut LinkEnd, nonce: u8) -> Vec<u8> {
    let to = town.at.address();
    end.send(town.now, to, &question(ASK, &[nonce; NONCE]))
        .unwrap();
    town.tick();
    let answer = waiting(end, town.now).pop().unwrap();
    assert_eq!(
        answer[..9],
        [ANSWER, nonce, nonce, nonce, nonce, nonce, nonce, nonce, nonce]
    );
    let (_, first) = Asked::new(&mut Random::fixed(u64::from(nonce))).unwrap();
    question(OPEN, &[&answer[1..], &first[..]].concat())
}

#[test]
fn two_ends_exchange_messages_over_a_bad_connection() {
    let mut town = Town::new(BAD, 2);
    town.all_in();
    let ids: Vec<u32> = town.server.sessions().collect();
    for number in 0..200_u32 {
        let message = number.to_le_bytes();
        for &id in &ids {
            let session = town.server.session(id).unwrap();
            session.connection().send_reliable(&message).unwrap();
        }
        town.only().connection().send_reliable(&message).unwrap();
        for &id in &ids {
            let session = town.server.session(id).unwrap();
            while session.send(town.now, &mut town.at, &[]).unwrap().is_some() {}
        }
        for (client, end) in &mut town.clients {
            let session = client.session().unwrap();
            while session.send(town.now, end, &[]).unwrap().is_some() {}
        }
        town.tick();
    }
    let done = |events: Vec<&Event>| {
        let of = |event: &&Event| matches!(event, Event::Reliable(_));
        events.into_iter().filter(of).count() == 200
    };
    assert!(town.until(20, |town| {
        for &id in &ids {
            let session = town.server.session(id).unwrap();
            while session.send(town.now, &mut town.at, &[]).unwrap().is_some() {}
        }
        for (client, end) in &mut town.clients {
            let session = client.session().unwrap();
            while session.send(town.now, end, &[]).unwrap().is_some() {}
        }
        town.heard
            .iter()
            .all(|heard| done(heard.iter().filter_map(channel).collect()))
            && done(
                town.told
                    .iter()
                    .filter_map(|(_, event)| channel(event))
                    .collect(),
            )
    }));
    assert_eq!(town.server.sessions().collect::<Vec<_>>(), ids);
}

#[test]
fn the_same_random_bytes_give_the_same_datagrams() {
    let run = || {
        let mut town = Town::new(BAD, 1);
        let mut end = town.link.end();
        town.all_in();
        town.only().to = end.address();
        town.only().connection().send_loose(b"sealed").unwrap();
        let now = town.now;
        let (client, own) = &mut town.clients[0];
        client.session().unwrap().send(now, own, &[]).unwrap();
        (now, waiting(&mut end, now + Duration::from_secs(1)))
    };
    let first = run();
    assert_eq!(first, run());
}

#[test]
fn a_changed_byte_is_dropped_without_an_answer() {
    let mut town = Town::new(Conditions::default(), 1);
    town.all_in();
    town.only()
        .connection()
        .send_reliable(b"a message")
        .unwrap();
    let mut stranger = town.link.end();
    let now = town.now;
    town.only().to = stranger.address();
    let (client, end) = &mut town.clients[0];
    client
        .session()
        .unwrap()
        .send(now, end, &[])
        .unwrap()
        .unwrap();
    let datagram = waiting(&mut stranger, now).pop().unwrap();
    town.told.clear();
    for bit in 0..datagram.len() * 8 {
        let mut changed = datagram.clone();
        changed[bit / 8] ^= 1 << (bit % 8);
        let before = town.server.refused();
        stranger
            .send(town.now, town.at.address(), &changed)
            .unwrap();
        town.server.update(town.now, &mut town.at, &mut town.told);
        assert_eq!(town.server.refused(), before + 1, "bit {bit}");
    }
    assert!(town.told.is_empty(), "nothing was handed over");
    assert!(waiting(&mut stranger, town.now).is_empty());
    stranger
        .send(town.now, town.at.address(), &datagram)
        .unwrap();
    town.server.update(town.now, &mut town.at, &mut town.told);
    let whole = SessionEvent::Channel(Event::Reliable(b"a message".to_vec()));
    assert!(town.told.iter().any(|(_, event)| *event == whole));
}

#[test]
fn a_repeated_datagram_is_dropped() {
    let mut town = Town::new(Conditions::default(), 1);
    town.all_in();
    let mut thief = town.link.end();
    town.only().to = thief.address();
    let mut kept = Vec::new();
    for _ in 0..300 {
        town.now += TICK;
        let now = town.now;
        town.only().connection().send_loose(b"once").unwrap();
        let (client, end) = &mut town.clients[0];
        client.session().unwrap().send(now, end, &[]).unwrap();
        kept.extend(waiting(&mut thief, now));
    }
    town.told.clear();
    assert!(kept.len() > 257, "{}", kept.len());
    // The newest first, so that the oldest are also older than the 256 it remembers.
    for datagram in kept.iter().rev() {
        thief.send(town.now, town.at.address(), datagram).unwrap();
    }
    town.server.update(town.now, &mut town.at, &mut town.told);
    let old = kept.len() as u64 - 256;
    let before = town.server.refused();
    assert!(before >= old, "{before} {old}");
    for datagram in &kept {
        thief.send(town.now, town.at.address(), datagram).unwrap();
    }
    town.told.clear();
    town.server.update(town.now, &mut town.at, &mut town.told);
    assert_eq!(town.server.refused(), before + kept.len() as u64);
    assert!(town.told.is_empty());
}

#[test]
fn a_datagram_of_another_session_is_refused() {
    let mut town = Town::new(Conditions::default(), 2);
    town.all_in();
    let mut thief = town.link.end();
    town.only().to = thief.address();
    let now = town.now;
    town.only().connection().send_loose(b"mine").unwrap();
    let (client, end) = &mut town.clients[0];
    client.session().unwrap().send(now, end, &[]).unwrap();
    let mut datagram = waiting(&mut thief, now).pop().unwrap();
    let own = datagram[1..5].to_vec();
    let other = town
        .server
        .sessions()
        .find(|id| id.to_le_bytes()[..] != own);
    let other = other.unwrap();
    datagram[1..5].copy_from_slice(&other.to_le_bytes());
    town.told.clear();
    let before = town.server.refused();
    thief.send(now, town.at.address(), &datagram).unwrap();
    town.server.update(now, &mut town.at, &mut town.told);
    assert_eq!((town.server.refused(), town.told.len()), (before + 1, 0));
}

#[test]
fn an_answer_is_never_longer_than_its_question() {
    let mut town = Town::new(Conditions::default(), 0);
    let mut end = town.link.end();
    let to = town.at.address();
    let open = second_question(&mut town, &mut end, 1);
    let good = [question(ASK, &[1; NONCE]), open.clone()];
    for question in &good {
        end.send(town.now, to, question).unwrap();
        town.tick();
        let answers = waiting(&mut end, town.now);
        assert_eq!(answers.len(), 1);
        assert!(answers[0].len() <= question.len());
        for length in 0..question.len() {
            end.send(town.now, to, &question[..length]).unwrap();
        }
        town.tick();
        assert!(
            waiting(&mut end, town.now).is_empty(),
            "a short one is not answered"
        );
    }
    let half = town.server.half.values().next().unwrap().reply.len();
    assert!(half <= open.len());
}

#[test]
fn another_key_than_the_address_says_is_refused() {
    let mut town = Town::new(Conditions::default(), 0);
    town.enter(Some(PublicKey::new([9; KEY])));
    let right = ServerKey::from_bytes([7; KEY]).public_key().unwrap();
    town.enter(Some(right));
    town.enter(None);
    assert!(town.until(2, |town| town.clients[1].0.session().is_some()));
    assert_eq!(town.clients[2].0.server_key(), Some(right));
    assert!(town.clients[0].0.session().is_none());
    assert_eq!(ends(&town.heard[0]), [End::OtherKey]);
    assert_eq!(End::OtherKey.error().code(), errors::OTHER_KEY.code);
    town.until(12, |_| false);
    assert_eq!(town.heard[0].len(), 1, "it is told once");
    assert_eq!(town.server.sessions().count(), 2);
}

#[test]
fn a_flood_of_questions_keeps_nothing() {
    let mut town = Town::new(Conditions::default(), 0);
    let mut flood = town.link.end();
    for round in 0..20_u8 {
        for _ in 0..1_000 {
            flood
                .send(town.now, town.at.address(), &question(ASK, &[round; 8]))
                .unwrap();
            // The second step without the 16 bytes, or with wrong ones.
            flood
                .send(town.now, town.at.address(), &question(OPEN, &[round; 60]))
                .unwrap();
        }
        town.tick();
        assert_eq!(town.server.kept(), (0, 0));
        waiting(&mut flood, town.now);
    }
    assert!(town.told.is_empty());
}

#[test]
fn a_person_joins_during_a_flood_from_false_addresses() {
    let mut town = Town::new(Conditions::default(), 1);
    let mut false_ends: Vec<LinkEnd> = (0..200).map(|_| town.link.end()).collect();
    let joined = town.until(2, |town| {
        for end in &mut false_ends {
            for kind in [ASK, OPEN] {
                end.send(town.now, town.at.address(), &question(kind, &[1; 60]))
                    .unwrap();
            }
        }
        town.clients[0].0.session().is_some() && town.server.sessions().count() == 1
    });
    assert!(joined);
    assert_eq!(town.server.kept(), (0, 1));
}

#[test]
fn an_old_or_borrowed_answer_is_refused() {
    let mut town = Town::new(Conditions::default(), 0);
    let (mut end, mut other) = (town.link.end(), town.link.end());
    let to = town.at.address();
    let open = second_question(&mut town, &mut end, 1);
    other.send(town.now, to, &open).unwrap();
    town.tick();
    assert_eq!(
        town.server.kept(),
        (0, 0),
        "it was given to another address"
    );
    town.now += Duration::from_secs(3);
    end.send(town.now, to, &open).unwrap();
    town.tick();
    assert_eq!(town.server.kept(), (0, 0), "it is too old");
    let open = second_question(&mut town, &mut end, 2);
    end.send(town.now, to, &open).unwrap();
    end.send(town.now, to, &open).unwrap();
    town.tick();
    assert_eq!(town.server.kept(), (1, 0));
    assert_eq!(
        waiting(&mut end, town.now).len(),
        2,
        "asked again, answered again"
    );
    let mut changed = open;
    changed[30] ^= 1;
    end.send(town.now, to, &changed).unwrap();
    town.tick();
    assert_eq!(town.server.kept(), (1, 0));
    assert!(waiting(&mut end, town.now).is_empty());
}

/// Opens as many half sessions as the server takes: a machine for each `machine`, which may use
/// many ports.
fn knock(town: &mut Town, machine: SocketAddr, nonce: u32) {
    let mut bytes = [0; NONCE];
    bytes[..4].copy_from_slice(&nonce.to_le_bytes());
    let from = Address::new(machine);
    let cookie = town
        .server
        .cookies
        .make(from, bytes, town.now.as_secs())
        .unwrap();
    let (_, first) = Asked::new(&mut Random::fixed(u64::from(nonce))).unwrap();
    let open = question(OPEN, &[&bytes[..], &cookie[..], &first[..]].concat());
    town.server
        .take(town.now, from, &open, &mut town.at, &mut town.told);
}

#[test]
fn a_flood_of_handshakes_keeps_a_bounded_table() {
    let mut town = Town::new(Conditions::default(), 0);
    for port in 1..100_u16 {
        knock(
            &mut town,
            SocketAddr::from(([192, 0, 2, 1], port)),
            u32::from(port),
        );
    }
    assert_eq!(
        town.server.kept(),
        (4, 0),
        "one machine has four, whatever its ports"
    );
    for port in 1..100_u16 {
        let place = [0x2001, 0xDB8, 0, 0, 0, 0, 0, port];
        knock(&mut town, SocketAddr::from((place, 1)), u32::from(port));
    }
    assert_eq!(
        town.server.kept(),
        (8, 0),
        "a network of IPv6 is one machine"
    );
    for machine in 0..400_u16 {
        let [high, low] = machine.to_be_bytes();
        knock(
            &mut town,
            SocketAddr::from(([198, 51, high, low], 1)),
            u32::from(machine),
        );
    }
    assert_eq!(town.server.kept(), (256, 0));
    let since = town.now;
    for (after, kept) in [(4_999, 256), (5_000, 0)] {
        town.now = since + Duration::from_millis(after - 16);
        town.tick();
        assert_eq!(town.server.kept(), (kept, 0), "after {after} ms");
    }
    town.enter(None);
    town.all_in();
}

#[test]
fn a_full_server_takes_nobody_else() {
    let mut town = Town::new(Conditions::default(), 0);
    town.server.most = 2;
    for _ in 0..3 {
        town.enter(None);
    }
    town.until(12, |_| false);
    assert_eq!(town.server.sessions().count(), 2);
    let out: Vec<End> = town.heard.iter().flat_map(|heard| ends(heard)).collect();
    assert_eq!(out.len(), 1);
}

#[test]
fn a_new_address_of_the_same_session_goes_on() {
    let mut town = Town::new(Conditions::default(), 1);
    town.all_in();
    let id = town.server.sessions().next().unwrap();
    // The router gave another port: the client sends from another end from now on.
    town.clients[0].1 = town.link.end();
    let new = town.clients[0].1.address();
    town.until(1, |_| false);
    assert_eq!(town.server.session(id).unwrap().to, new);
    town.until(20, |_| false);
    assert_eq!(town.server.sessions().collect::<Vec<_>>(), [id]);
    assert!(ends(&town.heard[0]).is_empty());
}

#[test]
fn an_old_datagram_does_not_move_the_address() {
    let mut town = Town::new(Conditions::default(), 1);
    town.all_in();
    let id = town.server.sessions().next().unwrap();
    let home = town.server.session(id).unwrap().to;
    let mut thief = town.link.end();
    let real = town.only().to;
    town.only().to = thief.address();
    let now = town.now;
    town.only().connection().send_loose(b"held back").unwrap();
    let (client, end) = &mut town.clients[0];
    client.session().unwrap().send(now, end, &[]).unwrap();
    let held = waiting(&mut thief, now).pop().unwrap();
    town.only().to = real;
    town.only().connection().send_loose(b"newer").unwrap();
    let (client, end) = &mut town.clients[0];
    client.session().unwrap().send(now, end, &[]).unwrap();
    town.tick();
    thief.send(town.now, town.at.address(), &held).unwrap();
    let before = town.server.refused();
    town.tick();
    assert_eq!(town.server.refused(), before, "it is late, not bad");
    assert_eq!(town.server.session(id).unwrap().to, home);
}

#[test]
fn a_goodbye_is_heard_and_cannot_be_forged() {
    let mut town = Town::new(Conditions::default(), 2);
    town.all_in();
    let ids: Vec<u32> = town.server.sessions().collect();
    let mut forged = vec![CLOSE];
    forged.extend(ids[0].to_le_bytes());
    forged.extend(1_000_u64.to_le_bytes());
    forged.extend([0; 40]);
    let mut stranger = town.link.end();
    stranger.send(town.now, town.at.address(), &forged).unwrap();
    town.tick();
    assert_eq!(town.server.sessions().count(), 2);

    let now = town.now;
    let (client, end) = &mut town.clients[0];
    client.close(now, end);
    town.told.clear();
    town.tick();
    assert_eq!(town.server.sessions().count(), 1);
    assert!(matches!(
        town.told[..],
        [(_, SessionEvent::Ended(End::Closed))]
    ));

    town.server.close_all(town.now, &mut town.at);
    town.tick();
    assert_eq!(ends(&town.heard[1]), [End::Closed]);
    assert!(town.clients[1].0.session().is_none());
    assert_eq!(town.server.sessions().count(), 0);
}

#[test]
fn a_silent_session_ends_and_a_quiet_one_does_not() {
    let mut town = Town::new(Conditions::default(), 1);
    town.all_in();
    town.until(30, |_| false);
    assert_eq!(
        town.server.sessions().count(),
        1,
        "nobody sent anything, both live"
    );
    let cut = Conditions {
        loss: 100,
        ..Conditions::default()
    };
    town.link.set_conditions(cut);
    town.until(9, |_| false);
    assert_eq!(town.server.sessions().count(), 1);
    town.until(2, |_| false);
    assert_eq!(town.server.sessions().count(), 0);
    assert_eq!(ends(&town.heard[0]), [End::Silent]);
    assert!(matches!(
        town.told.last(),
        Some((_, SessionEvent::Ended(End::Silent)))
    ));
}

#[test]
fn many_wrong_messages_end_a_session() {
    let mut town = Town::new(Conditions::default(), 1);
    town.all_in();
    let id = town.server.sessions().next().unwrap();
    let wrong = |town: &mut Town| town.server.session(id).unwrap().blame(town.now);
    let start = town.now;
    for _ in 0..19 {
        wrong(&mut town).unwrap();
    }
    // Those of ten seconds ago do not count any more.
    town.now = start + Duration::from_secs(10);
    for _ in 0..19 {
        wrong(&mut town).unwrap();
    }
    let error = wrong(&mut town).unwrap_err();
    assert_eq!(error.code(), errors::WRONG_MESSAGES.code);
    town.told.clear();
    town.tick();
    assert!(matches!(
        town.told[..],
        [(_, SessionEvent::Ended(End::WrongMessages))]
    ));
    assert_eq!(
        ends(&town.heard[0]),
        [End::Closed],
        "the other side is told"
    );
}

/// Bytes that make no sense, sealed with the right key: the other program is broken.
#[test]
fn what_makes_no_sense_inside_the_seal_is_blamed_and_not_handed_over() {
    let mut town = Town::new(Conditions::default(), 1);
    town.all_in();
    town.told.clear();
    for _ in 0..20 {
        let now = town.now;
        let (client, end) = &mut town.clients[0];
        let session = client.session().unwrap();
        session.connection.write_empty(&mut session.plain);
        session.plain.push(99);
        session.post(now, end, DATA).unwrap();
    }
    town.tick();
    assert!(matches!(
        town.told[..],
        [(_, SessionEvent::Ended(End::WrongMessages))]
    ));
}

#[test]
fn a_window_that_fills_ends_the_session_and_the_goodbye_has_a_new_number() {
    let mut town = Town::new(Conditions::default(), 1);
    town.all_in();
    let connection = town.only().connection();
    while connection.send_reliable(&[0; 16_000]).is_ok() {}
    let now = town.now;
    let (client, end) = &mut town.clients[0];
    let error = client.session().unwrap().send(now, end, &[]).unwrap_err();
    assert_eq!(error.code(), errors::WINDOW_FULL.code);
    town.until(1, |_| false);
    assert_eq!(ends(&town.heard[0]), [End::WindowFull]);
    assert!(matches!(
        town.told.last(),
        Some((_, SessionEvent::Ended(End::Closed)))
    ));
}

#[test]
fn a_number_is_never_sealed_twice() {
    let mut town = Town::new(Conditions::default(), 1);
    town.all_in();
    let now = town.now;
    let (client, end) = &mut town.clients[0];
    let session = client.session().unwrap();
    // Somebody puts a new connection in the place of the old one: its numbers start again.
    *session.connection() = Connection::new(1, DEFAULT_BYTES);
    session.connection().send_loose(b"again").unwrap();
    assert!(session.send(now, end, &[]).is_err());
}

/// A socket that sends nothing.
struct Broken;

impl Transport for Broken {
    fn send(&mut self, _: Duration, _: Address, _: &[u8]) -> Result<()> {
        bail!(errors::SYSTEM_REFUSED, what = "a datagram", error = "test")
    }

    fn take(&mut self, _: Duration, _: &mut [u8; MAX_DATAGRAM]) -> Option<(Address, usize)> {
        None
    }
}

/// The machines behind the addresses of the limit of four.
#[test]
fn one_machine_is_an_address_or_a_network_of_64_bits() {
    let of = |text: &str| machine(Address::new(SocketAddr::new(text.parse().unwrap(), 1)));
    assert_eq!(of("2001:db8:1:2::1"), of("2001:db8:1:2:9::1"));
    assert_ne!(of("2001:db8:1:2::1"), of("2001:db8:1:3::1"));
    assert_ne!(of("192.0.2.1"), of("192.0.2.2"));
    assert_ne!(of("::ffff:192.0.2.1"), of("::ffff:192.0.2.2"));
}

#[test]
fn numbers_in_use_are_not_given_again() {
    let mut town = Town::new(Conditions::default(), 2);
    town.all_in();
    assert_eq!(town.server.sessions().collect::<Vec<_>>(), [1, 2]);
    knock(&mut town, SocketAddr::from(([192, 0, 2, 1], 1)), 1);
    town.server.last = 0;
    assert_eq!(
        town.server.next_number(),
        4,
        "1 and 2 are open, 3 is half open"
    );
    // The same address may try twice, with another number of its own.
    knock(&mut town, SocketAddr::from(([192, 0, 2, 1], 1)), 2);
    assert_eq!(town.server.kept(), (2, 2));
}

#[test]
fn a_datagram_the_system_refuses_is_a_lost_one() {
    let mut town = Town::new(Conditions::default(), 1);
    town.all_in();
    let now = town.now;
    let session = town.only();
    session.connection().send_loose(b"lost").unwrap();
    let before = session.unsent();
    assert!(session.send(now, &mut Broken, &[]).unwrap().is_some());
    assert_eq!(session.unsent(), before + 1);

    let ask = question(ASK, &[1; NONCE]);
    for unsent in 0..2 {
        assert_eq!(town.server.unsent(), unsent);
        let from = town.at.address();
        town.server
            .take(now, from, &ask, &mut Broken, &mut town.told);
    }
    town.enter(None);
    let (client, _) = &mut town.clients[1];
    client.update(now, &mut Broken, &mut Vec::new());
    assert_eq!(client.unsent(), 1);
}

#[test]
fn no_text_holds_an_address() {
    let address = Address::new("203.0.113.77:54321".parse().unwrap());
    let ends = [
        End::Closed,
        End::Silent,
        End::NobodyAnswered,
        End::OtherKey,
        End::WrongMessages,
        End::WindowFull,
    ];
    let mut texts = vec![format!("{address:?}")];
    for end in ends {
        texts.push(format!("{end:?} {} {:?}", end.error(), end.error()));
    }
    let used = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = used.local_addr().unwrap();
    let error = crate::UdpTransport::bind(port).err().unwrap();
    texts.push(format!("{error} {error:?} {:?}", error.to_diagnostic()));
    for text in texts {
        for part in ["203.0", "54321", "127.0", &port.port().to_string()] {
            assert!(!text.contains(part), "{text}");
        }
    }
}

proptest! {
    // Each case does up to 80 handshakes.
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Whatever strangers send, the server keeps no more than its limits and tells nothing.
    #[test]
    fn a_stranger_cannot_fill_the_memory(
        datagrams in prop::collection::vec(
            (0..=7_u8, prop::collection::vec(any::<u8>(), 0..80), any::<bool>(), any::<u32>()),
            1..80,
        ),
    ) {
        let mut town = Town::new(Conditions::default(), 0);
        for (kind, rest, long, machine) in datagrams {
            let mut bytes = question(kind, &rest);
            if !long {
                bytes.truncate(1 + rest.len());
            }
            let from = Address::new(SocketAddr::from((machine.to_le_bytes(), 1)));
            town.server.take(town.now, from, &bytes, &mut town.at, &mut town.told);
            knock(&mut town, SocketAddr::from((machine.to_le_bytes(), 1)), machine);
        }
        let (half, open) = town.server.kept();
        prop_assert!(half <= 256 && open == 0);
        prop_assert!(town.told.is_empty());
    }
}
