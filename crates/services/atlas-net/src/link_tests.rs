use std::time::Duration;

use crate::link::WAITING;
use crate::{errors, Address, Conditions, Link, LinkEnd, Transport, MAX_DATAGRAM};

const START: Duration = Duration::ZERO;

fn ms(count: u64) -> Duration {
    Duration::from_millis(count)
}

/// Everything that has arrived at an end.
fn all(end: &mut LinkEnd, now: Duration) -> Vec<Vec<u8>> {
    let mut buffer = [0; MAX_DATAGRAM];
    let mut taken = Vec::new();
    while let Some((_, length)) = end.take(now, &mut buffer) {
        taken.push(buffer[..length].to_vec());
    }
    taken
}

/// Sends the numbers up to `count`, one a millisecond, and gives what arrives in the end.
fn send_numbers(seed: u64, conditions: Conditions, count: u32) -> Vec<Vec<u8>> {
    let link = Link::new(seed, conditions);
    let (mut a, mut b) = (link.end(), link.end());
    for number in 0..count {
        let bytes = number.to_le_bytes();
        a.send(ms(number.into()), b.address(), &bytes).unwrap();
    }
    all(&mut b, Duration::from_hours(1))
}

fn numbers(datagrams: &[Vec<u8>]) -> Vec<u32> {
    datagrams
        .iter()
        .map(|bytes| u32::from_le_bytes(bytes.as_slice().try_into().unwrap()))
        .collect()
}

#[test]
fn a_datagram_arrives_after_its_delay_at_its_end_only() {
    let link = Link::new(
        1,
        Conditions {
            delay: ms(50),
            ..Conditions::default()
        },
    );
    let (mut a, mut b, mut c) = (link.end(), link.end(), link.end());
    a.send(ms(10), b.address(), b"hello").unwrap();
    let mut buffer = [0; MAX_DATAGRAM];
    assert_eq!(b.take(ms(59), &mut buffer), None);
    assert_eq!(c.take(ms(60), &mut buffer), None);
    assert_eq!(b.take(ms(60), &mut buffer), Some((a.address(), 5)));
    assert_eq!(&buffer[..5], b"hello");
    assert_eq!(b.take(ms(60), &mut buffer), None, "it comes once");
}

#[test]
fn a_good_network_keeps_everything_in_order() {
    let arrived = send_numbers(3, Conditions::default(), 500);
    assert_eq!(numbers(&arrived), (0..500).collect::<Vec<_>>());
}

#[test]
fn each_condition_does_what_it_says() {
    let good = Conditions::default();
    let count = 2_000;
    let near = |amount: usize, percent: usize| {
        let wanted = count as usize * percent / 100;
        amount.abs_diff(wanted) < count as usize / 40
    };

    let lost = numbers(&send_numbers(5, Conditions { loss: 30, ..good }, count));
    assert!(near(lost.len(), 70), "{}", lost.len());
    assert!(lost.is_sorted());

    let mut twice = numbers(&send_numbers(5, Conditions { repeat: 20, ..good }, count));
    assert!(near(twice.len(), 120), "{}", twice.len());
    twice.dedup();
    assert_eq!(twice.len(), count as usize);

    let mut mixed = numbers(&send_numbers(
        5,
        Conditions {
            disorder: 10,
            ..good
        },
        count,
    ));
    assert!(!mixed.is_sorted());
    mixed.sort_unstable();
    assert_eq!(mixed, (0..count).collect::<Vec<_>>());

    let mut late = numbers(&send_numbers(
        5,
        Conditions {
            jitter: ms(20),
            ..good
        },
        count,
    ));
    let furthest = (0..)
        .zip(&late)
        .map(|(place, n): (u32, _)| place.abs_diff(*n));
    assert!((5..=20).contains(&furthest.max().unwrap()));
    late.sort_unstable();
    assert_eq!(late, (0..count).collect::<Vec<_>>());

    let damaged = send_numbers(5, Conditions { damage: 10, ..good }, count);
    let changed = (0..count)
        .zip(&damaged)
        .filter(|(n, bytes)| n.to_le_bytes() != bytes[..])
        .count();
    assert!(changed > 100 && changed < 250, "{changed}");

    assert_eq!(
        send_numbers(5, Conditions { loss: 100, ..good }, count).len(),
        0
    );
}

#[test]
fn the_same_seed_loses_the_same() {
    let bad = Conditions {
        delay: ms(100),
        jitter: ms(20),
        loss: 5,
        repeat: 1,
        disorder: 5,
        damage: 5,
    };
    assert_eq!(send_numbers(9, bad, 600), send_numbers(9, bad, 600));
    assert_ne!(send_numbers(9, bad, 600), send_numbers(10, bad, 600));
}

#[test]
fn conditions_change_while_it_runs() {
    let link = Link::new(1, Conditions::default());
    let (mut a, mut b) = (link.end(), link.end());
    link.set_conditions(Conditions {
        loss: 100,
        ..Conditions::default()
    });
    a.send(START, b.address(), b"cut").unwrap();
    link.set_conditions(Conditions::default());
    a.send(START, b.address(), b"back").unwrap();
    assert_eq!(all(&mut b, START), [b"back".to_vec()]);
}

#[test]
fn a_full_queue_drops_the_newest() {
    let link = Link::new(1, Conditions::default());
    let (mut a, mut b) = (link.end(), link.end());
    for number in 0..WAITING as u32 + 10 {
        a.send(START, b.address(), &number.to_le_bytes()).unwrap();
    }
    let arrived = numbers(&all(&mut b, START));
    assert_eq!(arrived, (0..WAITING as u32).collect::<Vec<_>>());
}

#[test]
fn a_datagram_over_the_limit_is_refused_and_an_unknown_address_is_nobody() {
    let link = Link::new(
        1,
        Conditions {
            damage: 100,
            ..Conditions::default()
        },
    );
    let (mut a, mut b) = (link.end(), link.end());
    let error = a
        .send(START, b.address(), &[0; MAX_DATAGRAM + 1])
        .unwrap_err();
    assert_eq!(error.code(), errors::MESSAGE_TOO_LONG.code);
    let nobody = Address::new("127.0.0.1:9".parse().unwrap());
    a.send(START, nobody, b"lost").unwrap();
    // A full datagram that damage makes longer still fits in the buffer.
    for _ in 0..200 {
        a.send(START, b.address(), &[7; MAX_DATAGRAM]).unwrap();
    }
    assert_eq!(all(&mut b, START).len(), 200);
}

#[test]
fn an_extreme_time_does_not_panic() {
    let forever = Conditions {
        delay: Duration::MAX,
        jitter: Duration::MAX,
        disorder: 100,
        ..Conditions::default()
    };
    let link = Link::new(1, forever);
    let (mut a, mut b) = (link.end(), link.end());
    a.send(Duration::MAX, b.address(), b"late").unwrap();
    assert_eq!(all(&mut b, Duration::MAX).len(), 1);
}

#[test]
fn no_text_holds_an_address() {
    let address = Address::new("192.0.2.77:4321".parse().unwrap());
    assert_eq!(format!("{address:?}"), "Address(..)");
    assert_eq!(address.socket_address().port(), 4321);
}
