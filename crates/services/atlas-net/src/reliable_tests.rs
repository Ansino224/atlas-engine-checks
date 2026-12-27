use std::collections::BTreeSet;
use std::time::Duration;

use proptest::prelude::*;

use crate::connection_tests::{Pair, BAD};
use crate::errors;
use crate::packet::{Packet, Part, Piece, HEAD};
use crate::reliable::{Incoming, Outgoing, PIECE, WAITING_BYTES, WAITING_PIECES};
use crate::{Connection, Event, RELIABLE_LIMIT};

/// The message of a number: its length goes from 4 bytes to a few pieces.
fn message(number: u32) -> Vec<u8> {
    let length = match number % 500 {
        0 => 2_000,
        1 => PIECE,
        _ => 4 + number as usize % 9,
    };
    let mut bytes = number.to_le_bytes().to_vec();
    bytes.resize(length, number as u8);
    bytes
}

#[test]
fn reliable_messages_arrive_once_and_in_order_through_loss() {
    const COUNT: u32 = 10_000;
    let mut pair = Pair::new(11, BAD);
    let (mut sent, mut came) = (0, 0);
    let mut ticks = 0;
    while came < COUNT {
        while sent < COUNT && pair.a.fits_reliable(message(sent).len()) {
            pair.a.send_reliable(&message(sent)).unwrap();
            sent += 1;
        }
        let (_, events) = pair.tick();
        for event in events {
            if let Event::Reliable(bytes) = event {
                assert_eq!(bytes, message(came), "message {came}");
                came += 1;
            }
        }
        ticks += 1;
        assert!(ticks < 200_000, "only {came} came");
    }
    for _ in 0..200 {
        let (_, events) = pair.tick();
        assert!(
            !events.iter().any(|e| matches!(e, Event::Reliable(_))),
            "one came again"
        );
    }
    assert_eq!(pair.a.kept(), (0, 0), "everything was acknowledged");
    assert_eq!(pair.b.kept(), (0, 0));
}

#[test]
fn a_message_over_the_limit_is_a_coded_error() {
    let mut connection = Connection::new(1, crate::DEFAULT_BYTES);
    connection.send_reliable(&[0; RELIABLE_LIMIT]).unwrap();
    connection.send_loose(&[0; crate::LOOSE_LIMIT]).unwrap();
    connection.send_input(1, &[0; crate::INPUT_LIMIT]).unwrap();
    let room = connection.room(Duration::ZERO);
    let kept = connection.kept();
    let mut into = Vec::new();
    for error in [
        connection.send_reliable(&vec![0; RELIABLE_LIMIT + 1]),
        connection.send_loose(&[0; crate::LOOSE_LIMIT + 1]),
        connection.send_input(2, &[0; crate::INPUT_LIMIT + 1]),
        connection
            .write(Duration::ZERO, &vec![0; room + 1], &mut into)
            .map(|_| ()),
    ] {
        assert_eq!(error.unwrap_err().code(), errors::MESSAGE_TOO_LONG.code);
    }
    assert_eq!(connection.kept(), kept, "nothing of them was taken");
    assert!(!connection.has_ended());
    let number = connection.write(Duration::ZERO, &vec![0; room], &mut into);
    assert_eq!(number.unwrap(), Some(1), "the state that fits goes");
}

#[test]
fn a_full_window_ends_the_connection_and_takes_no_more_memory() {
    let mut connection = Connection::new(1, crate::DEFAULT_BYTES);
    for _ in 0..WAITING_BYTES / RELIABLE_LIMIT {
        assert!(connection.fits_reliable(RELIABLE_LIMIT));
        connection.send_reliable(&[0; RELIABLE_LIMIT]).unwrap();
    }
    assert_eq!(connection.kept(), (WAITING_BYTES, WAITING_BYTES / PIECE));
    assert!(connection.fits_reliable(0));
    assert!(!connection.fits_reliable(1));
    let full = errors::WINDOW_FULL.code;
    assert_eq!(connection.send_reliable(&[0]).unwrap_err().code(), full);
    assert!(connection.has_ended());
    assert_eq!(connection.kept(), (0, 0));

    let now = Duration::from_secs(1);
    for _ in 0..100 {
        assert!(!connection.fits_reliable(0));
        assert_eq!(
            connection.send_reliable(&[0; 100]).unwrap_err().code(),
            full
        );
        assert_eq!(connection.send_loose(&[0; 100]).unwrap_err().code(), full);
        assert_eq!(connection.send_input(1, &[0]).unwrap_err().code(), full);
        let write = connection.write(now, &[], &mut Vec::new());
        assert_eq!(write.unwrap_err().code(), full);
        let receive = connection.receive(now, &[0; 100], &mut Vec::new());
        assert_eq!(receive.unwrap_err().code(), full);
        assert_eq!(connection.room(now), 0);
    }
    assert_eq!(connection.kept(), (0, 0));

    let mut small = Outgoing::default();
    for _ in 0..WAITING_PIECES {
        small.push(&[]).unwrap();
    }
    assert!(!small.fits(0), "empty messages have a limit too");
}

/// What a datagram with everything that waits carries, as numbers of pieces.
fn carried(outgoing: &mut Outgoing, carrier: u64, limit: usize) -> Vec<u64> {
    let mut bytes = Vec::new();
    Packet::write_head(
        &mut bytes,
        1,
        carrier,
        crate::packet::Acknowledged::default(),
    );
    outgoing.write(carrier, limit, &mut bytes);
    assert!(bytes.len() <= limit);
    let packet = Packet::read(&bytes).unwrap();
    let numbers = packet.parts.iter().map(|part| match part {
        Part::Reliable(piece) => piece.number,
        _ => panic!("another part"),
    });
    numbers.collect()
}

#[test]
fn only_what_was_lost_goes_again() {
    let mut outgoing = Outgoing::default();
    for size in [PIECE + 1, 1, 1] {
        outgoing.push(&vec![0; size]).unwrap();
    }
    let two = HEAD + 12 + PIECE + 13;
    assert_eq!(carried(&mut outgoing, 1, two), [0, 1]);
    assert_eq!(
        carried(&mut outgoing, 2, HEAD + 25),
        [2],
        "one byte short of two"
    );
    assert_eq!(carried(&mut outgoing, 3, two), [3]);
    assert_eq!(
        carried(&mut outgoing, 4, two),
        [0; 0],
        "all are on their way"
    );

    outgoing.acknowledged(2);
    assert_eq!(
        outgoing.kept(),
        (PIECE + 3, 4),
        "it waits for the ones before it"
    );
    outgoing.lost(1);
    outgoing.lost(2);
    assert_eq!(carried(&mut outgoing, 5, two), [0, 1]);
    outgoing.acknowledged(1);
    assert_eq!(
        outgoing.kept().1,
        4,
        "an answer about the first time says nothing now"
    );
    outgoing.acknowledged(5);
    assert_eq!(outgoing.kept(), (1, 1));
    outgoing.lost(3);
    assert_eq!(carried(&mut outgoing, 6, two), [3], "the numbers go on");
    outgoing.acknowledged(6);
    assert_eq!(outgoing.kept(), (0, 0));
}

fn piece(number: u64, more: bool, bytes: &[u8]) -> Piece<'_> {
    Piece {
        number,
        more,
        bytes,
    }
}

#[test]
fn a_datagram_with_too_much_is_taken_not_at_all() {
    let full = [1; PIECE];
    let mut incoming = Incoming::default();
    let first: Vec<_> = (1..=WAITING_BYTES as u64 / PIECE as u64)
        .map(|number| piece(number, false, &full))
        .collect();
    incoming.accept(first.into_iter()).unwrap();
    let kept = incoming.kept();
    assert_eq!(kept.0, WAITING_BYTES);
    let error = incoming.accept([piece(200, false, b""), piece(201, false, b"x")].into_iter());
    assert_eq!(error.unwrap_err().code(), errors::DATAGRAM_DAMAGED.code);
    assert_eq!(incoming.kept(), kept);
    let mut events = Vec::new();
    incoming.deliver(&mut events);
    assert!(events.is_empty(), "the first has not come");
    incoming
        .accept([piece(1, false, b"again")].into_iter())
        .unwrap();
    assert_eq!(
        incoming.kept(),
        kept,
        "one that waits already changes nothing"
    );

    let mut incoming = Incoming::default();
    let many = |from: u64| (from..).map(|number| piece(number, false, b""));
    incoming.accept(many(1).take(WAITING_PIECES)).unwrap();
    assert!(incoming.accept(many(5_000).take(1)).is_err());
    assert_eq!(incoming.kept(), (0, WAITING_PIECES));
}

#[test]
fn a_message_that_never_ends_is_refused() {
    let full = [1; PIECE];
    let most = (RELIABLE_LIMIT / PIECE) as u64;
    let mut incoming = Incoming::default();
    let mut events = Vec::new();
    for number in 0..most {
        incoming
            .accept([piece(number, true, &full)].into_iter())
            .unwrap();
        incoming.deliver(&mut events);
    }
    assert_eq!(incoming.kept(), (RELIABLE_LIMIT, 0));
    assert!(incoming
        .accept([piece(most, true, &full)].into_iter())
        .is_err());
    assert!(incoming
        .accept([piece(most, false, b"x")].into_iter())
        .is_err());
    assert_eq!(incoming.kept(), (RELIABLE_LIMIT, 0));
    // The longest message is good, and the next one is counted from nothing.
    let next = [piece(most, false, b""), piece(most + 1, true, &full)];
    incoming.accept(next.into_iter()).unwrap();
    incoming.deliver(&mut events);
    assert_eq!(events, [Event::Reliable(vec![1; RELIABLE_LIMIT])]);
    assert_eq!(incoming.kept(), (PIECE, 0));
}

proptest! {
    /// Any pieces in any order: what is kept stays under its limits, and it is what it says.
    #[test]
    fn a_hostile_sender_cannot_fill_the_memory(
        datagrams in prop::collection::vec(
            prop::collection::vec((0_u64..400, any::<bool>(), 0_usize..=PIECE), 1..4),
            1..300,
        ),
    ) {
        let bytes = [0; PIECE];
        let mut incoming = Incoming::default();
        let mut events = Vec::new();
        for datagram in datagrams {
            let pieces = datagram.iter().map(|(number, more, length)| {
                piece(*number, *more, if *more { &bytes } else { &bytes[..*length] })
            });
            let before = incoming.kept();
            if incoming.accept(pieces).is_err() {
                prop_assert_eq!(incoming.kept(), before);
            }
            incoming.deliver(&mut events);
            let (kept, count) = incoming.kept();
            prop_assert!(kept <= WAITING_BYTES + RELIABLE_LIMIT && count <= WAITING_PIECES);
        }
        for event in events {
            let Event::Reliable(message) = event else { panic!("another event") };
            prop_assert!(message.len() <= RELIABLE_LIMIT);
        }
    }

    /// Messages of any length, lost and acknowledged in any way, come out as they went in.
    #[test]
    fn messages_come_out_as_they_went_in(
        lengths in prop::collection::vec(prop_oneof![0_usize..40, 500_usize..1_600], 1..30),
        fates in prop::collection::vec(any::<bool>(), 400),
    ) {
        let messages: Vec<Vec<u8>> = (0..).zip(&lengths).map(|(n, l): (u8, _)| vec![n; *l]).collect();
        let mut outgoing = Outgoing::default();
        let mut incoming = Incoming::default();
        for message in &messages {
            outgoing.push(message).unwrap();
        }
        let mut events = Vec::new();
        let mut carriers = BTreeSet::new();
        for (carrier, arrives) in (1_u64..).zip(fates.into_iter().chain(std::iter::repeat_n(true, 200))) {
            let mut bytes = Vec::new();
            Packet::write_head(&mut bytes, 1, carrier, crate::packet::Acknowledged::default());
            outgoing.write(carrier, 1_184, &mut bytes);
            let packet = Packet::read(&bytes).unwrap();
            if arrives {
                incoming.accept(packet.parts.iter().map(|part| match part {
                    Part::Reliable(piece) => *piece,
                    _ => panic!("another part"),
                })).unwrap();
                incoming.deliver(&mut events);
                outgoing.acknowledged(carrier);
            } else {
                carriers.insert(carrier);
                if carriers.len() > 3 {
                    outgoing.lost(carriers.pop_first().unwrap());
                }
            }
        }
        while let Some(carrier) = carriers.pop_first() {
            outgoing.lost(carrier);
        }
        for carrier in 1_000..1_100 {
            let mut bytes = Vec::new();
            Packet::write_head(&mut bytes, 1, carrier, crate::packet::Acknowledged::default());
            outgoing.write(carrier, 1_184, &mut bytes);
            let packet = Packet::read(&bytes).unwrap();
            incoming.accept(packet.parts.iter().filter_map(|part| match part {
                Part::Reliable(piece) => Some(*piece),
                _ => None,
            })).unwrap();
            incoming.deliver(&mut events);
            outgoing.acknowledged(carrier);
        }
        let came: Vec<Vec<u8>> = events.into_iter().map(|event| match event {
            Event::Reliable(bytes) => bytes,
            _ => panic!("another event"),
        }).collect();
        prop_assert_eq!(came, messages);
        prop_assert_eq!(outgoing.kept(), (0, 0));
    }
}
